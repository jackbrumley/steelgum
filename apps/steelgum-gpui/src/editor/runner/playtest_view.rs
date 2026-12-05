use std::path::Path;
use std::sync::Arc;

use gpui::{AnyElement, Context, Div, Image, SharedString, div, img, prelude::*, px};

use steelgum::playtest::{ObservedRoute, report::Assertion};

use super::{HistoryView, ReviewWindow, RunResult, history};
use crate::editor::runner::scene_timeline::scene_timeline;
use crate::ui::tokens::{DIFF_ADDED, ERROR, SPACE_1, SPACE_2};
use crate::ui::{
    sidebar_command, sidebar_heading, sidebar_list, sidebar_note, sidebar_row, sidebar_run_command,
    text_tooltip,
};
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(in crate::editor) fn playtest_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tests = &self.definitions.playtests;
        if tests.routes.is_empty() && tests.issue.is_none() && tests.history.route.is_none() {
            return None;
        }
        let running = self.run_state.busy();
        Some(
            sidebar_list()
                .child(sidebar_heading("Playtests"))
                .when_some(tests.issue.as_ref(), |pane, issue| {
                    pane.child(sidebar_note(issue.clone()).text_color(ERROR))
                })
                .when_some(tests.observed_status.as_ref(), |pane, status| {
                    pane.child(match status {
                        Ok(route) => sidebar_note(format!("Saved {}", route.display())),
                        Err(issue) => sidebar_note(issue.clone()).text_color(ERROR),
                    })
                })
                .children(tests.routes.iter().map(|route| {
                    let path = route.clone();
                    let title = route_title(route);
                    let key = SharedString::from(format!("playtest-{}", route.display()));
                    // The name leads, so a narrow sidebar cuts the name
                    // rather than hiding it behind "Run", and keeps both
                    // ends of names that share a start, such as range-kits
                    // and range-traversal.
                    let label = format!("Run {title}");
                    let run = sidebar_run_command(
                        key,
                        div().truncate().text_ellipsis_middle().child(title.clone()),
                        false,
                    )
                    .w_auto()
                    .flex_1()
                    .min_w_0()
                    .aria_label(label.clone())
                    .tooltip(text_tooltip(label))
                    .tab_stop(!running);
                    let run = if running {
                        run
                    } else {
                        run.on_click(
                            cx.listener(move |view, _, _, cx| view.run_playtest(path.clone(), cx)),
                        )
                    };
                    let route = route.clone();
                    div().flex().items_center().gap(SPACE_1).child(run).child(
                        sidebar_row(
                            SharedString::from(format!("playtest-history-{}", route.display())),
                            "History",
                            tests.history.route.as_ref() == Some(&route),
                        )
                        .w_auto()
                        .whitespace_nowrap()
                        .aria_label(format!("View {title} history"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_playtest_history(route.clone(), cx);
                        })),
                    )
                }))
                .when(tests.history.route.is_some(), |pane| {
                    pane.child(self.playtest_history(&tests.history, cx))
                })
                .into_any_element(),
        )
    }

    fn playtest_history(&self, history: &HistoryView, cx: &mut Context<Self>) -> Div {
        let selected = history
            .entries
            .iter()
            .find(|entry| Some(&entry.path) == history.selected.as_ref());
        let baseline = history
            .entries
            .iter()
            .find(|entry| Some(&entry.path) == history.baseline.as_ref());
        sidebar_list()
            .gap(SPACE_1)
            .mt(SPACE_2)
            .child(sidebar_heading(
                history
                    .route
                    .as_deref()
                    .map_or("History".to_owned(), |route| {
                        format!("{} history", route_title(route))
                    }),
            ))
            .when_some(history.issue.as_ref(), |pane, issue| {
                pane.child(sidebar_note(issue.clone()).text_color(ERROR))
            })
            .when(history.pending.is_some(), |pane| {
                pane.child(sidebar_note("Loading saved runs…"))
            })
            .when(
                history.pending.is_none()
                    && history.fresh.is_none()
                    && history.entries.is_empty()
                    && history.issue.is_none(),
                |pane| pane.child(sidebar_note("No saved runs")),
            )
            .children(history.entries.iter().map(|entry| {
                let path = entry.path.clone();
                let compare_path = path.clone();
                let label = run_label(entry);
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_1)
                    .child(
                        sidebar_command(
                            SharedString::from(path.to_string_lossy().into_owned()),
                            div().truncate().child(label.clone()),
                            Some(&entry.path) == history.selected.as_ref(),
                        )
                        .w_auto()
                        .flex_1()
                        .min_w_0()
                        .aria_label(format!("Show {label}"))
                        .tooltip(text_tooltip(label.clone()))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.select_playtest_run(path.clone(), cx)
                        })),
                    )
                    .when(Some(&entry.path) != history.selected.as_ref(), |row| {
                        let comparing = Some(&entry.path) == history.baseline.as_ref();
                        row.child(
                            sidebar_row(
                                SharedString::from(format!("compare-{}", compare_path.display())),
                                if comparing { "Clear" } else { "Compare" },
                                comparing,
                            )
                            .w_auto()
                            .whitespace_nowrap()
                            .aria_label(if comparing {
                                "Clear comparison".to_owned()
                            } else {
                                format!("Compare with {label}")
                            })
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    let history = &mut view.definitions.playtests.history;
                                    history.baseline = (history.baseline.as_ref()
                                        != Some(&compare_path))
                                    .then(|| compare_path.clone());
                                    cx.notify();
                                },
                            )),
                        )
                    })
            }))
            .when_some(history.fresh.as_ref(), |pane, fresh| {
                pane.child(self.playtest_result(fresh, cx))
                    .when(
                        history.issue.is_none() && history.preview.is_none(),
                        |pane| pane.child(sidebar_note("Saving this run…")),
                    )
                    .when_some(history.preview.as_ref(), |pane, preview| {
                        pane.child(preview_image(preview))
                    })
            })
            .when_some(selected, |pane, selected| {
                let current = &selected.record.result;
                pane.when_some(
                    baseline.filter(|baseline| baseline.path != selected.path),
                    |pane, baseline| pane.child(compare_runs(current, baseline)),
                )
                .child(self.playtest_result(current, cx))
                .child(saved_capture(
                    &selected.record.capture,
                    history.preview.as_ref(),
                ))
            })
    }

    fn playtest_result(&self, result: &RunResult, cx: &mut Context<Self>) -> AnyElement {
        let scene = result.inspect_scene.clone();
        let object = result.inspect.clone();
        let ticks = result.report.ticks;
        let goal = if result.expected_trigger.is_empty() {
            ""
        } else if result.report.goal_reached {
            " · reached goal"
        } else {
            " · goal missed"
        };
        sidebar_list()
            .mt(SPACE_2)
            .child(
                sidebar_note(format!("{} · {ticks} ticks{goal}", status(result.passed)))
                    .text_color(status_color(result.passed)),
            )
            .child(sidebar_note(format!(
                "{} · {}",
                result.route.display(),
                result.scene.display()
            )))
            .when(result.report.assertions.is_empty(), |pane| {
                pane.child(sidebar_note(format!(
                    "{} → {} · {}",
                    result.expected_trigger,
                    result.expected_door,
                    if result.expected_event {
                        "triggered"
                    } else {
                        "missed"
                    },
                )))
            })
            .children(
                result
                    .report
                    .assertions
                    .iter()
                    .take(10)
                    .enumerate()
                    .map(|(index, assertion)| self.playtest_assertion(index, assertion, cx)),
            )
            .children(result.report.scenes.iter().take(10).map(|visited| {
                let short = visited.sha256.get(..12).unwrap_or(&visited.sha256);
                sidebar_note(format!("{} · {short}", visited.scene.display()))
            }))
            .children(result.report.transitions.iter().take(10).enumerate().map(
                |(index, transition)| {
                    let (scene, arrival) = (transition.to.clone(), transition.arrival.clone());
                    sidebar_command(
                        ("playtest-transition", index),
                        div().min_w_0().child(format!(
                            "Tick {} · {} / {} → {} / {}",
                            transition.tick,
                            transition.from.display(),
                            transition.exit,
                            transition.to.display(),
                            transition.arrival
                        )),
                        false,
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_scene_for_object(scene.clone(), arrival.clone(), cx);
                    }))
                },
            ))
            .when_some(
                scene_timeline("Run timeline", &result.report.scene_events, cx),
                |pane, timeline| pane.child(timeline),
            )
            .when(result.report.scene_events.is_empty(), |pane| {
                pane.children(result.report.events.iter().take(10).map(|event| {
                    sidebar_note(format!(
                        "Tick {} · {} opened {}",
                        event.tick, event.trigger, event.door
                    ))
                }))
            })
            .child(
                sidebar_command(
                    "inspect-playtest-object",
                    format!("Inspect {object}"),
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.open_scene_for_object(scene.clone(), object.clone(), cx);
                })),
            )
            .when(result.has_observed_route(), |pane| {
                let saving = self.definitions.playtests.saving_observed;
                let enabled = !saving && !self.project_busy();
                let button = sidebar_command(
                    "save-observed-route",
                    if saving {
                        "Saving observed route…"
                    } else {
                        "Save Observed Route"
                    },
                    false,
                )
                .tab_stop(enabled);
                let observed =
                    ObservedRoute::from_run(result).map_err(|error| ErrorChain(&error).to_string());
                pane.child(if enabled {
                    button.on_click(cx.listener(move |view, _, _, cx| {
                        view.save_observed_route(observed.clone(), cx);
                    }))
                } else {
                    button
                })
            })
            .into_any_element()
    }

    fn playtest_assertion(
        &self,
        index: usize,
        assertion: &Assertion,
        cx: &mut Context<Self>,
    ) -> Div {
        sidebar_list()
            .child(
                sidebar_note(format!(
                    "{} · {}",
                    status(assertion.passed),
                    assertion.label
                ))
                .text_color(status_color(assertion.passed)),
            )
            .child(sidebar_note(assertion.detail.clone()))
            .when_some(
                assertion
                    .scene
                    .clone()
                    .zip(assertion.object.clone())
                    .filter(|_| !assertion.passed),
                |row, (scene, object)| {
                    row.child(
                        sidebar_command(
                            ("playtest-failure", index),
                            format!("Inspect {object}"),
                            false,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.open_scene_for_object(scene.clone(), object.clone(), cx);
                        })),
                    )
                },
            )
    }
}

