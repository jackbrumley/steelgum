//! Drawing the Animation panel: pickers in the tool menu, and the player in
//! the centre. Every control runs an editor command, the same ones agents use.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, Bounds, Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, ObjectFit,
    Pixels, SharedString, Window, div, img, prelude::*, px,
};
use serde_json::{Map, Value, json};

use super::super::ReviewWindow;
use super::super::workspace::commands::Arguments;
use super::{Display, Overlay, SPEEDS};
use crate::ui::tokens::{
    ACCENT, BORDER, ERROR, MUTED, PANEL, RADIUS_CONTROL, SHELL, SPACE_1, SPACE_2, SPACE_3, TOOLBAR,
    TYPE_CAPTION, WEIGHT_HEADING,
};
use crate::ui::{
    action, note, sidebar_heading, sidebar_item, sidebar_list, sidebar_note, sidebar_scroll_list,
};

/// Button IDs for [`SPEEDS`], in the same order.
const SPEED_IDS: [&str; 5] = [
    "animation-speed-0-1",
    "animation-speed-0-25",
    "animation-speed-0-5",
    "animation-speed-1",
    "animation-speed-2",
];

/// Where the scrub bar was laid out, so a click maps to a time.
#[derive(Clone, Default)]
pub(in crate::editor) struct ScrubBounds(Rc<Cell<Option<Bounds<Pixels>>>>);

impl ScrubBounds {
    fn fraction(&self, x: Pixels) -> Option<f32> {
        let bounds = self.0.get()?;
        let width = bounds.size.width.0;
        (width > 0.).then(|| ((x - bounds.origin.x).0 / width).clamp(0., 1.))
    }
}

