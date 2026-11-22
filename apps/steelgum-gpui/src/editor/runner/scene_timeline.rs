use gpui::{Context, Div, div, prelude::*};
use steelgum::telemetry::SceneEvent;

use crate::editor::ReviewWindow;
use crate::ui::tokens::{MUTED, TYPE_CAPTION};
use crate::ui::{sidebar_command, sidebar_heading, sidebar_list, text_tooltip};

pub(in crate::editor) fn event_text(event: &SceneEvent) -> (String, String) {
    let title = format!("Tick {} · {}", event.tick, event.label);
    let mut details = format!("{} · {}", event.kind, event.scene.display());
    if let Some(object) = &event.object {
        details.push_str(" · ");
        details.push_str(object);
    }
    (title, details)
}

pub(in crate::editor) fn scene_timeline(
    heading: &'static str,
    events: &[SceneEvent],
    cx: &mut Context<ReviewWindow>,
) -> Option<Div> {
    if events.is_empty() {
        return None;
    }

    Some(
        sidebar_list()
            .child(sidebar_heading(heading))
            .children(events.iter().enumerate().map(|(index, event)| {
                let event = event.clone();
                let (title, details) = event_text(&event);
                let description = format!("{title} · {details}");
                sidebar_command(
                    (heading, index),
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().truncate().child(title))
                        .child(
                            div()
                                .truncate()
                                .text_size(TYPE_CAPTION)
                                .text_color(MUTED)
                                .child(details),
                        ),
                    false,
                )
                .aria_label(description.clone())
                .tooltip(text_tooltip(description))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.inspect_scene_event(&event, cx);
                }))
            })),
    )
}