/// A route's title is its file name without `.json`, dashes as spaces.
/// `playtest::routes` lists only `.json` files, so the stem exists; a path
/// without one is shown whole rather than as an empty title.
fn route_title(path: &Path) -> String {
    path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().replace('-', " "),
    )
}

fn run_label(entry: &history::SavedRun) -> String {
    let finished_at = chrono::DateTime::from_timestamp_millis(entry.record.finished_at)
        .map_or_else(
            || entry.record.finished_at.to_string(),
            |time| {
                time.with_timezone(&chrono::Local)
                    .format("%b %e %H:%M:%S")
                    .to_string()
            },
        );
    format!("{} · {finished_at}", status(entry.record.result.passed))
}

fn status(passed: bool) -> &'static str {
    if passed { "Passed" } else { "Failed" }
}

fn status_color(passed: bool) -> gpui::Rgba {
    if passed { DIFF_ADDED } else { ERROR }
}

fn compare_runs(current: &RunResult, baseline: &history::SavedRun) -> Div {
    let old = &baseline.record.result;
    let delta = i64::from(current.report.ticks) - i64::from(old.report.ticks);
    sidebar_list()
        .mt(SPACE_2)
        .child(sidebar_heading("Compared with"))
        .child(sidebar_note(run_label(baseline)))
        .child(sidebar_note(format!(
            "{} → {} · {delta:+} ticks",
            status(old.passed),
            status(current.passed)
        )))
        .children(
            current
                .report
                .assertions
                .iter()
                .take(10)
                .filter_map(|assertion| {
                    let prior = old
                        .report
                        .assertions
                        .iter()
                        .find(|prior| prior.id == assertion.id)?;
                    if prior.passed != assertion.passed {
                        Some(sidebar_note(format!(
                            "{} · {} → {}",
                            assertion.label,
                            status(prior.passed),
                            status(assertion.passed)
                        )))
                    } else if prior.detail != assertion.detail {
                        Some(sidebar_note(format!(
                            "{} · {} → {}",
                            assertion.label, prior.detail, assertion.detail
                        )))
                    } else {
                        None
                    }
                }),
        )
}

