use gpui::{AnyElement, Context, Pixels, SharedString, div, prelude::*};
use steelgum::SceneObject;

use super::{ReviewWindow, Tool, matches_entry};
use crate::editor::object_rename::object_label;
use crate::ui::{sidebar_group, sidebar_item, sidebar_note, sidebar_scroll_list, text_tooltip};

const Z_FIGHTING: &str = "Possible z-fighting";

impl ReviewWindow {
    pub(super) fn matching_warnings(
        &self,
        query: String,
    ) -> impl Iterator<Item = [&SceneObject; 2]> {
        let rendering = self
            .project
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.rendering.clone());
        self.project
            .review
            .after()
            .rendered_coplanar_overlaps(move |uuid| {
                rendering
                    .as_deref()
                    .is_some_and(|rendering| rendering.editor_only(uuid))
            })
            .filter(move |objects| {
                matches_entry(Z_FIGHTING, "", &query)
                    || objects
                        .iter()
                        .any(|object| matches_entry(&object_label(object), &object.id, &query))
            })
    }

    pub(super) fn warnings_navigation(
        &self,
        max_height: Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let results: Vec<_> = self
            .matching_warnings(self.child_query(Tool::Warnings))
            .collect();
        sidebar_scroll_list("scene-warnings", max_height)
            .when(results.is_empty(), |panel| {
                panel.child(sidebar_note(
                    if self.matching_warnings(String::new()).next().is_none() {
                        "No warnings in this scene."
                    } else {
                        "No matching warnings."
                    },
                ))
            })
            .children(results.into_iter().enumerate().map(|(index, objects)| {
                sidebar_group(index > 0)
                    .child(sidebar_note(Z_FIGHTING))
                    .children(objects.map(|object| {
                        let id = object.id.clone();
                        sidebar_item(
                            SharedString::from(format!("warning-{index}-{id}")),
                            div().truncate().child(object_label(object)),
                            self.tool == Some(Tool::Objects) && self.selected.as_ref() == Some(&id),
                        )
                        .tooltip(text_tooltip(format!(
                            "Inspect {id} · Overlapping box faces"
                        )))
                        .tab_stop(self.menu_open)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.inspect_warning_object(id.clone(), cx);
                        }))
                    }))
            }))
            .into_any_element()
    }

    fn inspect_warning_object(&mut self, id: String, cx: &mut Context<Self>) {
        self.before = false;
        self.tool = Some(Tool::Objects);
        self.closing_pane = None;
        self.select_object(id, cx);
    }
}
