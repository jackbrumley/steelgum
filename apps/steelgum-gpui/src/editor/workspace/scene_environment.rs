//! The open scene's `environment` block in the Environment panel: sun,
//! ambient light, sky and fog.
//!
//! The form keeps each value as text until Save, then builds the block,
//! checks it with the scene model's rule and saves it as one undoable scene
//! edit, the same `set_environment` operation `steelgum_edit_scene` runs.

use gpui::{Context, Div, FocusHandle, KeyDownEvent, Window, div, prelude::*};
use steelgum::environment::{Ambient, Environment, Fog, Sky, Sun, SunPosition};
use steelgum::scene_edit::SceneEdit;

use super::ReviewWindow;
use crate::ui::tokens::{SPACE_1, SPACE_2, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, action, note, sidebar_row};

/// Every text field, in form order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Hour,
    Latitude,
    DayOfYear,
    North,
    DayLength,
    Direction,
    SunColor,
    Illuminance,
    AmbientColor,
    AmbientBrightness,
    SkyZenith,
    SkyHorizon,
    FogColor,
    FogRange,
}

const FIELDS: [(Field, &str, &str); 14] = [
    (Field::Hour, "environment-hour", "Hour (local solar time)"),
    (
        Field::Latitude,
        "environment-latitude",
        "Latitude (degrees north)",
    ),
    (
        Field::DayOfYear,
        "environment-day",
        "Day of the year (1–366)",
    ),
    (
        Field::North,
        "environment-north",
        "Compass heading of −Z (degrees)",
    ),
    (
        Field::DayLength,
        "environment-day-length",
        "Day length in seconds (empty: the clock stands still)",
    ),
    (
        Field::Direction,
        "environment-direction",
        "Direction toward the sun (X, Y, Z)",
    ),
    (Field::SunColor, "environment-sun-color", "Sun colour (hex)"),
    (
        Field::Illuminance,
        "environment-illuminance",
        "Sun illuminance (lux)",
    ),
    (
        Field::AmbientColor,
        "environment-ambient-color",
        "Ambient colour (hex)",
    ),
    (
        Field::AmbientBrightness,
        "environment-ambient-brightness",
        "Ambient brightness",
    ),
    (
        Field::SkyZenith,
        "environment-sky-zenith",
        "Sky overhead (hex)",
    ),
    (
        Field::SkyHorizon,
        "environment-sky-horizon",
        "Sky at the horizon (hex; the same for a flat sky)",
    ),
    (Field::FogColor, "environment-fog-color", "Fog colour (hex)"),
    (
        Field::FogRange,
        "environment-fog-range",
        "Fog start, end in metres (empty: no fog)",
    ),
];

/// How the draft places the sun.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SunMode {
    TimeOfDay,
    Direction,
}

/// An open edit of the scene's environment.
pub(super) struct EnvironmentForm {
    /// The scene text the form was opened on, so a stale save is refused.
    expected: String,
    sun: SunMode,
    shadows: bool,
    inputs: [LineInput; 14],
    focus: [FocusHandle; 14],
    issue: Option<String>,
}

