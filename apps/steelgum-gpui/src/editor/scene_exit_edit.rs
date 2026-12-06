use std::path::PathBuf;

use gpui::{Context, Div, SharedString, div, prelude::*, px};
use steelgum::{
    Behavior, Uuid,
    scene_links::{SceneDirectory, is_arrival, read_scene},
};

use super::{Draft, ReviewWindow, object_label};
use crate::ui::{action, note, sidebar_row, tokens::SPACE_1};
use steelgum_platform::error_chain::ErrorChain;

/// A scene exit being edited. The exit stores the destination scene's UUID
/// and the arrival object's UUID; the editor shows the path and labels.
#[derive(Default)]
pub(super) struct ExitDraft {
    scene: Option<PathBuf>,
    scene_uuid: Option<Uuid>,
    arrival: Option<Uuid>,
    arrivals: Vec<(Uuid, String)>,
    issue: Option<String>,
    choosing_scene: bool,
    reading: bool,
}

impl ExitDraft {
    /// The draft of an exit, with its destination's path from `scenes`.
    pub(super) fn from_behavior(
        behavior: Option<&Behavior>,
        scenes: Option<&SceneDirectory>,
    ) -> Option<Self> {
        let Some(Behavior::EnterScene { scene, arrival }) = behavior else {
            return None;
        };
        Some(Self {
            scene: scenes
                .and_then(|scenes| scenes.path(*scene))
                .map(Into::into),
            scene_uuid: Some(*scene),
            arrival: Some(*arrival),
            ..Default::default()
        })
    }

    pub(super) fn behavior(&self) -> Result<Behavior, &'static str> {
        Ok(Behavior::EnterScene {
            scene: self.scene_uuid.ok_or("Choose a destination scene.")?,
            arrival: self.arrival.ok_or("Choose an arrival object.")?,
        })
    }
}

impl ReviewWindow {
    pub(super) fn scene_exit_controls(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(
                action(
                    "toggle-scene-exit",
                    if draft.exit.is_some() {
                        "On player enter → Change scene"
                    } else {
                        "Add scene exit"
                    },
                    draft.exit.is_some(),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(draft) = &mut view.definitions.authoring.draft {
                        if draft.exit.take().is_none() {
                            draft.exit = Some(ExitDraft {
                                choosing_scene: true,
                                ..Default::default()
                            });
                            // The subject must be able to enter it.
                            draft.blocks = draft.blocks.without(steelgum::CollisionLayer::Movement);
                            draft.trigger = false;
                            draft.picking_target = false;
                            view.refresh_scenes(cx);
                        }
                        cx.notify();
                    }
                })),
            )
            .when_some(draft.exit.as_ref(), |panel, exit| {
                panel
                    .child(
                        action(
                            "choose-exit-scene",
                            exit.scene.as_ref().map_or_else(
                                || "Choose destination scene".to_owned(),
                                |path| path.display().to_string(),
                            ),
                            exit.choosing_scene,
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(exit) = view
                                .definitions
                                .authoring
                                .draft
                                .as_mut()
                                .and_then(|draft| draft.exit.as_mut())
                            {
                                exit.choosing_scene = !exit.choosing_scene;
                                if exit.choosing_scene {
                                    view.refresh_scenes(cx);
                                }
                                cx.notify();
                            }
                        })),
                    )
                    .when(exit.choosing_scene, |panel| {
                        panel.child(
                            div()
                                .id("exit-scenes")
                                .max_h(px(130.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .children(self.scene_paths().iter().map(|path| {
                                    let path = path.clone();
                                    sidebar_row(
                                        SharedString::from(format!(
                                            "exit-scene-{}",
                                            path.display()
                                        )),
                                        div().truncate().child(path.display().to_string()),
                                        exit.scene.as_ref() == Some(&path),
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            view.read_exit_arrivals(path.clone(), cx)
                                        },
                                    ))
                                })),
                        )
                    })
                    .when_some(exit.arrival, |panel, uuid| {
                        let label = (exit.arrivals.iter())
                            .find(|(candidate, _)| *candidate == uuid)
                            .map_or_else(|| uuid.to_string(), |(_, label)| label.clone());
                        panel.child(note(format!("Arrival · {label}")))
                    })
                    .when_some(
                        exit.scene.as_ref().filter(|_| {
                            !exit.reading && exit.arrivals.is_empty() && !exit.choosing_scene
                        }),
                        |panel, path| {
                            let path = path.clone();
                            panel.child(
                                action("choose-exit-arrival", "Find Arrival Objects", false)
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.read_exit_arrivals(path.clone(), cx)
                                    })),
                            )
                        },
                    )
                    .when(exit.reading, |panel| {
                        panel.child(note("Loading arrival objects…"))
                    })
                    .when_some(exit.issue.as_ref(), |panel, issue| {
                        panel.child(note(issue.clone()))
                    })
                    .when(!exit.arrivals.is_empty() && !exit.choosing_scene, |panel| {
                        panel.child(
                            div()
                                .id("exit-arrivals")
                                .max_h(px(130.))
                                .overflow_y_scroll()
                                .flex()
                                .flex_col()
                                .children(exit.arrivals.iter().map(|(id, label)| {
                                    let id = *id;
                                    sidebar_row(
                                        SharedString::from(format!("arrival-{id}")),
                                        div().truncate().child(label.clone()),
                                        exit.arrival == Some(id),
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            if let Some(exit) = view
                                                .definitions
                                                .authoring
                                                .draft
                                                .as_mut()
                                                .and_then(|draft| draft.exit.as_mut())
                                            {
                                                exit.arrival = Some(id);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                })),
                        )
                    })
            })
    }

    fn read_exit_arrivals(&mut self, scene: PathBuf, cx: &mut Context<Self>) {
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        let Some(draft) = &mut self.definitions.authoring.draft else {
            return;
        };
        let Some(exit) = &mut draft.exit else {
            return;
        };
        if exit.scene.as_ref() != Some(&scene) {
            exit.arrival = None;
            exit.scene_uuid = None;
        }
        exit.scene = Some(scene.clone());
        exit.choosing_scene = false;
        exit.reading = true;
        exit.issue = None;
        exit.arrivals.clear();
        let id = draft.id.clone();
        cx.notify();
        cx.spawn(async move |view, cx| {
            let path = scene.clone();
            let arrivals = cx
                .background_executor()
                .spawn(async move {
                    read_scene(&root, &path).map(|file| {
                        let arrivals = file
                            .scene
                            .objects()
                            .iter()
                            .filter(|object| is_arrival(object))
                            .map(|object| {
                                (
                                    object.uuid,
                                    format!("{} · {}", object_label(object), object.id),
                                )
                            })
                            .collect::<Vec<_>>();
                        (file.scene.uuid(), arrivals)
                    })
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(exit) = view
                    .definitions
                    .authoring
                    .draft
                    .as_mut()
                    .filter(|draft| draft.id == id)
                    .and_then(|draft| draft.exit.as_mut())
                    .filter(|exit| exit.scene.as_ref() == Some(&scene))
                else {
                    return;
                };
                exit.reading = false;
                match arrivals {
                    Ok((uuid, arrivals)) => {
                        exit.scene_uuid = Some(uuid);
                        if arrivals.is_empty() {
                            exit.issue = Some(
                                "Add a pass-through object without behavior to use as an arrival."
                                    .into(),
                            );
                        }
                        exit.arrivals = arrivals;
                    }
                    Err(error) => exit.issue = Some(ErrorChain(&error).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
