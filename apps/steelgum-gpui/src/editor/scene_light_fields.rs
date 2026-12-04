//! The light fields of an object in the Properties form.
//!
//! An object can carry no light, a point light or a spot light. The form
//! keeps the typed values as text until Apply, then checks them with the
//! same rule the scene model uses, so the error names the field at fault.

use gpui::{Context, Div, FocusHandle, KeyDownEvent, Window, div, prelude::*};
use steelgum::SceneObject;
use steelgum::scene_lights::Light;

use super::Draft;
use crate::editor::ReviewWindow;
use crate::ui::tokens::{SPACE_1, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, note, sidebar_row};

/// Field IDs and labels, in form order. The cone applies to spot lights only.
const FIELDS: [(&str, &str); 4] = [
    ("light-color", "Light colour (hex)"),
    ("light-intensity", "Intensity (lumens)"),
    ("light-range", "Range (metres)"),
    ("light-cone", "Cone (degrees)"),
];
const COLOR: usize = 0;
const INTENSITY: usize = 1;
const RANGE: usize = 2;
const CONE: usize = 3;

/// The kind of light the draft gives the object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LightKind {
    None,
    Point,
    Spot,
}

/// The draft light of one object.
pub(super) struct LightFields {
    kind: LightKind,
    inputs: [LineInput; 4],
    focus: [FocusHandle; 4],
}

impl LightFields {
    pub(super) fn new<V>(object: &SceneObject, cx: &mut Context<V>) -> Self {
        // A new light starts as a warm 800 lm lamp reaching 8 m.
        let (kind, color, intensity, range, cone) = match object.light {
            None => (LightKind::None, [255, 236, 210], 800., 8., 60.),
            Some(Light::Point {
                color,
                intensity,
                range,
            }) => (LightKind::Point, color, intensity, range, 60.),
            Some(Light::Spot {
                color,
                intensity,
                range,
                cone_degrees,
            }) => (LightKind::Spot, color, intensity, range, cone_degrees),
        };
        let [r, g, b] = color;
        Self {
            kind,
            inputs: [
                format!("#{r:02x}{g:02x}{b:02x}"),
                intensity.to_string(),
                range.to_string(),
                cone.to_string(),
            ]
            .map(LineInput::new),
            focus: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    /// The light the draft describes, checked as the scene checks it.
    pub(super) fn light(&self) -> Result<Option<Light>, String> {
        let number = |index: usize| {
            self.inputs[index]
                .text()
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("Enter a number for {}.", FIELDS[index].1))
        };
        let text = self.inputs[COLOR].text().trim().trim_start_matches('#');
        let color = u32::from_str_radix(text, 16)
            .ok()
            .filter(|_| text.len() == 6)
            .map(|value| {
                let [_, r, g, b] = value.to_be_bytes();
                [r, g, b]
            });
        let light = match self.kind {
            LightKind::None => return Ok(None),
            LightKind::Point => Light::Point {
                color: color.ok_or("Enter a six-digit hex light colour, such as #ffecd2.")?,
                intensity: number(INTENSITY)?,
                range: number(RANGE)?,
            },
            LightKind::Spot => Light::Spot {
                color: color.ok_or("Enter a six-digit hex light colour, such as #ffecd2.")?,
                intensity: number(INTENSITY)?,
                range: number(RANGE)?,
                cone_degrees: number(CONE)?,
            },
        };
        light.validate()?;
        Ok(Some(light))
    }

    fn visible_fields(&self) -> usize {
        match self.kind {
            LightKind::None => 0,
            LightKind::Point => CONE,
            LightKind::Spot => FIELDS.len(),
        }
    }
}

/// How an object's light reads in its summary.
pub(super) fn light_summary(light: &Light) -> String {
    let [r, g, b] = light.color();
    match light {
        Light::Point {
            intensity, range, ..
        } => format!("Light · Point · #{r:02x}{g:02x}{b:02x} · {intensity} lm · {range} m"),
        Light::Spot {
            intensity,
            range,
            cone_degrees,
            ..
        } => format!(
            "Light · Spot · #{r:02x}{g:02x}{b:02x} · {intensity} lm · {range} m · {cone_degrees}°"
        ),
    }
}

impl ReviewWindow {
    /// The light controls while an object is being edited.
    pub(super) fn light_fields(
        &self,
        draft: &Draft,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let fields = &draft.light;
        let kinds = [
            (LightKind::None, "light-none", "No light"),
            (LightKind::Point, "light-point", "Point"),
            (LightKind::Spot, "light-spot", "Spot"),
        ];
        let mut pane = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .text_size(TYPE_CONTROL)
                    .child("Light"),
            )
            .child(div().flex().flex_wrap().gap(SPACE_1).children(kinds.map(
                |(kind, id, label)| {
                    sidebar_row(id, label, fields.kind == kind).on_click(cx.listener(
                        move |view, _, _, cx| {
                            if let Some(draft) = &mut view.definitions.authoring.draft {
                                draft.light.kind = kind;
                                draft.issue = None;
                                cx.notify();
                            }
                        },
                    ))
                },
            )));
        if fields.kind == LightKind::Spot {
            pane = pane.child(note("A spot shines along the object's local −Y axis."));
        }
        for (index, (id, label)) in FIELDS.iter().enumerate().take(fields.visible_fields()) {
            pane = pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .child(note(*label))
                    .child(
                        fields.inputs[index]
                            .element(
                                (*id, *label),
                                &fields.focus[index],
                                true,
                                window,
                                cx,
                                move |view| {
                                    view.definitions
                                        .authoring
                                        .draft
                                        .as_mut()
                                        .map(|draft| &mut draft.light.inputs[index])
                                },
                            )
                            .on_key_down(cx.listener(move |view, event, window, cx| {
                                view.light_key(index, event, window, cx)
                            })),
                    ),
            );
        }
        pane
    }

    fn light_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.definitions.writing {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.cancel_properties(window, cx),
            "enter" => self.apply_properties(cx),
            _ => {
                let Some(draft) = &mut self.definitions.authoring.draft else {
                    return;
                };
                if !draft.light.inputs[index].handle_key(&event.keystroke, cx) {
                    return;
                }
                draft.issue = None;
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}