/// A clear noon sky, for a scene that had no environment.
fn template() -> Environment {
    Environment {
        sun: Sun {
            position: SunPosition::TimeOfDay {
                hour: 12.,
                latitude_degrees: 0.,
                day_of_year: 80,
                north_degrees: 0.,
                day_length_seconds: None,
            },
            color: [255, 244, 229],
            illuminance: 10_000.,
            shadows: true,
        },
        ambient: Ambient {
            color: [205, 220, 255],
            brightness: 200.,
        },
        sky: Sky::Gradient {
            zenith: [62, 112, 186],
            horizon: [182, 204, 226],
        },
        fog: None,
    }
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

impl EnvironmentForm {
    fn new(expected: String, environment: &Environment, cx: &mut Context<ReviewWindow>) -> Self {
        let (sun, hour, latitude, day, north, length, direction) = match environment.sun.position {
            SunPosition::TimeOfDay {
                hour,
                latitude_degrees,
                day_of_year,
                north_degrees,
                day_length_seconds,
            } => (
                SunMode::TimeOfDay,
                hour,
                latitude_degrees,
                day_of_year,
                north_degrees,
                day_length_seconds.map_or_else(String::new, |seconds| seconds.to_string()),
                [-4., 9., 5.],
            ),
            SunPosition::Direction { from } => {
                (SunMode::Direction, 12., 0., 80, 0., String::new(), from)
            }
        };
        let (zenith, horizon) = match environment.sky {
            Sky::Color { color } => (color, color),
            Sky::Gradient { zenith, horizon } => (zenith, horizon),
        };
        let (fog_color, fog_range) = match environment.fog {
            Some(fog) => (fog.color, format!("{}, {}", fog.start, fog.end)),
            None => (horizon, String::new()),
        };
        let [x, y, z] = direction;
        let text = |field: Field| match field {
            Field::Hour => hour.to_string(),
            Field::Latitude => latitude.to_string(),
            Field::DayOfYear => day.to_string(),
            Field::North => north.to_string(),
            Field::DayLength => length.clone(),
            Field::Direction => format!("{x}, {y}, {z}"),
            Field::SunColor => hex(environment.sun.color),
            Field::Illuminance => environment.sun.illuminance.to_string(),
            Field::AmbientColor => hex(environment.ambient.color),
            Field::AmbientBrightness => environment.ambient.brightness.to_string(),
            Field::SkyZenith => hex(zenith),
            Field::SkyHorizon => hex(horizon),
            Field::FogColor => hex(fog_color),
            Field::FogRange => fog_range.clone(),
        };
        Self {
            expected,
            sun,
            shadows: environment.sun.shadows,
            inputs: FIELDS.map(|(field, _, _)| LineInput::new(text(field))),
            focus: std::array::from_fn(|_| cx.focus_handle()),
            issue: None,
        }
    }

    fn text(&self, field: Field) -> &str {
        // FIELDS lists every field in declaration order, so the
        // discriminant is its index; a test checks the order.
        self.inputs[field as usize].text().trim()
    }

    fn number(&self, field: Field) -> Result<f32, String> {
        self.text(field)
            .parse::<f32>()
            .map_err(|_| format!("Enter a number for {}.", label(field)))
    }

    fn color(&self, field: Field) -> Result<[u8; 3], String> {
        let text = self.text(field).trim_start_matches('#');
        u32::from_str_radix(text, 16)
            .ok()
            .filter(|_| text.len() == 6)
            .map(|value| {
                let [_, r, g, b] = value.to_be_bytes();
                [r, g, b]
            })
            .ok_or_else(|| format!("Enter a six-digit hex colour for {}.", label(field)))
    }

    /// The block the form describes, checked as the scene checks it.
    fn environment(&self) -> Result<Environment, String> {
        let position = match self.sun {
            SunMode::TimeOfDay => SunPosition::TimeOfDay {
                hour: self.number(Field::Hour)?,
                latitude_degrees: self.number(Field::Latitude)?,
                day_of_year: self
                    .text(Field::DayOfYear)
                    .parse()
                    .map_err(|_| "Enter a whole day of the year from 1 to 366.".to_owned())?,
                north_degrees: self.number(Field::North)?,
                day_length_seconds: match self.text(Field::DayLength) {
                    "" => None,
                    _ => Some(self.number(Field::DayLength)?),
                },
            },
            SunMode::Direction => SunPosition::Direction {
                from: crate::editor::definitions::scene_authoring::parse_vector(
                    self.text(Field::Direction),
                )?,
            },
        };
        let (zenith, horizon) = (
            self.color(Field::SkyZenith)?,
            self.color(Field::SkyHorizon)?,
        );
        let fog = match self.text(Field::FogRange) {
            "" => None,
            range => {
                let parts: Vec<f32> = range
                    .split(',')
                    .map(|part| part.trim().parse::<f32>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| "Enter the fog start and end, such as 20, 120.".to_owned())?;
                let [start, end] = <[f32; 2]>::try_from(parts)
                    .map_err(|_| "Enter the fog start and end, such as 20, 120.".to_owned())?;
                Some(Fog {
                    color: self.color(Field::FogColor)?,
                    start,
                    end,
                })
            }
        };
        let environment = Environment {
            sun: Sun {
                position,
                color: self.color(Field::SunColor)?,
                illuminance: self.number(Field::Illuminance)?,
                shadows: self.shadows,
            },
            ambient: Ambient {
                color: self.color(Field::AmbientColor)?,
                brightness: self.number(Field::AmbientBrightness)?,
            },
            sky: if zenith == horizon {
                Sky::Color { color: zenith }
            } else {
                Sky::Gradient { zenith, horizon }
            },
            fog,
        };
        environment.validate()?;
        Ok(environment)
    }

    fn shows(&self, field: Field) -> bool {
        match field {
            Field::Hour | Field::Latitude | Field::DayOfYear | Field::North | Field::DayLength => {
                self.sun == SunMode::TimeOfDay
            }
            Field::Direction => self.sun == SunMode::Direction,
            _ => true,
        }
    }
}

fn label(field: Field) -> &'static str {
    FIELDS[field as usize].2
}

