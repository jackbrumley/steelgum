//! The Asset Studio in the centre: display and overlay toggles, the live
//! view, the transport and scrub bar, and the inspection side panel.
//! Every control runs an editor command, the same ones agents use.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    SharedString, Window, div, prelude::*, px,
};
use serde_json::{Map, Value, json};

use super::sidebar::title;
use super::{Display, Inspection, Overlay, SPEEDS, Subject};
use crate::editor::ReviewWindow;
use crate::editor::workspace::commands;
use crate::ui::tokens::{
    ACCENT, BORDER, ERROR, MUTED, PANEL, RADIUS_CONTROL, SHELL, SPACE_1, SPACE_2, SPACE_3, TOOLBAR,
    TYPE_CAPTION, WEIGHT_HEADING,
};
use crate::ui::{
    action, disabled_action, note, sidebar_heading, sidebar_item, sidebar_list, text_tooltip,
};
use steelgum_platform::error_chain::ErrorChain;

const SPEED_IDS: [&str; 5] = [
    "studio-speed-0-1",
    "studio-speed-0-25",
    "studio-speed-0-5",
    "studio-speed-1",
    "studio-speed-2",
];
const INSPECT_WIDTH: f32 = 260.;

/// Where the scrub bar was laid out, so a click maps to a time.
#[derive(Clone, Default)]
struct ScrubBounds(Rc<Cell<Option<Bounds<Pixels>>>>);

impl ScrubBounds {
    fn fraction(&self, x: Pixels) -> Option<f32> {
        let bounds = self.0.get()?;
        let width = bounds.size.width.0;
        (width > 0.).then(|| ((x - bounds.origin.x).0 / width).clamp(0., 1.))
    }
}

thread_local! {
    /// The scrub bar's bounds from the last layout. There is one Asset
    /// Studio per window and the UI runs on one thread.
    static SCRUB: ScrubBounds = ScrubBounds::default();
}

