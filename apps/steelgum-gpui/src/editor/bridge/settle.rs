//! The wait before a live capture: until the drawn views show what the last
//! command asked for, judged by the frames the viewports draw.

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use gpui::{AsyncApp, BackgroundExecutor, WeakEntity};

use super::super::ReviewWindow;

/// How long the views may go without drawing a new frame while unsettled.
/// A working viewport draws many frames a second, even on a loaded machine,
/// so this long without one means its renderer has stalled.
pub(super) const STALL_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the views may keep drawing without ever settling, such as a
/// camera that never stops moving. A hang guard, not an expected wait.
pub(super) const SETTLE_TIMEOUT: Duration = Duration::from_secs(60);

/// How often the wait checks the views: about once per drawn frame.
const POLL: Duration = Duration::from_millis(16);

impl ReviewWindow {
    /// Whether the scene viewport, and the Asset Studio's view when it is
    /// open, show what the last command asked for.
    fn live_views_settled(&self) -> bool {
        self.viewport.settled(&self.viewport_view())
            && (!self.asset_studio_visible() || self.studio.settled(self.settings.viewport.quality))
    }

    /// Frames the scene and Asset Studio viewports have drawn, the progress
    /// a capture's wait watches.
    fn live_view_frames(&self) -> u64 {
        self.viewport.rendered_frames() + self.studio.viewport.rendered_frames()
    }
}

/// Wait until the live views show what the last command asked for, so a
/// capture shows the change and not the frame before it. Returns `None`
/// when the window has closed.
pub(super) async fn settle_live_views(
    window: &WeakEntity<ReviewWindow>,
    cx: &mut AsyncApp,
    background: &BackgroundExecutor,
) -> Option<Result<()>> {
    let frames = window
        .read_with(cx, |view, _| view.live_view_frames())
        .ok()?;
    let mut wait = SettleWait::new(frames, Instant::now());
    loop {
        let (settled, frames) = window
            .read_with(cx, |view, _| {
                (view.live_views_settled(), view.live_view_frames())
            })
            .ok()?;
        match wait.check(settled, frames, Instant::now()) {
            Ok(Settle::Settled) => return Some(Ok(())),
            Ok(Settle::Waiting) => background.timer(POLL).await,
            Err(error) => return Some(Err(error)),
        }
    }
}

/// What the capture should do after one check of the views.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Settle {
    /// The views show the requested state; capture now.
    Settled,
    /// The views are still catching up and drawing; check again.
    Waiting,
}

/// Progress of one capture's wait, moved on by [`SettleWait::check`].
pub(super) struct SettleWait {
    started: Instant,
    frames: u64,
    last_frame: Instant,
}

impl SettleWait {
    /// Start waiting, with the views having drawn `frames` frames so far.
    pub(super) fn new(frames: u64, now: Instant) -> Self {
        Self {
            started: now,
            frames,
            last_frame: now,
        }
    }

    /// Judge one check: `settled` says whether the views show the requested
    /// state, and `frames` is the views' drawn frame count at `now`. Fails
    /// with the stalled step when a deadline passes, so a capture never
    /// returns a frame from before the command.
    pub(super) fn check(&mut self, settled: bool, frames: u64, now: Instant) -> Result<Settle> {
        if settled {
            return Ok(Settle::Settled);
        }
        if frames != self.frames {
            self.frames = frames;
            self.last_frame = now;
        }
        let quiet = now.saturating_duration_since(self.last_frame);
        if quiet >= STALL_TIMEOUT {
            bail!(
                "The viewport drew no new frame for {} seconds, so it never showed the change to capture. Check that the Steelgum window is visible and its viewport is drawing, then capture again.",
                quiet.as_secs()
            );
        }
        if now.saturating_duration_since(self.started) >= SETTLE_TIMEOUT {
            bail!(
                "The viewport kept drawing for {} seconds without settling on the requested view. Stop any camera movement or playback, then capture again.",
                SETTLE_TIMEOUT.as_secs()
            );
        }
        Ok(Settle::Waiting)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    #[test]
    fn settled_views_capture_at_once() -> Result<()> {
        let start = Instant::now();
        let mut wait = SettleWait::new(10, start);
        assert_eq!(wait.check(true, 10, start)?, Settle::Settled);
        Ok(())
    }

    #[test]
    fn a_slow_viewport_that_keeps_drawing_is_waited_for() -> Result<()> {
        // A starved machine draws a frame every few seconds. The wait must
        // outlast any fixed short deadline while frames keep arriving.
        let start = Instant::now();
        let mut wait = SettleWait::new(0, start);
        let slow_frame = STALL_TIMEOUT - Duration::from_secs(1);
        let mut now = start;
        for frames in 1..=2 {
            now += slow_frame;
            assert_eq!(wait.check(false, frames, now)?, Settle::Waiting);
        }
        assert_eq!(wait.check(true, 3, now + FRAME)?, Settle::Settled);
        Ok(())
    }

    #[test]
    fn a_viewport_that_stops_drawing_names_the_stall() {
        let start = Instant::now();
        let mut wait = SettleWait::new(5, start);
        assert!(matches!(
            wait.check(false, 6, start + FRAME),
            Ok(Settle::Waiting)
        ));
        let problem = wait
            .check(false, 6, start + FRAME + STALL_TIMEOUT)
            .unwrap_err()
            .to_string();
        assert!(problem.contains("drew no new frame"), "{problem}");
    }

    #[test]
    fn views_that_never_settle_hit_the_hang_guard() {
        let start = Instant::now();
        let mut wait = SettleWait::new(0, start);
        let mut now = start;
        let mut frames = 0;
        let problem = loop {
            now += Duration::from_secs(1);
            frames += 1;
            match wait.check(false, frames, now) {
                Ok(Settle::Waiting) => {}
                Ok(Settle::Settled) => panic!("unsettled views never settle"),
                Err(error) => break error.to_string(),
            }
        };
        assert_eq!(now - start, SETTLE_TIMEOUT);
        assert!(problem.contains("without settling"), "{problem}");
    }
}
