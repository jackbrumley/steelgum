use crate::ui::tokens::{
    MUTED, RADIUS_CONTROL, SHELL, SPACE_1, SPACE_2, TYPE_CAPTION, TYPE_CONTROL,
};
use crate::ui::{
    action, note, sidebar_command, sidebar_create_row, sidebar_item, sidebar_list, sidebar_note,
    sidebar_scroll_list,
};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, ensure};
use gpui::{
    AnyElement, Context, Div, Image, ImageFormat, ObjectFit, SharedString, div, img, prelude::*, px,
};
use image::{ImageReader, Limits};

use super::asset_import_form::ImportDraft;
use super::workspace::matches_entry;
use super::{Project, ReviewWindow, Tool};
use crate::asset_import::ImportArgs;
use steelgum_platform::error_chain::ErrorChain;

#[derive(Default)]
pub(super) struct AssetBrowser {
    generation: u64,
    scanning: bool,
    importing: bool,
    listing: Option<AssetListing>,
    selected: Option<PathBuf>,
    preview: Option<Result<Preview, String>>,
    error: Option<String>,
    /// Picked files waiting for their provenance in the import form.
    draft: Option<ImportDraft>,
}

struct AssetListing {
    directory: PathBuf,
    files: Vec<PathBuf>,
}

enum Preview {
    Image {
        thumbnail: Arc<Image>,
        size: (u32, u32),
    },
    File {
        bytes: u64,
    },
}

impl Project {
    fn assets_root(&self) -> Option<PathBuf> {
        let (repo, _) = self.source.as_ref()?;
        if let Some(relative) = self
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.assets.as_ref())
        {
            Some(repo.join(relative))
        } else {
            let directory = repo.join(steelgum::assets::DEFAULT_FOLDER);
            directory.is_dir().then_some(directory)
        }
    }
}

