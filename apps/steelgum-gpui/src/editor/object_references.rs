//! **Find References** on the selected object or group: every place the
//! project names it, from `steelgum::references`, the same search as the
//! `steelgum_find_references` MCP tool and `steelgum --find-references`.
//! A reference inside a scene opens that scene on the object or group that
//! holds it.

use std::path::PathBuf;

use gpui::{AnyElement, Context, div, prelude::*};
use steelgum::references::{IdKind, Query, Reference, ReferenceReport, find_references};

use super::ReviewWindow;
use crate::ui::tokens::{SPACE_1, SPACE_2};
use crate::ui::{action, note, sidebar_action};
use steelgum_platform::error_chain::ErrorChain;

/// The references shown for one object, while they load and once they have.
pub(super) enum ObjectReferences {
    Loading {
        id: String,
    },
    Found {
        id: String,
        report: Box<ReferenceReport>,
    },
    Failed {
        id: String,
        message: String,
    },
}

impl ObjectReferences {
    fn id(&self) -> &str {
        match self {
            Self::Loading { id } | Self::Found { id, .. } | Self::Failed { id, .. } => id,
        }
    }
}

impl ReviewWindow {
    /// The Find References button for the selected object, and its results.
    pub(super) fn references_control(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        // The search reads saved files, so it describes the working revision.
        if self.before || self.project.source.is_none() {
            return None;
        }
        let shown = self.references.as_ref().filter(|shown| shown.id() == id);
        let owned = id.to_owned();
        let mut pane = div().mt(SPACE_2).flex().flex_col().gap(SPACE_1).child(
            action("find-references", "Find References", shown.is_some()).on_click(
                cx.listener(move |view, _, _, cx| view.find_object_references(owned.clone(), cx)),
            ),
        );
        pane = match shown {
            None => pane,
            Some(ObjectReferences::Loading { .. }) => pane.child(note("Searching the project…")),
            Some(ObjectReferences::Failed { message, .. }) => pane.child(note(message.clone())),
            Some(ObjectReferences::Found { report, .. }) => {
                pane.children(self.reference_rows(report, cx))
            }
        };
        Some(pane.into_any_element())
    }

    fn reference_rows(&self, report: &ReferenceReport, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let listed = report.references.iter().chain(&report.untyped);
        let count = report.references.len() + report.untyped.len();
        let mut rows = vec![
            note(match count {
                0 => "Nothing else in the project names it.".to_owned(),
                1 => "1 reference".to_owned(),
                count => format!("{count} references"),
            })
            .into_any_element(),
        ];
        for (index, reference) in listed.enumerate() {
            let text = format!(
                "{} · {} {}",
                reference.label,
                reference.file.display(),
                reference.pointer
            );
            let row = sidebar_action(("object-reference", index), text, false);
            rows.push(match destination(reference) {
                Some((scene, holder)) => row
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.open_scene_for_object(scene.clone(), holder.clone(), cx);
                    }))
                    .into_any_element(),
                None => row.into_any_element(),
            });
        }
        // Game code cannot be opened as a scene, and a rename cannot change it.
        rows.extend(report.code.iter().map(|found| {
            note(format!(
                "Game code to port: {}:{}: {}",
                found.file.display(),
                found.line,
                found.text
            ))
            .into_any_element()
        }));
        rows.extend(report.problems.iter().map(|problem| {
            note(format!(
                "Not searched: {}: {}",
                problem.file.display(),
                problem.message
            ))
            .into_any_element()
        }));
        rows
    }

    fn find_object_references(&mut self, id: String, cx: &mut Context<Self>) {
        let Some((root, scene)) = self.project.source.clone() else {
            return;
        };
        self.references = Some(ObjectReferences::Loading { id: id.clone() });
        cx.notify();
        let query = Query {
            id: id.clone(),
            kind: Some(IdKind::Object),
            scene: Some(scene),
            verbose: false,
        };
        cx.spawn(async move |entity, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { find_references(&root, &query) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                // A newer search, or another selection, replaces this one.
                if !matches!(&view.references, Some(ObjectReferences::Loading { id: shown }) if *shown == id)
                {
                    return;
                }
                view.references = Some(match found {
                    Ok(report) => ObjectReferences::Found {
                        id,
                        report: Box::new(report),
                    },
                    Err(error) => ObjectReferences::Failed {
                        id,
                        message: format!("Could not search the project: {}", ErrorChain(&error)),
                    },
                });
                cx.notify();
            });
        })
        .detach();
    }
}

/// The scene and the object or group to open for a reference inside a scene.
fn destination(reference: &Reference) -> Option<(PathBuf, String)> {
    let holder = reference.holder.clone()?;
    Some((reference.file.clone(), holder))
}