fn saved_capture(
    capture: &history::Capture,
    preview: Option<&Result<Arc<Image>, String>>,
) -> AnyElement {
    match (capture, preview) {
        (history::Capture::Unavailable(message), _) => {
            sidebar_note(format!("Capture unavailable · {message}")).into_any_element()
        }
        (_, Some(preview)) => preview_image(preview),
        (_, None) => sidebar_note("Loading saved capture…").into_any_element(),
    }
}

fn preview_image(preview: &Result<Arc<Image>, String>) -> AnyElement {
    match preview {
        Ok(image) => img(Arc::clone(image))
            .w_full()
            .h(px(158.))
            .object_fit(gpui::ObjectFit::Contain)
            .aria_label("Viewport capture of the tested scene")
            .into_any_element(),
        Err(message) => sidebar_note(format!("Capture unavailable · {message}")).into_any_element(),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use gpui::{
        AppContext, Entity, HeadlessAppContext, Render, ScrollHandle, Window,
        current_headless_renderer, size,
    };
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::{editor::Project, ui::tokens::SIDEBAR_ROW_HEIGHT};

    struct PlaytestSidebar {
        review: Entity<ReviewWindow>,
        scroll: ScrollHandle,
    }

    impl Render for PlaytestSidebar {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let controls = self
                .review
                .update(cx, |view, cx| view.playtest_controls(cx));
            sidebar_list()
                .id("narrow-playtest-sidebar")
                .w(px(152.))
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .children(controls)
        }
    }

    #[test]
    #[ignore = "requires an available Vulkan adapter"]
    fn long_playtest_names_fit_on_one_sidebar_row() -> anyhow::Result<()> {
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new("sans-serif")),
            Arc::new(()),
            current_headless_renderer,
        );
        let project = Project::demo(crate::demo()?);
        let window = app.open_window(size(px(320.), px(360.)), |_, cx| {
            let review = cx.new(|cx| {
                let mut review = ReviewWindow::new(project, cx);
                review.definitions.playtests.routes =
                    vec![PathBuf::from("playtests/connected-rooms.json")];
                review
            });
            cx.new(|_| PlaytestSidebar {
                review,
                scroll: ScrollHandle::new(),
            })
        })?;
        app.capture_screenshot(window.into())?;
        app.update(|cx| {
            window.update(cx, |view, _, _| {
                let controls = view.scroll.bounds_for_item(0).unwrap();
                assert!(
                    controls.size.height < SIDEBAR_ROW_HEIGHT * 3.,
                    "the heading and run control wrapped to {controls:?}",
                );
            })
        })?;
        Ok(())
    }
}