impl ReviewWindow {
    /// The open scene's environment, with its form while it is being edited.
    pub(super) fn scene_environment_panel(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let heading = div()
            .font_weight(WEIGHT_HEADING)
            .text_size(TYPE_CONTROL)
            .child("Scene environment");
        let mut panel = div().flex().flex_col().gap(SPACE_2).child(heading);
        let Some(working) = self.project.review.working_text().filter(|_| !self.before) else {
            return panel.child(note(
                "Open a scene in the working tree to edit its environment.",
            ));
        };
        let current = self.project.review.after().environment();
        let Some(form) = self.project_controls.scene_environment.as_ref() else {
            panel = panel.child(note(match current {
                Some(_) => "This scene sets its own sun, ambient light, sky and fog.",
                None => "This scene uses the project's lighting. Add an environment to give it its own sun, sky and fog.",
            }));
            let template = current.cloned().unwrap_or_else(template);
            let working = working.to_owned();
            let mut buttons = div().flex().flex_wrap().gap(SPACE_1).child(
                action(
                    "edit-scene-environment",
                    if current.is_some() {
                        "Edit Environment"
                    } else {
                        "Add Environment"
                    },
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.project_controls.scene_environment =
                        Some(EnvironmentForm::new(working.clone(), &template, cx));
                    cx.notify();
                })),
            );
            if current.is_some() {
                buttons = buttons.child(
                    action("remove-scene-environment", "Remove Environment", false).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.queue_scene_edit(SceneEdit::Environment(None), cx);
                        }),
                    ),
                );
            }
            return panel.child(buttons);
        };
        let modes = [
            (SunMode::TimeOfDay, "environment-sun-time", "Time of day"),
            (
                SunMode::Direction,
                "environment-sun-direction",
                "Fixed direction",
            ),
        ];
        panel = panel
            .child(note("Sun"))
            .child(div().flex().flex_wrap().gap(SPACE_1).children(modes.map(
                |(mode, id, text)| {
                    sidebar_row(id, text, form.sun == mode).on_click(cx.listener(
                        move |view, _, _, cx| {
                            if let Some(form) = &mut view.project_controls.scene_environment {
                                form.sun = mode;
                                form.issue = None;
                                cx.notify();
                            }
                        },
                    ))
                },
            )));
        for (index, (field, id, text)) in FIELDS.iter().enumerate() {
            if !form.shows(*field) {
                continue;
            }
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .child(note(*text))
                    .child(
                        form.inputs[index]
                            .element(
                                (*id, *text),
                                &form.focus[index],
                                true,
                                window,
                                cx,
                                move |view| {
                                    view.project_controls
                                        .scene_environment
                                        .as_mut()
                                        .map(|form| &mut form.inputs[index])
                                },
                            )
                            .on_key_down(cx.listener(move |view, event, window, cx| {
                                view.environment_key(index, event, window, cx)
                            })),
                    ),
            );
        }
        let shadows = form.shadows;
        panel
            .child(
                action(
                    "environment-shadows",
                    if shadows {
                        "Sun shadows: On"
                    } else {
                        "Sun shadows: Off"
                    },
                    shadows,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(form) = &mut view.project_controls.scene_environment {
                        form.shadows = !shadows;
                        cx.notify();
                    }
                })),
            )
            .when_some(form.issue.clone(), |panel, issue| panel.child(note(issue)))
            .child(
                div()
                    .flex()
                    .gap(SPACE_1)
                    .child(
                        action("save-scene-environment", "Save Environment", false).on_click(
                            cx.listener(|view, _, _, cx| view.save_scene_environment(cx)),
                        ),
                    )
                    .child(
                        action("cancel-scene-environment", "Cancel", false).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.project_controls.scene_environment = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
    }

    fn save_scene_environment(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.project_controls.scene_environment else {
            return;
        };
        match form.environment() {
            Ok(environment) => {
                let expected = form.expected.clone();
                self.project_controls.scene_environment = None;
                self.submit_scene_edit(
                    SceneEdit::Environment(Some(environment)),
                    Some(expected),
                    None,
                    cx,
                );
            }
            Err(issue) => form.issue = Some(issue),
        }
        cx.notify();
    }

    fn environment_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.project_controls.scene_environment = None;
                cx.notify();
            }
            "enter" => self.save_scene_environment(cx),
            _ => {
                let Some(form) = &mut self.project_controls.scene_environment else {
                    return;
                };
                if !form.inputs[index].handle_key(&event.keystroke, cx) {
                    return;
                }
                form.issue = None;
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_are_listed_in_declaration_order() {
        for (index, (field, _, _)) in FIELDS.iter().enumerate() {
            assert_eq!(*field as usize, index);
        }
    }
}
