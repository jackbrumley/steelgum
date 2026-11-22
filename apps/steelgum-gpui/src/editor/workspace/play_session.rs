use gpui::{Context, Div, ScrollHandle, SharedString, div, prelude::*, px};

use super::{Job, ReviewWindow, RunState, bar};
use crate::editor::runner::{JobControl, scene_timeline::event_text};
use crate::ui::tokens::{ERROR, MUTED, SPACE_3, SPACE_4, TYPE_CAPTION, WEIGHT_HEADING};
use crate::ui::{TextSelection, action, note};

#[derive(Default)]
struct PlayText {
    scroll: ScrollHandle,
    selection: TextSelection,
}

#[derive(Default)]
pub(in crate::editor) struct PlayPanel {
    pub(in crate::editor) show_failure: bool,
    pub(in crate::editor) last_log: String,
    show_logs: bool,
    show_state: bool,
    logs: PlayText,
    events: PlayText,
}

impl PlayPanel {
    fn text_mut(&mut self, logs: bool) -> &mut PlayText {
        if logs {
            &mut self.logs
        } else {
            &mut self.events
        }
    }
}

impl ReviewWindow {
    pub(super) fn play_panel_visible(&self) -> bool {
        self.play_panel.show_failure || matches!(self.run_state, RunState::Running(Job::Play))
    }

    pub(super) fn play_session_panel(&self, cx: &mut Context<Self>) -> Div {
        let job = self.job_control.as_ref();
        let started = job.is_some_and(JobControl::player_started);
        let error = match &self.run_state {
            RunState::Finished(Err(error)) if self.play_panel.show_failure => Some(error.as_str()),
            _ => None,
        };
        let status = error
            .and_then(|message| message.lines().next())
            .unwrap_or_else(|| {
                if self.definitions.restart_pending {
                    "Restarting game…"
                } else if job.is_some_and(JobControl::cancelled) {
                    "Stopping game…"
                } else if started {
                    "Game running"
                } else if self.project.can_build() {
                    "Building game…"
                } else {
                    "Launching game…"
                }
            });
        let show_logs = !started || self.play_panel.show_logs;
        let mut heading = bar()
            .flex_wrap()
            .child(div().font_weight(WEIGHT_HEADING).child("Play Session"))
            .child(
                note(status.to_owned())
                    .min_w_0()
                    .truncate()
                    .when(error.is_some(), |line| line.text_color(ERROR)),
            )
            .child(div().flex_1());
        if started {
            for (id, title, logs) in [
                ("play-events", "Events", false),
                ("play-logs", "Logs", true),
            ] {
                heading = heading.child(
                    action(id, title, !self.play_panel.show_state && show_logs == logs).on_click(
                        cx.listener(move |view, _, _, cx| {
                            view.play_panel.show_logs = logs;
                            view.play_panel.show_state = false;
                            cx.notify();
                        }),
                    ),
                );
            }
        }
        if started {
            heading = heading.child(
                action("play-live-state", "Live State", self.play_panel.show_state).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.play_panel.show_state = true;
                        cx.notify();
                    }),
                ),
            );
        }
        if self.play_panel.show_failure {
            heading = heading.child(
                action("play-back-to-scene", "Back to Scene", false).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.dismiss_play_failure();
                        cx.notify();
                    },
                )),
            );
        }

        if started && self.play_panel.show_state {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(heading)
                .child(
                    div()
                        .id("play-live-values")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(SPACE_4)
                        .when(self.live_state().is_empty(), |panel| {
                            panel.child(note("Waiting for game state…"))
                        })
                        .children(self.live_state().iter().map(|(name, value)| {
                            div()
                                .flex()
                                .justify_between()
                                .gap(SPACE_3)
                                .child(note(name.replace('-', " ")))
                                .child(note(value.to_string()))
                        })),
                );
        }

        let (feed, live, label, empty) = if show_logs {
            let log = job.map_or_else(|| self.play_panel.last_log.clone(), JobControl::output);
            let log = if log.is_empty() {
                error.unwrap_or("").to_owned()
            } else {
                log
            };
            (
                &self.play_panel.logs,
                log,
                "Play session logs",
                "Waiting for output…",
            )
        } else {
            let events = self
                .live_scene_events()
                .iter()
                .map(|event| {
                    let (title, details) = event_text(event);
                    format!("{title} · {details}")
                })
                .collect::<Vec<_>>()
                .join("\n");
            (
                &self.play_panel.events,
                events,
                "Play session events",
                "Waiting for gameplay events…",
            )
        };
        let live = SharedString::from(live);
        let displayed = feed.selection.display(&live);
        if displayed != live {
            heading = heading.child(action("resume-play-output", "Resume Live", false).on_click(
                cx.listener(move |view, _, _, cx| {
                    let feed = view.play_panel.text_mut(show_logs);
                    feed.selection.clear();
                    feed.scroll.scroll_to_bottom();
                    cx.notify();
                }),
            ));
        }
        // Follow incoming lines while at the end, and preserve the scroll position
        // while the reader is selecting text or reviewing earlier output.
        if !feed.selection.holds_position()
            && feed.scroll.offset().y + feed.scroll.max_offset().y <= px(2.)
        {
            feed.scroll.scroll_to_bottom();
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(heading)
            .child(
                div()
                    .id(if show_logs {
                        "play-session-log"
                    } else {
                        "play-session-events"
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&feed.scroll)
                    .px(SPACE_4)
                    .py(SPACE_3)
                    .text_color(MUTED)
                    .when(displayed.is_empty(), |feed| feed.child(note(empty)))
                    .when(!displayed.is_empty(), |pane| {
                        pane.child(
                            div()
                                .text_size(TYPE_CAPTION)
                                .when(show_logs, |text| text.font_family("monospace"))
                                .child(feed.selection.element(
                                    label,
                                    &self.play_text_focus,
                                    displayed,
                                    cx,
                                    move |view| &mut view.play_panel.text_mut(show_logs).selection,
                                )),
                        )
                    }),
            )
    }
}