/// Run a command from a control, showing any failure in the status line.
pub(super) fn run(
    view: &mut ReviewWindow,
    id: &str,
    value: Value,
    window: &mut Window,
    cx: &mut Context<ReviewWindow>,
) {
    let arguments = match value {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    if let Err(error) = view.run_command(id, &arguments, Some(window), cx) {
        view.status = Some(ErrorChain(error.as_ref()).to_string());
    }
    cx.notify();
}

impl ReviewWindow {
    pub(in crate::editor) fn asset_studio_panel(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(PANEL)
            .child(self.studio_heading(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.studio_stage())
                    .child(self.studio_inspector(cx)),
            )
            .child(self.studio_transport(cx))
            .child(self.studio_scrub(cx))
    }

    fn studio_heading(&self, cx: &mut Context<Self>) -> Div {
        let studio = &self.studio;
        let title_text = match (&studio.look, &studio.look_file) {
            (_, Some(file)) => format!("Asset Studio · {}", file.display()),
            (Some(look), None) => format!("Asset Studio · {}", look.base.display()),
            (None, None) => "Asset Studio".to_owned(),
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(SPACE_2)
            .px(SPACE_3)
            .py(SPACE_2)
            .bg(TOOLBAR)
            .border_b_1()
            .border_color(BORDER)
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .truncate()
                    .child(title_text),
            )
            .children(Display::ALL.map(|display| {
                let id = match display {
                    Display::Turntable => "studio-turntable",
                    Display::Treadmill => "studio-treadmill",
                    Display::Free => "studio-free",
                };
                action(id, title(display.name()), studio.display == display).on_click(cx.listener(
                    move |view, _, window, cx| {
                        run(
                            view,
                            "studio.display",
                            json!({"mode": display.name()}),
                            window,
                            cx,
                        );
                    },
                ))
            }))
            .child(div().w(px(1.)).h(px(18.)).bg(BORDER))
            .children(Overlay::ALL.map(|overlay| {
                let id = match overlay {
                    Overlay::Ground => "studio-ground",
                    Overlay::Skeleton => "studio-skeleton",
                    Overlay::Trails => "studio-trails",
                    Overlay::Contacts => "studio-contacts",
                };
                action(id, title(overlay.name()), studio.shows(overlay)).on_click(cx.listener(
                    move |view, _, window, cx| {
                        run(
                            view,
                            "studio.toggle_overlay",
                            json!({"overlay": overlay.name()}),
                            window,
                            cx,
                        );
                    },
                ))
            }))
            .child(
                action("studio-clearance", "Clearance", studio.clearance.is_some())
                    .tooltip(text_tooltip(
                        "Colour layer vertices through the base red, and within 5 mm amber",
                    ))
                    .on_click(cx.listener(|view, _, window, cx| {
                        run(view, "studio.toggle_clearance", json!({}), window, cx);
                    })),
            )
            .child(
                action("studio-frame", "Frame (F)", false).on_click(cx.listener(
                    |view, _, window, cx| {
                        run(view, "studio.frame", json!({}), window, cx);
                    },
                )),
            )
    }

    fn studio_stage(&self) -> Div {
        let studio = &self.studio;
        let stage = div().relative().flex().flex_1().min_w_0().bg(SHELL);
        let message = match &studio.subject {
            Subject::Empty => Some("Choose a model in the tool menu.".to_owned()),
            Subject::Loading { .. } if studio.ready().is_none() => Some("Loading…".to_owned()),
            Subject::Failed(error) => Some(error.clone()),
            Subject::Loading { .. } | Subject::Ready(_) => None,
        };
        if let Some(message) = message {
            return stage
                .items_center()
                .justify_center()
                .p(SPACE_3)
                .child(note(message));
        }
        match studio.studio_view(self.settings.viewport.quality) {
            Some(view) => stage.child(studio.viewport.element(view)),
            None => stage.child(note("Loading…")),
        }
    }

    fn studio_transport(&self, cx: &mut Context<Self>) -> Div {
        let studio = &self.studio;
        let status = match (&studio.subject, studio.ready()) {
            (Subject::Failed(error), _) => error.lines().next().unwrap_or(error).to_owned(),
            (Subject::Loading { .. }, _) => "Loading…".to_owned(),
            (_, Some(subject)) => match &subject.clip {
                Some(clip) => format!(
                    "{} · {:.2} s / {:.2} s",
                    clip.name, studio.time, clip.duration
                ),
                None => "Rest pose".to_owned(),
            },
            (_, None) => String::new(),
        };
        // A control whose command cannot run looks disabled and says why.
        let button = |id: &'static str,
                      label: SharedString,
                      selected: bool,
                      command: &'static str,
                      value: Value| {
            match commands::find(command).map(|found| found.disabled_reason(self)) {
                Ok(Some(reason)) => disabled_action(id, label, reason),
                Ok(None) => {
                    action(id, label, selected).on_click(cx.listener(move |view, _, window, cx| {
                        run(view, command, value.clone(), window, cx);
                    }))
                }
                Err(error) => disabled_action(id, label, ErrorChain(error.as_ref()).to_string()),
            }
        };
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(SPACE_2)
            .px(SPACE_3)
            .py(SPACE_2)
            .border_t_1()
            .border_color(BORDER)
            .child(button(
                "studio-step-back",
                "◀ Frame".into(),
                false,
                "studio.step_back",
                json!({}),
            ))
            .child(button(
                "studio-play",
                if studio.playing() { "Pause" } else { "Play" }.into(),
                studio.playing(),
                "studio.toggle_play",
                json!({}),
            ))
            .child(button(
                "studio-step-forward",
                "Frame ▶".into(),
                false,
                "studio.step_forward",
                json!({}),
            ))
            .child(button(
                "studio-loop",
                "Loop".into(),
                studio.looping,
                "studio.toggle_loop",
                json!({}),
            ))
            .child(div().w(px(1.)).h(px(18.)).bg(BORDER))
            .children(SPEEDS.into_iter().zip(SPEED_IDS).map(|(speed, id)| {
                button(
                    id,
                    format!("{speed}×").into(),
                    (studio.speed - speed).abs() < 1e-4,
                    "studio.set_speed",
                    json!({"speed": speed}),
                )
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(TYPE_CAPTION)
                    .text_color(if matches!(studio.subject, Subject::Failed(_)) {
                        ERROR
                    } else {
                        MUTED
                    })
                    .child(status),
            )
    }

    fn studio_scrub(&self, cx: &mut Context<Self>) -> Div {
        let studio = &self.studio;
        let duration = studio.duration();
        let progress = if duration > 0. {
            (studio.time / duration).clamp(0., 1.)
        } else {
            0.
        };
        let seek = |view: &mut ReviewWindow,
                    x: Pixels,
                    window: &mut Window,
                    cx: &mut Context<ReviewWindow>| {
            // Without a clip there is no time to seek to.
            if view.studio.duration() <= 0. {
                return;
            }
            if let Some(fraction) = SCRUB.with(|scrub| scrub.fraction(x)) {
                let time = fraction * view.studio.duration();
                run(view, "studio.seek", json!({"time": time}), window, cx);
            }
        };
        div()
            .px(SPACE_3)
            .pb(SPACE_2)
            .on_children_prepainted(|children, _, _| {
                SCRUB.with(|scrub| scrub.0.set(children.first().copied()));
            })
            .child(
                div()
                    .id("studio-scrub")
                    .h(px(14.))
                    .w_full()
                    .rounded(RADIUS_CONTROL)
                    .bg(TOOLBAR)
                    .border_1()
                    .border_color(BORDER)
                    .cursor_pointer()
                    .aria_label("Scrub through the clip")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, event: &MouseDownEvent, window, cx| {
                            seek(view, event.position.x, window, cx);
                        }),
                    )
                    .on_mouse_move(
                        cx.listener(move |view, event: &MouseMoveEvent, window, cx| {
                            if event.pressed_button == Some(MouseButton::Left) {
                                seek(view, event.position.x, window, cx);
                            }
                        }),
                    )
                    .child(
                        div()
                            .h_full()
                            .rounded(RADIUS_CONTROL)
                            .bg(ACCENT)
                            .w(gpui::relative(progress)),
                    ),
            )
    }

    /// Joints, bounds, meshes and materials of the base, from inspection.
    fn studio_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let studio = &self.studio;
        let mut panel = sidebar_list()
            .id("studio-inspector")
            .w(px(INSPECT_WIDTH))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .p(SPACE_2)
            .gap(SPACE_1)
            .border_l_1()
            .border_color(BORDER);
        let report = match &studio.inspection {
            Inspection::None => {
                return panel
                    .child(note("Nothing to inspect yet."))
                    .into_any_element();
            }
            Inspection::Loading(_) => return panel.child(note("Inspecting…")).into_any_element(),
            Inspection::Failed(error) => {
                return panel
                    .child(note(error.clone()).text_color(ERROR))
                    .into_any_element();
            }
            Inspection::Ready(report) => Arc::clone(report),
        };
        if let Some(bounds) = report.get("bounds") {
            panel = panel.child(sidebar_heading("Bounds")).child(note(format!(
                "min {}  max {}",
                bounds["min"], bounds["max"]
            )));
        }
        if let Some(joints) = report["skeleton"]["joints"]
            .as_array()
            .filter(|joints| !joints.is_empty())
        {
            panel = panel.child(sidebar_heading(format!("Joints ({})", joints.len())));
            for joint in joints {
                let Some(name) = joint["name"].as_str() else {
                    continue;
                };
                let depth = joint["depth"].as_u64().unwrap_or(0) as f32;
                let selected = studio.joint.as_deref() == Some(name);
                let value = if selected {
                    json!({})
                } else {
                    json!({"joint": name})
                };
                panel = panel.child(
                    sidebar_item(
                        SharedString::from(format!("studio-joint-{name}")),
                        div().pl(px(depth * 8.)).truncate().child(name.to_owned()),
                        selected,
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        run(view, "studio.select_joint", value.clone(), window, cx);
                    })),
                );
            }
        }
        for (key, heading) in [("meshes", "Meshes"), ("materials", "Materials")] {
            let Some(items) = report[key].as_array() else {
                continue;
            };
            panel = panel.child(sidebar_heading(format!("{heading} ({})", items.len())));
            for item in items {
                let name = item["name"].as_str().unwrap_or("(unnamed)");
                let detail = match key {
                    "meshes" => format!(
                        "{name} · {} vertices, {} triangles",
                        item["vertices"], item["triangles"]
                    ),
                    _ => format!(
                        "{name} · roughness {}, metallic {}",
                        item["roughness"], item["metallic"]
                    ),
                };
                panel = panel.child(note(detail));
            }
        }
        if let Some(gap) = studio.clearance {
            panel = panel.child(note(format!(
                "Clearance: red passes through the base, amber is within {gap} m."
            )));
        }
        panel.into_any_element()
    }
}
