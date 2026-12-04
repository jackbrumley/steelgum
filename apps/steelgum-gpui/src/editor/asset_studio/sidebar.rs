//! The Asset Studio's tool menu section: every model with its thumbnail,
//! filtered by kind and by the menu's search, then what the chosen base
//! wears and carries and the clips it can play. Every row runs a command.

use std::path::Path;

use gpui::{AnyElement, Context, ObjectFit, Pixels, SharedString, div, img, prelude::*, px};
use serde_json::{Value, json};

use super::model_names::distinguishing_names;
use super::thumbnails::Thumbnail;
use super::view::run;
use super::{Listing, ModelFilter};
use crate::editor::ReviewWindow;
use crate::editor::workspace::Tool;
use crate::ui::tokens::{
    BORDER, ERROR, MUTED, RADIUS_SMALL, SHELL, SPACE_1, SPACE_2, TYPE_CAPTION,
};
use crate::ui::{
    action, sidebar_heading, sidebar_item, sidebar_list, sidebar_note, sidebar_scroll_list,
    text_tooltip,
};

const THUMBNAIL: f32 = 36.;

impl ReviewWindow {
    pub(in crate::editor) fn asset_studio_navigation(
        &self,
        max_height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let studio = &self.studio;
        let filters =
            div()
                .flex()
                .flex_wrap()
                .gap(SPACE_1)
                .py(SPACE_1)
                .children(ModelFilter::ALL.map(|filter| {
                    let id = match filter {
                        ModelFilter::All => "studio-filter-all",
                        ModelFilter::Skinned => "studio-filter-skinned",
                        ModelFilter::Rigid => "studio-filter-rigid",
                    };
                    action(id, title(filter.name()), studio.filter == filter).on_click(cx.listener(
                        move |view, _, window, cx| {
                            run(
                                view,
                                "studio.filter",
                                json!({"kind": filter.name()}),
                                window,
                                cx,
                            );
                        },
                    ))
                }));
        let list = sidebar_scroll_list("asset-studio-items", max_height);
        let list = match &studio.listing {
            Listing::NotListed | Listing::Scanning { .. } => {
                list.child(sidebar_note("Listing models and clips…"))
            }
            Listing::Listed(Err(error)) => {
                list.child(sidebar_note(error.clone()).text_color(ERROR))
            }
            Listing::Listed(Ok(catalog)) => {
                let query = self.child_query(Tool::AssetStudio);
                let mut list = list.child(sidebar_heading("Models"));
                let names =
                    distinguishing_names(catalog.models.iter().map(|model| model.path.as_path()));
                let mut shown = 0;
                for model in catalog.browse(studio.filter, &query) {
                    shown += 1;
                    let selected = studio
                        .look
                        .as_ref()
                        .is_some_and(|look| look.base == model.path);
                    let detail = match (&model.error, model.skinned) {
                        (Some(_), _) => "unreadable",
                        (None, true) => "skinned",
                        (None, false) => "rigid",
                    };
                    // The names cover every catalogue model, so each listed one has one.
                    let caption = format!("{} · {detail}", names[&model.path]);
                    list = list.child(self.studio_model_row(&model.path, caption, selected, cx));
                }
                if shown == 0 {
                    list = list.child(sidebar_note(
                        "No models match. Change the filter or the search.",
                    ));
                }
                list.child(self.studio_dress_rows(cx))
            }
        };
        sidebar_list().child(filters).child(list).into_any_element()
    }