impl ReviewWindow {
    pub(super) fn refresh_assets(&mut self, cx: &mut Context<Self>) {
        let previous_selection = self
            .assets
            .selected
            .take()
            .filter(|_| self.tool == Some(Tool::Assets));
        self.assets = AssetBrowser {
            generation: self.assets.generation.wrapping_add(1),
            importing: self.assets.importing,
            draft: self.assets.draft.take(),
            ..AssetBrowser::default()
        };
        self.refresh_recipes();
        let (Some(source), Some(directory)) =
            (self.project.source.clone(), self.project.assets_root())
        else {
            cx.notify();
            return;
        };
        let generation = self.assets.generation;
        self.assets.scanning = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let repo = source.0.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    AssetListing::read(&repo, &directory)
                        .map_err(|error| ErrorChain(error.as_ref()).to_string())
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view.assets.generation != generation
                    || view.project.source.as_ref() != Some(&source)
                {
                    return;
                }
                view.assets.scanning = false;
                match result {
                    Ok(listing) => {
                        let selected =
                            previous_selection.filter(|path| listing.files.contains(path));
                        view.assets.listing = Some(listing);
                        if let Some(path) = selected {
                            view.preview_asset(path, cx);
                        } else if view.tool == Some(Tool::Assets) {
                            view.close_properties();
                        }
                    }
                    Err(error) => view.assets.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Show a listed asset in Properties, as clicking its row does.
    pub(super) fn preview_listed_asset(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let path = PathBuf::from(path);
        let Some(listing) = &self.assets.listing else {
            anyhow::bail!(if self.assets.scanning {
                "The Assets list is still loading. Try again shortly."
            } else {
                "The Assets list has not been read yet. Run panel.assets, then try again."
            });
        };
        ensure!(
            listing.files.contains(&path),
            "{} is not in the Assets list. Paths are relative to the assets folder, such as {}.",
            path.display(),
            listing.files.first().map_or_else(
                || "textures/brick.png".to_owned(),
                |first| first.display().to_string()
            )
        );
        self.show_tool(Tool::Assets);
        self.preview_asset(path, cx);
        Ok(())
    }

    pub(super) fn preview_asset(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (Some(source), Some(listing)) = (self.project.source.clone(), &self.assets.listing)
        else {
            return;
        };
        let directory = listing.directory.clone();
        self.assets.generation = self.assets.generation.wrapping_add(1);
        let generation = self.assets.generation;
        self.assets.selected = Some(path.clone());
        self.assets.preview = None;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    Preview::read(&directory, &path)
                        .map_err(|error| ErrorChain(error.as_ref()).to_string())
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view.assets.generation == generation
                    && view.project.source.as_ref() == Some(&source)
                {
                    view.assets.preview = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn asset_paths(&self) -> &[PathBuf] {
        self.assets
            .listing
            .as_ref()
            .map_or(&[], |listing| &listing.files)
    }

    pub(super) fn load_assets_for_search(&mut self, cx: &mut Context<Self>) {
        if self.assets.listing.is_none()
            && !self.assets.scanning
            && !self.assets.importing
            && self.assets.error.is_none()
            && self.project.assets_root().is_some()
        {
            self.refresh_assets(cx);
        }
    }

    pub(super) fn assets_navigation(
        &self,
        max_height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let assets = &self.assets;
        let query = self.child_query(Tool::Assets);
        sidebar_list()
            .when(self.project.source.is_some(), |pane| {
                pane.child(
                    sidebar_create_row("import-asset", "Import Asset")
                        .tab_stop(self.menu_open)
                        .on_click(cx.listener(|view, _, _, cx| view.import_asset(cx))),
                )
            })
            .when(assets.importing, |pane| {
                pane.child(sidebar_note("Importing asset…"))
            })
            .child(
                sidebar_scroll_list("asset-files", max_height)
                    .when(assets.scanning, |pane| {
                        pane.child(sidebar_note("Loading assets…"))
                    })
                    .when_some(assets.error.as_ref(), |pane, error| {
                        pane.child(sidebar_note(error.clone()))
                    })
                    .when(
                        !assets.scanning && assets.error.is_none() && assets.listing.is_none(),
                        |pane| {
                            pane.child(sidebar_note(
                                "Open a game with an assets folder to browse its files.",
                            ))
                        },
                    )
                    .when_some(assets.listing.as_ref(), |pane, listing| {
                        pane.when(listing.files.is_empty(), |pane| {
                            pane.child(sidebar_note("No asset files found."))
                        })
                        .children(
                            listing
                                .files
                                .iter()
                                .filter(|path| matches_entry(&path.to_string_lossy(), "", &query))
                                .map(|path| {
                                    let id: SharedString =
                                        format!("asset-{}", path.display()).into();
                                    let active = self.tool == Some(Tool::Assets)
                                        && assets.selected.as_ref() == Some(path);
                                    let path = path.clone();
                                    sidebar_item(id, asset_row_label(&path), active)
                                        .tooltip(crate::ui::text_tooltip(
                                            path.display().to_string(),
                                        ))
                                        .tab_stop(self.menu_open)
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.show_tool(Tool::Assets);
                                            view.preview_asset(path.clone(), cx);
                                        }))
                                }),
                        )
                    }),
            )
            .child(self.recipe_rows(cx))
            .child(
                sidebar_command("refresh-assets", "Refresh", false)
                    .tab_stop(self.menu_open)
                    .on_click(cx.listener(|view, _, _, cx| view.refresh_assets(cx))),
            )
            .into_any_element()
    }

    pub(super) fn asset_properties(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(form) = self.import_form(window, cx) {
            return form;
        }
        let Some(path) = self.assets.selected.as_deref() else {
            return div().into_any_element();
        };
        let studio_asset = self.studio_model_path(path);
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(
                div()
                    .text_size(TYPE_CONTROL)
                    .child(path.display().to_string()),
            )
            .child(self.assets.preview_panel())
            .when_some(studio_asset, |pane, asset| {
                let value = serde_json::json!({ "asset": asset });
                pane.child(
                    action("open-asset-in-studio", "Open in Asset Studio", false).on_click(
                        cx.listener(move |view, _, window, cx| {
                            let arguments = match &value {
                                serde_json::Value::Object(map) => map.clone(),
                                _ => serde_json::Map::new(),
                            };
                            if let Err(error) = view.run_command(
                                "studio.select_asset",
                                &arguments,
                                Some(window),
                                cx,
                            ) {
                                view.status = Some(ErrorChain(error.as_ref()).to_string());
                            }
                            cx.notify();
                        }),
                    ),
                )
            })
            .into_any_element()
    }

    /// A listed glTF model's path from the project root, as the Asset
    /// Studio names models, or `None` for any other file.
    fn studio_model_path(&self, listed: &Path) -> Option<PathBuf> {
        let model = listed
            .extension()
            .is_some_and(|extension| extension == "glb" || extension == "gltf");
        let (repo, _) = self.project.source.as_ref()?;
        let folder = self.project.assets_root()?;
        let folder = folder.strip_prefix(repo).ok()?;
        model.then(|| folder.join(listed))
    }

    pub(super) fn selected_asset(&self) -> Option<(&Path, &Path)> {
        Some((
            self.assets.listing.as_ref()?.directory.as_path(),
            self.assets.selected.as_deref()?,
        ))
    }

    pub(super) fn importing_asset(&self) -> bool {
        self.assets.importing
    }

    pub(super) fn assets_draft(&self) -> Option<&ImportDraft> {
        self.assets.draft.as_ref()
    }

    pub(super) fn assets_draft_mut(&mut self) -> Option<&mut ImportDraft> {
        self.assets.draft.as_mut()
    }

    pub(super) fn clear_import_draft(&mut self) {
        self.assets.draft = None;
    }

    /// Pick files to import, then ask for their provenance in the form.
    fn import_asset(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.assets.importing {
            return;
        }
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import a model, a sound, or the PNG maps of a texture set".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = match picker.await {
                Ok(Ok(paths)) => Ok(paths),
                Ok(Err(error)) => Err(ErrorChain(error.as_ref()).to_string()),
                Err(error) => Err(ErrorChain(&error).to_string()),
            };
            let _ = this.update(cx, |view, cx| {
                match picked {
                    Ok(Some(paths)) if !paths.is_empty() => {
                        view.assets.draft = Some(ImportDraft::new(paths, cx));
                        view.show_tool(Tool::Assets);
                    }
                    Ok(_) => {}
                    Err(message) => view.assets.error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Run an import in the background, as `assets.import` does, then list
    /// the assets again and preview the first imported file.
    pub(super) fn start_import(&mut self, args: ImportArgs, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            !self.assets.importing,
            "An asset import is already running."
        );
        let (root, scene) = self.project.source.clone().context("No project is open")?;
        self.assets.importing = true;
        cx.spawn(async move |this, cx| {
            let repo = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let report = crate::asset_import::run(&repo, args)?;
                    let directory = steelgum::assets::directory(&repo)?;
                    Ok::<_, anyhow::Error>((
                        report,
                        AssetListing::read(&repo, &directory)?,
                        directory,
                    ))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.project.source.as_ref() != Some(&(root.clone(), scene)) {
                    return;
                }
                view.assets.importing = false;
                match result {
                    Ok((report, listing, directory)) => {
                        view.assets.draft = None;
                        view.assets.listing = Some(listing);
                        view.status = crate::asset_import::summary(&report);
                        let first = report["files"][0]["path"]
                            .as_str()
                            .or_else(|| report["path"].as_str())
                            .map(|path| root.join(path));
                        let listed = first.and_then(|path| {
                            let directory = directory.canonicalize().ok()?;
                            Some(
                                path.canonicalize()
                                    .ok()?
                                    .strip_prefix(directory)
                                    .ok()?
                                    .to_owned(),
                            )
                        });
                        if let Some(path) = listed {
                            view.show_tool(Tool::Assets);
                            view.preview_asset(path, cx);
                        }
                    }
                    Err(error) => {
                        let message = ErrorChain(error.as_ref()).to_string();
                        match view.assets.draft.as_mut() {
                            Some(draft) => draft.set_issue(message),
                            None => view.status = Some(message),
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}

impl AssetBrowser {
    fn preview_panel(&self) -> AnyElement {
        match &self.preview {
            None => note("Loading preview…").into_any_element(),
            Some(Err(error)) => note(error.clone()).into_any_element(),
            Some(Ok(Preview::File { bytes })) => note(format!(
                "{bytes} bytes · Image previews support PNG and JPEG. Models open in the Asset Studio."
            ))
            .into_any_element(),
            Some(Ok(Preview::Image {
                thumbnail,
                size: (width, height),
            })) => div()
                .flex()
                .flex_col()
                .gap(SPACE_1)
                // The box fixes the height: an image alone grows to its
                // aspect ratio and ran under the size caption.
                .child(
                    div()
                        .w_full()
                        .h(px(132.))
                        .overflow_hidden()
                        .bg(SHELL)
                        .rounded(RADIUS_CONTROL)
                        .child(
                            img(Arc::clone(thumbnail))
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(note(format!("{width} × {height} px")))
                .into_any_element(),
        }
    }
}

impl AssetListing {
    fn read(repo: &Path, directory: &Path) -> Result<Self> {
        let repo = repo
            .canonicalize()
            .context("Could not open the project folder")?;
        let directory = directory
            .canonicalize()
            .with_context(|| format!("Could not open assets folder {}", directory.display()))?;
        ensure!(
            directory.starts_with(&repo),
            "The assets folder resolves outside the project."
        );
        let mut files = Vec::new();
        list_files(&directory, &directory, &mut files)?;
        files.sort_unstable();
        Ok(Self { directory, files })
    }
}

fn list_files(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(directory)
        .with_context(|| format!("Could not list assets in {}", directory.display()))?
    {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            list_files(root, &path, files)?;
        } else if kind.is_file() {
            files.push(path.strip_prefix(root)?.to_owned());
        }
    }
    Ok(())
}

impl Preview {
    fn read(directory: &Path, relative: &Path) -> Result<Self> {
        let path = directory
            .join(relative)
            .canonicalize()
            .with_context(|| format!("Could not open asset {}", relative.display()))?;
        ensure!(
            path.starts_with(directory),
            "The selected asset resolves outside its folder."
        );

        let format = relative
            .extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| match ext.to_ascii_lowercase().as_str() {
                "png" => Some(image::ImageFormat::Png),
                "jpg" | "jpeg" => Some(image::ImageFormat::Jpeg),
                _ => None,
            });
        let Some(format) = format else {
            return Ok(Self::File {
                bytes: path.metadata()?.len(),
            });
        };

        let mut reader = ImageReader::open(&path)?;
        reader.set_format(format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(16_384);
        limits.max_image_height = Some(16_384);
        reader.limits(limits);
        let image = reader
            .decode()
            .with_context(|| format!("Could not decode image {}", relative.display()))?;
        let size = (image.width(), image.height());
        let mut png = Cursor::new(Vec::new());
        image
            .thumbnail(512, 512)
            .write_to(&mut png, image::ImageFormat::Png)
            .context("Could not prepare the asset preview")?;
        Ok(Self::Image {
            thumbnail: Arc::new(Image::from_bytes(ImageFormat::Png, png.into_inner())),
            size,
        })
    }
}

/// An asset row: its file name, then its folder in muted text. Many assets
/// share a long folder, so the name leads and the folder truncates first.
fn asset_row_label(path: &Path) -> Div {
    let (name, folder) = asset_name_and_folder(path);
    div()
        .flex()
        .items_baseline()
        .gap(SPACE_1)
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_ellipsis_middle()
                .child(name),
        )
        .when_some(folder, |row, folder| {
            row.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(TYPE_CAPTION)
                    .text_color(MUTED)
                    .child(folder),
            )
        })
}

fn asset_name_and_folder(path: &Path) -> (String, Option<String>) {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.display().to_string());
    (name, folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_rows_lead_with_the_file_name() {
        assert_eq!(
            asset_name_and_folder(Path::new("arsenal/icons/ammo.png")),
            ("ammo.png".to_owned(), Some("arsenal/icons".to_owned()))
        );
        assert_eq!(
            asset_name_and_folder(Path::new("crate.glb")),
            ("crate.glb".to_owned(), None)
        );
    }

    #[test]
    fn lists_and_previews_nested_project_textures() -> Result<()> {
        let project = tempfile::tempdir()?;
        let directory = project.path().join("assets");
        fs::create_dir_all(directory.join("textures"))?;
        let texture = PathBuf::from("textures/beacon.png");
        image::RgbImage::from_pixel(4, 6, image::Rgb([145, 139, 228]))
            .save(directory.join(&texture))?;

        let listing = AssetListing::read(project.path(), &directory)?;
        assert_eq!(listing.files.as_slice(), std::slice::from_ref(&texture));
        let preview = Preview::read(&listing.directory, &texture)?;
        assert!(matches!(preview, Preview::Image { size: (4, 6), .. }));
        fs::write(project.path().join("notes.txt"), "private project notes")?;
        assert!(Preview::read(&listing.directory, Path::new("../notes.txt")).is_err());
        assert!(AssetListing::read(&directory.join("textures"), &directory).is_err());
        Ok(())
    }
}
