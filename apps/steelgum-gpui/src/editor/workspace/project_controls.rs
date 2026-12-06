use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use gpui::{
    Context, DispatchPhase, Div, FocusHandle, MouseButton, Window, canvas, div, prelude::*, px,
};
use steelgum::{
    day_cycle::DayCycle,
    environment::Clock,
    game_settings::GameSetting,
    project::{save_day_cycle, save_game_setting},
};

use super::{ReviewWindow, Tool, app_settings::SettingsPage};
use crate::ui::{
    LineInput, action, note,
    tokens::{ACCENT, BORDER, SPACE_1, SPACE_2},
};
use steelgum_platform::error_chain::ErrorChain;

#[path = "scene_environment.rs"]
mod scene_environment;

type SceneLocation = (PathBuf, PathBuf);

#[derive(Default)]
pub(in crate::editor) struct ProjectControls {
    preview: Option<(SceneLocation, f32)>,
    playback: Option<Instant>,
    speed: usize,
    environment: Option<EnvironmentDraft>,
    scene_environment: Option<scene_environment::EnvironmentForm>,
    setting: Option<SettingDraft>,
}

struct EnvironmentDraft {
    location: SceneLocation,
    expected: DayCycle,
    key: usize,
    fields: [LineInput; 9],
    focus: [FocusHandle; 9],
}

struct SettingDraft {
    root: PathBuf,
    expected: GameSetting,
    input: LineInput,
    focus: FocusHandle,
}

const FIELD_NAMES: [(&str, &str); 9] = [
    ("environment-start", "Game start hour"),
    ("environment-length", "Day length (seconds)"),
    ("environment-key-hour", "Keyframe hour"),
    ("environment-azimuth", "Sun azimuth (degrees)"),
    ("environment-elevation", "Sun elevation (degrees)"),
    ("environment-background", "Sky RGB"),
    ("environment-sun-color", "Sun RGB"),
    ("environment-ambient", "Ambient brightness"),
    ("environment-lux", "Sun illuminance"),
];
const SPEEDS: [f32; 3] = [1., 10., 60.];

