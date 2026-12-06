use gpui::{AnyElement, Context, SharedString, div, prelude::*};
use steelgum::gameplay_bindings::{BindingObjectError, GameplayBinding};

use super::ReviewWindow;
use crate::ui::tokens::{ERROR, SPACE_1};
use crate::ui::{note, sidebar_command};

impl ReviewWindow {
    fn gameplay_bindings(&self) -> &[GameplayBinding] {
        self.project
            .manifest
            .as_ref()
            .map_or(&[], |manifest| manifest.gameplay_bindings.as_slice())
    }

    pub(super) fn project_gameplay_bindings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let bindings = self.gameplay_bindings();
        if bindings.is_empty() {
            return None;
        }
        let active_scene = self.project.source.as_ref().map(|(_, scene)| scene);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(SPACE_1)
                .child(note("Gameplay Bindings"))
                .children(bindings.iter().map(|binding| {
                    let scene = binding.scene.clone();
                    let object = binding.object.clone();
                    let issue = (Some(&scene) == active_scene)
                        .then(|| binding.object_in(self.project.review.after()).err())
                        .flatten();
                    let row = div().flex().flex_col().gap(SPACE_1).child(note(format!(
                        "{} · {}",
                        scene.display(),
                        binding.requirement_label()
                    )));
                    let id = SharedString::from(format!(
                        "gameplay-binding-{}-{}",
                        scene.display(),
                        binding.role
                    ));
                    let label = format!("{} → {}", binding.role, object);
                    let content = if matches!(issue.as_ref(), Some(BindingObjectError::Missing)) {
                        note(label).into_any_element()
                    } else {
                        sidebar_command(id, label, false)
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.open_scene_for_object(scene.clone(), object.clone(), cx);
                            }))
                            .into_any_element()
                    };
                    row.child(content).when_some(issue, |row, issue| {
                        row.child(note(issue.to_string()).text_color(ERROR))
                    })
                }))
                .into_any_element(),
        )
    }

    pub(super) fn object_gameplay_bindings(&self, id: &str) -> Option<AnyElement> {
        let (_, path) = self.project.source.as_ref()?;
        let bindings: Vec<_> = self
            .gameplay_bindings()
            .iter()
            .filter(|binding| &binding.scene == path && binding.object == id)
            .collect();
        if bindings.is_empty() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .gap(SPACE_1)
                .child(note("Gameplay Roles"))
                .children(bindings.into_iter().map(|binding| {
                    let label = format!("{} · {}", binding.role, binding.requirement_label());
                    match binding.object_in(self.scene_revision()) {
                        Ok(_) => note(label),
                        Err(issue) => note(format!("{label} · {issue}")).text_color(ERROR),
                    }
                }))
                .into_any_element(),
        )
    }
}
