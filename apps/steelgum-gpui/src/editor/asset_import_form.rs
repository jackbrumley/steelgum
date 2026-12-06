//! The Assets panel's import form: the files a person picked and the
//! provenance they type, submitted as the `assets.import` command so a
//! person and an agent run the same operation.

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Window, div, prelude::*};
use serde_json::{Map, Value, json};
use steelgum::assets::{AssetType, TextureRole};
use steelgum_platform::error_chain::ErrorChain;

use super::ReviewWindow;
use crate::asset_import::ImportArgs;
use crate::ui::tokens::{SPACE_1, SPACE_2, TYPE_CONTROL};
use crate::ui::{LineInput, action, note, primary_button};

/// Field IDs and labels, in form order.
const FIELDS: [(&str, &str); 6] = [
    ("import-source", "Source (URL or original path)"),
    ("import-author", "Author"),
    ("import-licence", "Licence (SPDX, such as CC0-1.0)"),
    ("import-imported", "Imported (YYYY-MM-DD)"),
    ("import-purchase", "Purchase (store and order, if bought)"),
    ("import-folder", "Folder inside assets (optional)"),
];
const SOURCE: usize = 0;
const AUTHOR: usize = 1;
const LICENCE: usize = 2;
const IMPORTED: usize = 3;
const PURCHASE: usize = 4;
const FOLDER: usize = 5;

/// Picked files waiting for their provenance.
pub(super) struct ImportDraft {
    files: Vec<PathBuf>,
    inputs: [LineInput; 6],
    focus: [FocusHandle; 6],
    issue: Option<String>,
}

impl ImportDraft {
    pub(super) fn new(files: Vec<PathBuf>, cx: &mut Context<ReviewWindow>) -> Self {
        let source = match files.as_slice() {
            [file] => file.display().to_string(),
            _ => String::new(),
        };
        // The form shows today's date for the person to keep or change; an
        // unreadable clock leaves the field empty for them to type.
        let today = steelgum_platform::log::utc_date(std::time::SystemTime::now()).unwrap_or_else(
            |error| {
                steelgum_platform::log::warn(format_args!(
                    "Import form: the clock gives no date, so the import date starts empty: {}",
                    ErrorChain(&error)
                ));
                String::new()
            },
        );
        Self {
            files,
            inputs: [
                source,
                String::new(),
                "CC0-1.0".to_owned(),
                today,
                String::new(),
                String::new(),
            ]
            .map(LineInput::new),
            focus: std::array::from_fn(|_| cx.focus_handle()),
            issue: None,
        }
    }

    pub(super) fn set_issue(&mut self, issue: String) {
        self.issue = Some(issue);
    }

    /// The `assets.import` arguments the draft describes.
    pub(super) fn arguments(&self) -> Result<Map<String, Value>> {
        arguments(&self.files, self.inputs.each_ref().map(LineInput::text))
    }
}

/// The `assets.import` arguments for picked files and the typed fields, in
/// [`FIELDS`] order. Several PNG files form a texture set, each map's role
/// read from its file name.
fn arguments(files: &[PathBuf], fields: [&str; 6]) -> Result<Map<String, Value>> {
    let text = |index: usize| fields[index].trim();
    let mut arguments = Map::new();
    match files {
        [] => bail!("Choose a file to import."),
        [file] => {
            arguments.insert("file".into(), json!(file));
        }
        files => {
            let mut maps = BTreeMap::new();
            if let Some(other) = files
                .iter()
                .find(|file| AssetType::of(file) != Some(AssetType::Texture))
            {
                bail!(
                    "Several files import as a texture set of PNG maps; {} is not a PNG.",
                    other.display()
                );
            }
            for file in files {
                let role = file
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(TextureRole::suggested_by)
                    .with_context(|| {
                        format!(
                            "{} does not name its map: include color, normal or orm in the file name.",
                            file.display()
                        )
                    })?;
                if maps.insert(role, file).is_some() {
                    bail!("Two files are {role:?} maps.");
                }
            }
            arguments.insert("texture_set".into(), json!(maps));
        }
    }
    for (key, index) in [
        ("source", SOURCE),
        ("author", AUTHOR),
        ("licence", LICENCE),
        ("imported", IMPORTED),
    ] {
        arguments.insert(key.into(), json!(text(index)));
    }
    for (key, index) in [("purchase", PURCHASE), ("folder", FOLDER)] {
        if !text(index).is_empty() {
            arguments.insert(key.into(), json!(text(index)));
        }
    }
    // Check the shape here, so the form names a mistake before it runs.
    serde_json::from_value::<ImportArgs>(Value::Object(arguments.clone()))?;
    Ok(arguments)
}

