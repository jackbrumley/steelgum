//! Playing a clip in the live view: play, pause, scrub, speed, frame steps
//! and loop, and the turntable that circles the camera as the clip plays.

use anyhow::{Result, ensure};
use gpui::Context;

use super::{Display, PLAYBACK_TICK, Playback, SPEED_RANGE, STEP_FPS, TURNTABLE};
use crate::editor::ReviewWindow;

/// The playhead after `seconds` more of a clip `duration` long, and whether
/// playback continues: a looping clip wraps, any other stops at its end.
fn advanced(time: f32, seconds: f32, duration: f32, looping: bool) -> (f32, bool) {
    if duration <= 0. {
        return (0., false);
    }
    let next = time + seconds;
    if next <= duration {
        (next, true)
    } else if looping {
        (next.rem_euclid(duration), true)
    } else {
        (duration, false)
    }
}

/// The playhead one frame step forward or back, wrapping when looping.
fn stepped(time: f32, forward: bool, duration: f32, looping: bool) -> f32 {
    if duration <= 0. {
        return 0.;
    }
    let step = 1. / STEP_FPS;
    let next = if forward { time + step } else { time - step };
    match (looping, forward) {
        (true, true) if time >= duration => 0.,
        (true, false) if time <= 0. => duration,
        _ => next.clamp(0., duration),
    }
}

impl ReviewWindow {
    pub(in crate::editor) fn set_studio_playing(&mut self, playing: bool, cx: &mut Context<Self>) {
        let studio = &mut self.studio;
        let duration = studio.duration();
        if !playing || duration <= 0. {
            studio.playback = Playback::Paused;
            cx.notify();
            return;
        }
        if studio.playing() {
            return;
        }
        if studio.time >= duration {
            studio.time = 0.;
        }
        let ticker = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PLAYBACK_TICK).await;
                let Ok(playing) = this.update(cx, |view, cx| {
                    let continues = view.advance_studio(PLAYBACK_TICK.as_secs_f32());
                    if !continues {
                        view.studio.playback = Playback::Paused;
                    }
                    cx.notify();
                    continues
                }) else {
                    break;
                };
                if !playing {
                    break;
                }
            }
        });
        studio.playback = Playback::Playing { _ticker: ticker };
        cx.notify();
    }

    /// Advance the playhead by `seconds` of real time at the chosen speed,
    /// turning the turntable camera with it.
    fn advance_studio(&mut self, seconds: f32) -> bool {
        let studio = &mut self.studio;
        let clip_seconds = seconds * studio.speed;
        let (time, continues) =
            advanced(studio.time, clip_seconds, studio.duration(), studio.looping);
        studio.time = time;
        if studio.display == Display::Turntable
            && let Some(mut camera) = studio.viewport.camera()
        {
            camera.yaw_degrees = (camera.yaw_degrees + TURNTABLE * clip_seconds).rem_euclid(360.);
            studio.viewport.set_camera(camera);
        }
        continues
    }

    pub(in crate::editor) fn studio_seek(
        &mut self,
        time: f32,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            time.is_finite() && time >= 0.,
            "time must be seconds, 0 or more."
        );
        self.studio.time = time.min(self.studio.duration());
        cx.notify();
        Ok(())
    }

    /// Move one frame step forward or back, pausing playback.
    pub(in crate::editor) fn studio_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.set_studio_playing(false, cx);
        let studio = &mut self.studio;
        studio.time = stepped(studio.time, forward, studio.duration(), studio.looping);
        cx.notify();
    }

    pub(in crate::editor) fn studio_set_speed(
        &mut self,
        speed: f32,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            SPEED_RANGE.contains(&speed),
            "speed must be from {} to {}.",
            SPEED_RANGE.start(),
            SPEED_RANGE.end()
        );
        self.studio.speed = speed;
        cx.notify();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_wraps_when_looping_and_stops_otherwise() {
        let (time, playing) = advanced(0.5, 0.75, 1., true);
        assert!((time - 0.25).abs() < 1e-5 && playing);
        assert_eq!(advanced(0.5, 0.75, 1., false), (1., false));
        assert_eq!(advanced(0.2, 0.1, 0., true), (0., false));
        let (time, playing) = advanced(0.1, 0.2, 1., false);
        assert!((time - 0.3).abs() < 1e-5 && playing);
    }

    #[test]
    fn frame_steps_wrap_only_when_looping() {
        let step = 1. / STEP_FPS;
        assert!((stepped(0., true, 1., false) - step).abs() < 1e-6);
        assert_eq!(stepped(0., false, 1., false), 0.);
        assert_eq!(stepped(0., false, 1., true), 1.);
        assert_eq!(stepped(1., true, 1., true), 0.);
        assert_eq!(stepped(1., true, 1., false), 1.);
        assert_eq!(stepped(0.5, true, 0., true), 0.);
    }
}