fn arguments(value: Value) -> Arguments {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Run a command from a control, showing any failure in the status line.
fn run(
    view: &mut ReviewWindow,
    id: &str,
    value: Value,
    window: &mut Window,
    cx: &mut Context<ReviewWindow>,
) {
    if let Err(error) = view.run_command(id, &arguments(value), Some(window), cx) {
        view.status = Some(format!("{error:#}"));
    }
    cx.notify();
}

impl ReviewWindow {
    /// The tool menu section: assets, extra assets and clips to pick from.
    pub(in crate::editor) fn animation_navigation(
        &self,
        max_height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewer = &self.animation;
        let list = sidebar_scroll_list("animation-items", max_height);
        let list = match &viewer.catalog {
            None => list.child(sidebar_note("Listing models and clips…")),
            Some(Err(error)) => list.child(sidebar_note(error.clone())),
            Some(Ok(catalog)) => {
                let mut list = list.child(sidebar_heading("Skinned assets"));
                let skinned: Vec<_> = catalog.skinned().collect();
                if skinned.is_empty() {
                    list = list.child(sidebar_note("No skinned .glb or .gltf models found."));
                }
                for entry in &skinned {
                    let path = entry.path.clone();
                    let selected = viewer.asset.as_ref() == Some(&path);
                    list = list.child(self.animation_row(
                        format!("animation-asset-{}", path.display()),
                        path.display().to_string(),
                        selected,
                        "animation.select_asset",
                        json!({"asset": path}),
                        cx,
                    ));
                }
                if let Some(asset) = &viewer.asset {
                    let others: Vec<&PathBuf> = skinned
                        .iter()
                        .map(|entry| &entry.path)
                        .filter(|path| *path != asset)
                        .collect();
                    if !others.is_empty() {
                        list = list.child(sidebar_heading("Also wear"));
                    }
                    for path in others {
                        list = list.child(self.animation_row(
                            format!("animation-extra-{}", path.display()),
                            path.display().to_string(),
                            viewer.extras.contains(path),
                            "animation.toggle_extra_asset",
                            json!({"asset": path}),
                            cx,
                        ));
                    }
                    list = list.child(sidebar_heading("Clips"));
                    let mut clips: Vec<String> = Vec::new();
                    match catalog.model(asset) {
                        Some(entry) => clips.extend(
                            entry
                                .animations
                                .iter()
                                .map(|(name, _)| format!("{}#{name}", asset.display())),
                        ),
                        None => {
                            list = list.child(sidebar_note(format!(
                                "{} is no longer in the project. List the models again.",
                                asset.display()
                            )));
                        }
                    }
                    clips.extend(
                        catalog
                            .clips
                            .iter()
                            .map(|clip| clip.path.display().to_string()),
                    );
                    if clips.is_empty() {
                        list = list.child(sidebar_note(
                            "No clips: add a .clip.json or a GLB animation.",
                        ));
                    }
                    let current = viewer.clip.as_ref().map(super::ClipChoice::label);
                    for clip in clips {
                        let selected = current.as_ref() == Some(&clip);
                        list = list.child(self.animation_row(
                            format!("animation-clip-{clip}"),
                            clip.clone(),
                            selected,
                            "animation.select_clip",
                            json!({"clip": clip}),
                            cx,
                        ));
                    }
                }
                list
            }
        };
        sidebar_list().child(list).into_any_element()
    }

    fn animation_row(
        &self,
        id: String,
        label: String,
        selected: bool,
        command: &'static str,
        value: Value,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        sidebar_item(
            SharedString::from(id),
            div().min_w_0().truncate().child(short_label(&label)),
            selected,
        )
        .tooltip(crate::ui::text_tooltip(label))
        .tab_stop(self.menu_open)
        .on_click(cx.listener(move |view, _, window, cx| {
            run(view, command, value.clone(), window, cx);
        }))
        .into_any_element()
    }

    /// The player in the centre: display and overlay toggles, the frame,
    /// transport controls, the scrub bar and the contact measurements.
    pub(in crate::editor) fn animation_panel(&self, cx: &mut Context<Self>) -> Div {
        let viewer = &self.animation;
        let heading = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(SPACE_2)
            .px(SPACE_3)
            .py(SPACE_2)
            .bg(TOOLBAR)
            .border_b_1()
            .border_color(BORDER)
            .child(div().font_weight(WEIGHT_HEADING).child("Animation"))
            .children(Display::ALL.map(|display| {
                let id = match display {
                    Display::Turntable => "animation-turntable",
                    Display::Treadmill => "animation-treadmill",
                    Display::Free => "animation-free",
                };
                action(id, title(display.name()), viewer.display == display).on_click(cx.listener(
                    move |view, _, window, cx| {
                        run(
                            view,
                            "animation.display",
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
                    Overlay::Ground => "animation-ground",
                    Overlay::Skeleton => "animation-skeleton",
                    Overlay::Trails => "animation-trails",
                    Overlay::Contacts => "animation-contacts",
                };
                action(id, title(overlay.name()), viewer.shows(overlay)).on_click(cx.listener(
                    move |view, _, window, cx| {
                        run(
                            view,
                            "animation.toggle_overlay",
                            json!({"overlay": overlay.name()}),
                            window,
                            cx,
                        );
                    },
                ))
            }));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(PANEL)
            .child(heading)
            .child(self.animation_stage(cx))
            .child(self.animation_transport(cx))
            .child(self.animation_scrub(cx))
            .child(self.animation_measurements())
    }

    fn animation_stage(&self, cx: &mut Context<Self>) -> Div {
        let viewer = &self.animation;
        let stage = div()
            .flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .bg(SHELL)
            .p(SPACE_2);
        let message = if viewer.asset.is_none() {
            Some("Choose a skinned asset in the tool menu.".to_owned())
        } else if viewer.clip.is_none() {
            Some("Choose a clip in the tool menu.".to_owned())
        } else {
            None
        };
        let free = viewer.display == Display::Free;
        let stage = match (viewer.frame(), &viewer.rendered, message) {
            (_, _, Some(message)) => stage.child(note(message)),
            (Some(frame), Some(rendered), None) => stage.child(
                img(std::sync::Arc::clone(&rendered.images[frame]))
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
            _ => stage.child(note(if viewer.rendering {
                "Rendering frames…"
            } else {
                "No frames yet."
            })),
        };
        stage.when(free, |stage| {
            stage.child(
                div().flex().flex_col().gap(SPACE_1).children(
                    [
                        ("animation-orbit-up", "Up", 0., 15.),
                        ("animation-orbit-left", "Left", -30., 0.),
                        ("animation-orbit-right", "Right", 30., 0.),
                        ("animation-orbit-down", "Down", 0., -15.),
                    ]
                    .map(|(id, label, yaw, pitch)| {
                        action(id, label, false)
                            .on_click(cx.listener(move |view, _, window, cx| {
                            let orbit = json!({
                                "yaw_degrees": view.animation.yaw + yaw,
                                "pitch_degrees": (view.animation.pitch + pitch).clamp(-89., 89.),
                            });
                            run(view, "animation.orbit", orbit, window, cx);
                        }))
                    }),
                ),
            )
        })
    }

    fn animation_transport(&self, cx: &mut Context<Self>) -> Div {
        let viewer = &self.animation;
        let status = match (&viewer.error, viewer.rendering) {
            (Some(error), _) => error.lines().next().unwrap_or(error).to_owned(),
            (None, true) => "Rendering frames…".to_owned(),
            (None, false) => match (viewer.frame(), &viewer.rendered) {
                (Some(frame), Some(rendered)) => format!(
                    "{:.2} s / {:.2} s · frame {} of {}",
                    viewer.time,
                    viewer.duration(),
                    frame + 1,
                    rendered.times.len()
                ),
                _ => String::new(),
            },
        };
        let button =
            |id: &'static str, label: &'static str, selected: bool, command: &'static str| {
                action(id, label, selected).on_click(cx.listener(move |view, _, window, cx| {
                    run(view, command, json!({}), window, cx);
                }))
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
                "animation-step-back",
                "◀ Frame",
                false,
                "animation.step_back",
            ))
            .child(button(
                "animation-play",
                if viewer.playing { "Pause" } else { "Play" },
                viewer.playing,
                "animation.toggle_play",
            ))
            .child(button(
                "animation-step-forward",
                "Frame ▶",
                false,
                "animation.step_forward",
            ))
            .child(button(
                "animation-loop",
                "Loop",
                viewer.looping,
                "animation.toggle_loop",
            ))
            .child(div().w(px(1.)).h(px(18.)).bg(BORDER))
            .children(SPEEDS.into_iter().zip(SPEED_IDS).map(|(speed, id)| {
                action(id, format!("{speed}×"), (viewer.speed - speed).abs() < 1e-4).on_click(
                    cx.listener(move |view, _, window, cx| {
                        run(
                            view,
                            "animation.set_speed",
                            json!({"speed": speed}),
                            window,
                            cx,
                        );
                    }),
                )
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(TYPE_CAPTION)
                    .text_color(if viewer.error.is_some() { ERROR } else { MUTED })
                    .child(status),
            )
    }

    fn animation_scrub(&self, cx: &mut Context<Self>) -> Div {
        let viewer = &self.animation;
        let duration = viewer.duration();
        let progress = if duration > 0. {
            (viewer.time / duration).clamp(0., 1.)
        } else {
            0.
        };
        let store = ScrubBounds(Rc::clone(&viewer.scrub.0));
        let seek = |view: &mut ReviewWindow,
                    x: Pixels,
                    window: &mut Window,
                    cx: &mut Context<ReviewWindow>| {
            if let Some(fraction) = view.animation.scrub.fraction(x) {
                let time = fraction * view.animation.duration();
                run(view, "animation.seek", json!({"time": time}), window, cx);
            }
        };
        div()
            .px(SPACE_3)
            .pb(SPACE_2)
            .on_children_prepainted(move |children, _, _| store.0.set(children.first().copied()))
            .child(
                div()
                    .id("animation-scrub")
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

    fn animation_measurements(&self) -> Div {
        let viewer = &self.animation;
        let lines: Vec<String> = viewer
            .rendered
            .as_ref()
            .into_iter()
            .flat_map(|rendered| &rendered.contacts)
            .map(|contact| {
                format!(
                    "{}: slides {:.3} m in contact over {} interval(s), {:.2} s on the ground (threshold {:.3} m)",
                    contact.joint,
                    contact.slide,
                    contact.intervals.len(),
                    contact.contact_seconds,
                    contact.threshold,
                )
            })
            .collect();
        let joints = if viewer.contact_joints.is_empty() {
            "Contact joints: none found near the ground".to_owned()
        } else {
            format!(
                "Contact and trail joints: {}",
                viewer.contact_joints.join(", ")
            )
        };
        div()
            .px(SPACE_3)
            .pb(SPACE_2)
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(note(joints))
            .children(lines.into_iter().map(note))
    }
}

/// A file name, or `NAME · FILE` for an animation in a model, so rows stay
/// readable in a narrow menu. The tooltip shows the whole path.
fn short_label(label: &str) -> String {
    let file = |path: &str| {
        std::path::Path::new(path).file_name().map_or_else(
            || path.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    };
    match label.rsplit_once('#') {
        Some((asset, name)) => format!("{name} · {}", file(asset)),
        None => file(label),
    }
}

fn title(name: &str) -> String {
    let mut characters = name.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_show_short_names() {
        assert_eq!(short_label("assets/people/hero.glb"), "hero.glb");
        assert_eq!(short_label("assets/hero.glb#Walk"), "Walk · hero.glb");
        assert_eq!(short_label("clips/walk.clip.json"), "walk.clip.json");
        assert_eq!(title("treadmill"), "Treadmill");
    }
}