impl ReviewWindow {
    /// The import form in the Properties pane.
    pub(super) fn import_form(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self.assets_draft()?;
        let mut pane = div().flex().flex_col().gap(SPACE_2).child(
            div()
                .text_size(TYPE_CONTROL)
                .child(format!("Import {} file(s)", draft.files.len())),
        );
        for file in &draft.files {
            pane = pane.child(note(file.display().to_string()));
        }
        for (index, (id, label)) in FIELDS.iter().enumerate() {
            pane = pane.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .child(note(*label))
                    .child(
                        draft.inputs[index]
                            .element(
                                (*id, *label),
                                &draft.focus[index],
                                !self.importing_asset(),
                                window,
                                cx,
                                move |view| {
                                    view.assets_draft_mut()
                                        .map(|draft| &mut draft.inputs[index])
                                },
                            )
                            .on_key_down(cx.listener(move |view, event, window, cx| {
                                view.import_form_key(index, event, window, cx)
                            })),
                    ),
            );
        }
        Some(
            pane.when_some(draft.issue.clone(), |pane, issue| pane.child(note(issue)))
                .child(
                    div()
                        .flex()
                        .gap(SPACE_1)
                        .child(primary_button("import-asset-submit", "Import").on_click(
                            cx.listener(|view, _, window, cx| view.submit_import(window, cx)),
                        ))
                        .child(action("import-asset-cancel", "Cancel", false).on_click(
                            cx.listener(|view, _, _, cx| {
                                view.clear_import_draft();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    fn import_form_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event.keystroke.key.as_str() {
            "escape" => self.clear_import_draft(),
            "enter" => self.submit_import(window, cx),
            _ => {
                let Some(draft) = self.assets_draft_mut() else {
                    return;
                };
                if !draft.inputs[index].handle_key(&event.keystroke, cx) {
                    return;
                }
                draft.issue = None;
            }
        }
        cx.notify();
        cx.stop_propagation();
    }

    /// Run the draft through the `assets.import` command, as an agent would.
    fn submit_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.assets_draft() else {
            return;
        };
        let result = draft
            .arguments()
            .and_then(|arguments| self.run_command("assets.import", &arguments, Some(window), cx));
        if let Err(error) = result
            && let Some(draft) = self.assets_draft_mut()
        {
            draft.issue = Some(ErrorChain(error.as_ref()).to_string());
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(files: &[&str]) -> Result<Map<String, Value>> {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        arguments(
            &files,
            ["https://x", "A", "CC0-1.0", "2026-12-06", "", "rock"],
        )
    }

    #[test]
    fn picked_files_become_import_arguments() {
        let one = draft(&["/in/door.wav"]).unwrap();
        assert_eq!(one["file"], "/in/door.wav");
        assert_eq!(one["folder"], "rock");
        assert_eq!(one["imported"], "2026-12-06");
        assert!(one.get("purchase").is_none());
        let set = draft(&["/in/Rock_Color.png", "/in/Rock_NormalGL.png"]).unwrap();
        assert_eq!(set["texture_set"]["normal"], "/in/Rock_NormalGL.png");
        let unclear = draft(&["/in/a.png", "/in/b.png"]).unwrap_err();
        assert!(
            unclear.to_string().contains("does not name its map"),
            "{unclear}"
        );
        let mixed = draft(&["/in/a.png", "/in/b.wav"]).unwrap_err();
        assert!(mixed.to_string().contains("not a PNG"), "{mixed}");
    }
}