    fn studio_model_row(
        &self,
        path: &Path,
        caption: String,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let thumbnail = match self.studio.thumbnails.get(path) {
            Some(Thumbnail::Ready(image)) => img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Some(Thumbnail::Failed(error)) => div()
                .id(SharedString::from(format!(
                    "studio-thumbnail-error-{}",
                    path.display()
                )))
                .size_full()
                .tooltip(text_tooltip(error.clone()))
                .into_any_element(),
            Some(Thumbnail::Waiting) | None => div().size_full().into_any_element(),
        };
        let label = file_name(path);
        let value = json!({"asset": path});
        sidebar_item(
            SharedString::from(format!("studio-model-{}", path.display())),
            div()
                .flex()
                .items_center()
                .gap(SPACE_2)
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .size(px(THUMBNAIL))
                        .rounded(RADIUS_SMALL)
                        .border_1()
                        .border_color(BORDER)
                        .bg(SHELL)
                        .overflow_hidden()
                        .child(thumbnail),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(div().truncate().child(label))
                        // Many models share a prefix such as base-male, so
                        // the caption leads with the part that differs. A
                        // plain caption: a sidebar note's inset would wrap
                        // it in this narrow column.
                        .child(
                            div()
                                .truncate()
                                .text_size(TYPE_CAPTION)
                                .text_color(MUTED)
                                .child(caption),
                        ),
                ),
            selected,
        )
        .tooltip(text_tooltip(path.display().to_string()))
        .tab_stop(self.menu_open)
        .on_click(cx.listener(move |view, _, window, cx| {
            run(view, "studio.select_asset", value.clone(), window, cx);
        }))
        .into_any_element()
    }

    /// The layers the base can wear, its attachments and its clips.
    fn studio_dress_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let studio = &self.studio;
        let (Some(look), Some(catalog)) = (&studio.look, studio.catalog()) else {
            return div().into_any_element();
        };
        let mut rows = sidebar_list();
        if let Some(base) = catalog.model(&look.base).filter(|entry| entry.skinned) {
            rows = rows.child(sidebar_heading("Wear on this skeleton"));
            let mut wearables = catalog.wearables_for(base).peekable();
            if wearables.peek().is_none() {
                rows = rows.child(sidebar_note(
                    "No other skinned model uses only this skeleton's joints.",
                ));
            }
            for entry in wearables {
                let worn = look.layers.iter().any(|layer| layer.path == entry.path);
                rows = rows.child(self.studio_command_row(
                    format!("studio-layer-{}", entry.path.display()),
                    file_name(&entry.path),
                    worn,
                    "studio.toggle_layer",
                    json!({"asset": entry.path}),
                    cx,
                ));
            }
            rows = rows.child(sidebar_heading("Attachments on joints"));
            if look.attachments.is_empty() {
                rows = rows.child(sidebar_note(
                    "None. Attach a model with studio.attach, for example to a hand joint.",
                ));
            }
            for attachment in &look.attachments {
                rows = rows.child(self.studio_command_row(
                    format!("studio-attachment-{}", attachment.id),
                    format!("{} on {} · remove", attachment.id, attachment.joint),
                    false,
                    "studio.detach",
                    json!({"id": attachment.id}),
                    cx,
                ));
            }
            rows = rows.child(sidebar_heading("Clips"));
            let clips = catalog.clips_for(&look.base);
            let animated = catalog
                .model(&look.base)
                .is_some_and(|model| !model.animations.is_empty());
            if !animated {
                rows = rows.child(sidebar_note(
                    "This asset has no animations; choose a .clip.json or another GLB's animation.",
                ));
            }
            if clips.is_empty() {
                rows = rows.child(sidebar_note(
                    "No clip in the project shares this skeleton. Add a .clip.json or a GLB with animations on the same joints.",
                ));
            }
            rows = rows.child(self.studio_command_row(
                "studio-clip-none".to_owned(),
                "Rest pose".to_owned(),
                studio.clip.is_none(),
                "studio.clear_clip",
                json!({}),
                cx,
            ));
            for clip in clips {
                let label = clip.label();
                rows = rows.child(self.studio_command_row(
                    format!("studio-clip-{label}"),
                    short_clip(&label),
                    studio.clip.as_ref() == Some(&clip),
                    "studio.select_clip",
                    json!({"clip": label}),
                    cx,
                ));
            }
        }
        rows.into_any_element()
    }

    fn studio_command_row(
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
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .child(label.clone()),
            selected,
        )
        .tooltip(text_tooltip(label))
        .tab_stop(self.menu_open)
        .on_click(cx.listener(move |view, _, window, cx| {
            run(view, command, value.clone(), window, cx);
        }))
        .into_any_element()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// `NAME · FILE` for an animation in a model, or the clip file's name.
fn short_clip(label: &str) -> String {
    match label.rsplit_once('#') {
        Some((asset, name)) => format!("{name} · {}", file_name(Path::new(asset))),
        None => file_name(Path::new(label)),
    }
}

pub(super) fn title(name: &str) -> String {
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
        assert_eq!(file_name(Path::new("assets/people/hero.glb")), "hero.glb");
        assert_eq!(short_clip("assets/hero.glb#Walk"), "Walk · hero.glb");
        assert_eq!(short_clip("clips/walk.clip.json"), "walk.clip.json");
        assert_eq!(title("treadmill"), "Treadmill");
    }
}