impl EnvironmentDraft {
    fn new(
        location: SceneLocation,
        expected: DayCycle,
        key: usize,
        cx: &mut Context<ReviewWindow>,
    ) -> Self {
        let frame = &expected.keyframes[key];
        let rgb = |[r, g, b]: [u8; 3]| format!("{r}, {g}, {b}");
        let fields = [
            expected.start_hour.to_string(),
            expected.day_seconds.to_string(),
            frame.hour.to_string(),
            frame.azimuth_degrees.to_string(),
            frame.elevation_degrees.to_string(),
            rgb(frame.background),
            rgb(frame.sun_color),
            frame.ambient_brightness.to_string(),
            frame.sun_illuminance.to_string(),
        ]
        .map(LineInput::new);
        Self {
            location,
            expected,
            key,
            fields,
            focus: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    fn updated(&self) -> anyhow::Result<DayCycle> {
        let number = |index: usize| {
            self.fields[index]
                .text()
                .trim()
                .parse::<f32>()
                .map_err(|_| anyhow::anyhow!("Enter a number for {}.", FIELD_NAMES[index].1))
        };
        let color = |index: usize| {
            let parts = self.fields[index]
                .text()
                .split(',')
                .map(|part| part.trim().parse::<u8>())
                .collect::<Result<Vec<_>, _>>()?;
            <[u8; 3]>::try_from(parts).map_err(|_| {
                anyhow::anyhow!("Enter three RGB channels for {}.", FIELD_NAMES[index].1)
            })
        };
        let mut cycle = self.expected.clone();
        cycle.start_hour = number(0)?;
        cycle.day_seconds = number(1)?;
        let key = &mut cycle.keyframes[self.key];
        key.hour = number(2)?;
        key.azimuth_degrees = number(3)?;
        key.elevation_degrees = number(4)?;
        key.background = color(5)?;
        key.sun_color = color(6)?;
        key.ambient_brightness = number(7)?;
        key.sun_illuminance = number(8)?;
        cycle.keyframes.sort_by(|a, b| a.hour.total_cmp(&b.hour));
        cycle.validate().map_err(anyhow::Error::msg)?;
        Ok(cycle)
    }
}

impl ReviewWindow {
    pub(in crate::editor) fn scene_day_cycle(&self) -> Option<&DayCycle> {
        self.project.source.as_ref()?;
        let rendering = self.project.manifest.as_ref()?.rendering.as_ref()?;
        let scene = self.project.review.after().uuid();
        rendering.scene(scene)?.day_cycle.as_ref()
    }

    /// The time the viewport draws the scene at: the Environment panel's
    /// preview hour for a scene with a day cycle, otherwise its start.
    pub(in crate::editor) fn preview_clock(&self) -> Clock {
        match self.scene_day_cycle() {
            Some(cycle) => Clock {
                hour: Some(self.preview_hour(cycle)),
                elapsed_seconds: 0.,
            },
            None => Clock::START,
        }
    }

    fn preview_hour(&self, cycle: &DayCycle) -> f32 {
        self.project_controls
            .preview
            .as_ref()
            .filter(|(location, _)| self.project.source.as_ref() == Some(location))
            .map_or(cycle.start_hour, |(_, hour)| *hour)
    }

    fn set_preview_hour(&mut self, hour: f32, cx: &mut Context<Self>) {
        if let Some(location) = self.project.source.clone() {
            self.project_controls.preview = Some((location, hour.rem_euclid(24.)));
            cx.notify();
        }
    }

    fn scrub_preview(&mut self, hour: f32, cx: &mut Context<Self>) {
        self.project_controls.playback = None;
        self.set_preview_hour(hour.clamp(0., 23.999), cx);
    }

    fn toggle_day_playback(&mut self, cx: &mut Context<Self>) {
        if self.project_controls.playback.take().is_some() {
            cx.notify();
            return;
        }
        let Some(location) = self.project.source.clone() else {
            return;
        };
        let started = Instant::now();
        self.project_controls.playback = Some(started);
        cx.spawn(async move |entity, cx| {
            let mut previous = started;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(67))
                    .await;
                let active = entity.update(cx, |view, cx| {
                    if view.project_controls.playback != Some(started) {
                        return false;
                    }
                    if view.project.source.as_ref() != Some(&location)
                        || view.tool != Some(Tool::SettingsPage(SettingsPage::Environment))
                        || view.play_panel_visible()
                    {
                        view.project_controls.playback = None;
                        return false;
                    }
                    let Some(cycle) = view.scene_day_cycle() else {
                        view.project_controls.playback = None;
                        return false;
                    };
                    let now = Instant::now();
                    let delta = now.duration_since(previous).as_secs_f32();
                    previous = now;
                    let hour = view.preview_hour(cycle)
                        + delta * 24. * SPEEDS[view.project_controls.speed] / cycle.day_seconds;
                    view.set_preview_hour(hour, cx);
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// The scene's own environment, then the project's day cycle for it.
    pub(super) fn environment_panel(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(self.scene_environment_panel(window, cx))
            .child(self.day_cycle_panel(window, cx))
    }

    fn day_cycle_panel(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(cycle) = self.scene_day_cycle() else {
            return div().child(note("This scene has no day cycle."));
        };
        let hour = self.preview_hour(cycle);
        let minutes = (hour * 60.) as u32;
        let entity = cx.weak_entity();
        let timeline = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                let hour_at =
                    move |x: gpui::Pixels| ((x - bounds.origin.x).0 / bounds.size.width.0) * 24.;
                let dragging = entity.clone();
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.pressed_button == Some(MouseButton::Left)
                        && bounds.contains(&event.position)
                    {
                        let _ = dragging.update(cx, |view, cx| {
                            view.scrub_preview(hour_at(event.position.x), cx)
                        });
                    }
                });
                window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && bounds.contains(&event.position)
                    {
                        let _ = entity.update(cx, |view, cx| {
                            view.scrub_preview(hour_at(event.position.x), cx)
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        let playing = self.project_controls.playback.is_some();
        let speed = self.project_controls.speed;
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(note(format!(
                "Preview {:02}:{:02}",
                minutes / 60,
                minutes % 60
            )))
            .child(
                div()
                    .relative()
                    .h(px(20.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .bg(BORDER)
                            .child(div().w(gpui::relative(hour / 24.)).h_full().bg(ACCENT)),
                    )
                    .child(timeline),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(note("00:00"))
                    .child(note("12:00"))
                    .child(note("24:00")),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(SPACE_1)
                    .child(
                        action("day-play", if playing { "Pause" } else { "Play" }, playing)
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_day_playback(cx))),
                    )
                    .child(
                        action("day-speed", format!("{}×", SPEEDS[speed]), false).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.project_controls.speed =
                                    (view.project_controls.speed + 1) % SPEEDS.len();
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        action("day-reset", "Reset preview", false).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.project_controls.preview = None;
                                view.project_controls.playback = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(note(format!(
                "Game starts at {:05.2} h · {:.0} s per day",
                cycle.start_hour, cycle.day_seconds
            )))
            .child(note("Lighting keyframes"));
        for (index, frame) in cycle.keyframes.iter().enumerate() {
            let frame_hour = frame.hour;
            panel = panel.child(
                crate::ui::sidebar_action(
                    gpui::SharedString::from(format!("day-frame-{index}")),
                    format!("{frame_hour:05.2} h"),
                    self.project_controls
                        .environment
                        .as_ref()
                        .is_some_and(|draft| draft.key == index),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.scrub_preview(frame_hour, cx);
                    if let Some((location, cycle)) = view
                        .project
                        .source
                        .clone()
                        .zip(view.scene_day_cycle().cloned())
                    {
                        view.project_controls.environment =
                            Some(EnvironmentDraft::new(location, cycle, index, cx));
                    }
                    cx.notify();
                })),
            );
        }
        if let Some(draft) = self
            .project_controls
            .environment
            .as_ref()
            .filter(|draft| self.project.source.as_ref() == Some(&draft.location))
        {
            panel = panel
                .children(FIELD_NAMES.into_iter().enumerate().map(|(index, id)| {
                    div().child(note(id.1)).child(draft.fields[index].element(
                        id,
                        &draft.focus[index],
                        true,
                        window,
                        cx,
                        move |view| {
                            Some(&mut view.project_controls.environment.as_mut()?.fields[index])
                        },
                    ))
                }))
                .child(
                    div()
                        .flex()
                        .gap(SPACE_1)
                        .child(
                            action("save-cycle", "Save cycle", false)
                                .on_click(cx.listener(|view, _, _, cx| view.save_environment(cx))),
                        )
                        .child(
                            action("cancel-cycle", "Cancel", false).on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.project_controls.environment = None;
                                    cx.notify();
                                },
                            )),
                        ),
                );
        }
        panel
    }

    fn save_environment(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.project_controls.environment.as_ref() else {
            return;
        };
        if self.project.source.as_ref() != Some(&draft.location) {
            return;
        }
        let scene = self.project.review.after().uuid();
        let result = draft.updated().and_then(|updated| {
            Ok(save_day_cycle(
                &draft.location.0,
                scene,
                &draft.expected,
                &updated,
            )?)
        });
        match result {
            Ok(receipt) => {
                self.project_controls.environment = None;
                self.record_manifest_edit(receipt, "edit day cycle");
                self.refresh(cx);
            }
            Err(error) => self.status = Some(ErrorChain(error.as_ref()).to_string()),
        }
        cx.notify();
    }

    pub(super) fn game_settings_panel(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let settings = self
            .project
            .manifest
            .as_ref()
            .map_or(&[][..], |manifest| &manifest.game_settings);
        let mut panel = div().flex().flex_col().gap(SPACE_2);
        if settings.is_empty() {
            return panel.child(note("This game has no declared settings."));
        }
        for setting in settings {
            let expected = setting.clone();
            panel = panel.child(
                div()
                    .child(note(format!(
                        "{} · {} {}",
                        setting.label,
                        setting.effective_value(),
                        setting.unit
                    )))
                    .child(note(format!(
                        "Default {} · range {}–{} {}",
                        setting.default, setting.min, setting.max, setting.unit
                    )))
                    .child(
                        crate::ui::sidebar_action(
                            gpui::SharedString::from(format!("edit-setting-{}", setting.id)),
                            "Edit",
                            false,
                        )
                        .on_click(cx.listener(
                            move |view, _, window, cx| {
                                if let Some((root, _)) = &view.project.source {
                                    let focus = cx.focus_handle();
                                    focus.focus(window, cx);
                                    view.project_controls.setting = Some(SettingDraft {
                                        root: root.clone(),
                                        expected: expected.clone(),
                                        input: LineInput::new(
                                            expected.effective_value().to_string(),
                                        ),
                                        focus,
                                    });
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            );
        }
        if let Some(draft) = self.project_controls.setting.as_ref().filter(|draft| {
            self.project
                .source
                .as_ref()
                .is_some_and(|(root, _)| root == &draft.root)
        }) {
            panel =
                panel
                    .child(note(draft.expected.label.clone()))
                    .child(draft.input.element(
                        ("game-setting-value", "Game setting value"),
                        &draft.focus,
                        true,
                        window,
                        cx,
                        |view| Some(&mut view.project_controls.setting.as_mut()?.input),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(SPACE_1)
                            .child(action("save-game-setting", "Save", false).on_click(
                                cx.listener(|view, _, _, cx| view.save_setting(false, cx)),
                            ))
                            .child(
                                action("reset-game-setting", "Reset to default", false).on_click(
                                    cx.listener(|view, _, _, cx| view.save_setting(true, cx)),
                                ),
                            )
                            .child(action("cancel-game-setting", "Cancel", false).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.project_controls.setting = None;
                                    cx.notify();
                                }),
                            )),
                    );
        }
        panel
    }

    fn save_setting(&mut self, reset: bool, cx: &mut Context<Self>) {
        let Some(draft) = self.project_controls.setting.as_ref() else {
            return;
        };
        if self
            .project
            .source
            .as_ref()
            .is_none_or(|(root, _)| root != &draft.root)
        {
            return;
        }
        let result = (|| -> anyhow::Result<_> {
            let value = if reset {
                None
            } else {
                let value = draft.input.text().trim().parse::<f32>()?;
                anyhow::ensure!(
                    (draft.expected.min..=draft.expected.max).contains(&value),
                    "Enter a value within the declared range."
                );
                Some(value)
            };
            Ok(save_game_setting(&draft.root, &draft.expected, value)?)
        })();
        match result {
            Ok(receipt) => {
                self.project_controls.setting = None;
                self.record_manifest_edit(receipt, "edit game setting");
                self.refresh(cx);
            }
            Err(error) => self.status = Some(ErrorChain(error.as_ref()).to_string()),
        }
        cx.notify();
    }
}
