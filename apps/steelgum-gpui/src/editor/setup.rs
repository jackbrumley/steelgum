//! The setup check in the editor: the background check at launch, the
//! problems window, Settings → Setup, and the `setup.*` commands.
//! `steelgum::dependencies` decides what to check and `LaunchCheck` decides
//! when the window shows; this module runs the check and keeps the
//! person's choices in Settings → Setup.

use std::path::PathBuf;

use anyhow::{Context as _, Result, ensure};
use gpui::{ClipboardItem, Context, PathPromptOptions};
use serde_json::{Value, json};
use steelgum::dependencies::launch::{Attention, LaunchCheck, Step};
use steelgum::dependencies::{DependencyId, Entry, Feature, Requirement};
use steelgum_platform::error_chain::ErrorChain;

use super::ReviewWindow;
use crate::settings::{Settings, SetupSettings};

mod view;

pub(super) struct SetupState {
    pub(super) check: LaunchCheck,
    /// Why the last check could not run, shown on the Setup page.
    error: Option<String>,
    /// The command last copied, so its button can say so.
    copied: Option<String>,
    /// This editor runs from a source build, so the dependencies that
    /// speed up compiling Steelgum are worth reporting.
    source_build: bool,
}

impl SetupState {
    pub(super) fn new() -> Self {
        let source_build = match steelgum_update::installed_app() {
            Ok(installation) => installation.is_none(),
            Err(error) => {
                // The launch check then treats this editor as installed,
                // which only leaves out the source-build speed-ups.
                steelgum_platform::log::warn(format_args!(
                    "Could not tell whether this editor is installed: {}",
                    ErrorChain(&error)
                ));
                false
            }
        };
        Self {
            check: LaunchCheck::default(),
            error: None,
            copied: None,
            source_build,
        }
    }
}

impl ReviewWindow {
    /// Start the launch check in the background. The window opens at once
    /// and the problems window appears only if something needs attention.
    pub(crate) fn start_setup_check(&mut self, cx: &mut Context<Self>) {
        let step = self.setup.check.start();
        self.drive_setup(step, cx);
    }

    /// "Check again".
    pub(super) fn check_setup_again(&mut self, cx: &mut Context<Self>) {
        let step = self.setup.check.check_again();
        self.drive_setup(step, cx);
    }

    pub(super) fn show_setup_problems(&mut self, cx: &mut Context<Self>) {
        let step = self.setup.check.open();
        self.drive_setup(step, cx);
    }

    pub(super) fn close_setup_problems(&mut self, cx: &mut Context<Self>) {
        self.setup.check.close();
        cx.notify();
    }

    fn drive_setup(&mut self, step: Step, cx: &mut Context<Self>) {
        cx.notify();
        if step == Step::Wait {
            return;
        }
        let overrides = self.settings.setup.paths.clone();
        let folder = self.project.source.as_ref().map(|(root, _)| root.clone());
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::setup::check(&overrides, folder.as_deref()) })
                .await;
            // The window may have closed while the check ran.
            if let Err(error) = view.update(cx, |view, cx| view.setup_finished(result, cx)) {
                steelgum_platform::log::warn(format_args!(
                    "The setup check finished after its window closed: {}",
                    ErrorChain(error.as_ref())
                ));
            }
        })
        .detach();
    }

    fn setup_finished(
        &mut self,
        result: Result<steelgum::dependencies::Report>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(report) => {
                self.setup.error = None;
                let features = self.setup_features();
                let attention = Attention {
                    features: &features,
                    dismissed: &self.settings.setup.dismissed,
                };
                self.setup.check.finished(report, attention);
            }
            Err(error) => {
                let message = format!(
                    "Steelgum could not check its dependencies: {}",
                    ErrorChain(error.as_ref())
                );
                steelgum_platform::log::error(&message);
                self.setup.check.failed();
                self.status = Some(message.clone());
                self.setup.error = Some(message);
            }
        }
        cx.notify();
    }

    /// The features the open project uses, which decide the optional
    /// dependencies the problems window lists.
    pub(super) fn setup_features(&self) -> Vec<Feature> {
        let mut features = vec![Feature::OpenProjects, Feature::Rendering];
        if !self.projects.closed && self.project.can_build() {
            features.extend([Feature::BuildAndPlay, Feature::GameAudio]);
        }
        if self.setup.source_build {
            features.push(Feature::SourceBuilds);
        }
        if self.recipes.has_recipes() {
            features.push(Feature::Recipes);
        }
        // A game repository's ledger needs Python to upgrade with the project.
        if let Some((root, _)) = &self.project.source
            && root.join(steelgum::kinds::LEDGER_FILE).is_file()
        {
            features.push(Feature::GameLedger);
        }
        features
    }

    /// The problems the window lists now.
    pub(super) fn setup_problems(&self) -> Vec<&Entry> {
        let features = self.setup_features();
        self.setup.check.problems(Attention {
            features: &features,
            dismissed: &self.settings.setup.dismissed,
        })
    }

    /// "Don't show again until it's needed", for an optional dependency.
    pub(super) fn dismiss_dependency(
        &mut self,
        id: DependencyId,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            id.dependency().requirement == Requirement::Optional,
            "{} is required, so the setup check always reports it.",
            id.dependency().name
        );
        let mut next = self.settings.setup.clone();
        next.dismissed.insert(id);
        self.save_setup_settings(next)?;
        let features = self.setup_features();
        self.setup.check.dismissed(Attention {
            features: &features,
            dismissed: &self.settings.setup.dismissed,
        });
        cx.notify();
        Ok(())
    }

    /// Report a dismissed dependency at launch again.
    pub(super) fn remind_dependency(
        &mut self,
        id: DependencyId,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut next = self.settings.setup.clone();
        next.dismissed.remove(&id);
        self.save_setup_settings(next)?;
        cx.notify();
        Ok(())
    }

    /// Use the copy at `path`, or the usual search when `None`, and check again.
    pub(super) fn set_dependency_path(
        &mut self,
        id: DependencyId,
        path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let mut next = self.settings.setup.clone();
        match path {
            Some(path) => {
                ensure!(
                    path.is_absolute(),
                    "{} is not an absolute path.",
                    path.display()
                );
                next.paths.insert(id, path)
            }
            None => next.paths.remove(&id),
        };
        self.save_setup_settings(next)?;
        self.check_setup_again(cx);
        Ok(())
    }

    /// "Set path…": pick the dependency's file with the system's file
    /// chooser, then check again.
    pub(super) fn choose_dependency_path(&mut self, id: DependencyId, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(format!("Choose {}", id.dependency().name).into()),
        });
        cx.spawn(async move |view, cx| {
            let chosen = match picker.await {
                Ok(Ok(Some(mut paths))) => Ok(paths.pop()),
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.context("The file chooser failed")),
                // The chooser closed with its window.
                Err(_) => Ok(None),
            };
            if let Err(error) = view.update(cx, |view, cx| {
                let result = match chosen {
                    Ok(Some(path)) => view.set_dependency_path(id, Some(path), cx),
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                };
                if let Err(error) = result {
                    view.status = Some(ErrorChain(error.as_ref()).to_string());
                    cx.notify();
                }
            }) {
                steelgum_platform::log::warn(format_args!(
                    "The chosen path arrived after its window closed: {}",
                    ErrorChain(error.as_ref())
                ));
            }
        })
        .detach();
    }

    /// Copy install command `index` of a dependency to the clipboard.
    pub(super) fn copy_install_command(
        &mut self,
        id: DependencyId,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let entry = self
            .setup
            .check
            .report()
            .and_then(|report| report.entry(id))
            .with_context(|| format!("No setup report lists {}. Run setup.check first.", id))?;
        let step = entry.install.commands.get(index).with_context(|| {
            format!(
                "{} has {} install commands; {index} is not one of them.",
                entry.name,
                entry.install.commands.len()
            )
        })?;
        cx.write_to_clipboard(ClipboardItem::new_string(step.command.clone()));
        self.setup.copied = Some(step.command.clone());
        cx.notify();
        Ok(())
    }

    fn save_setup_settings(&mut self, setup: SetupSettings) -> Result<()> {
        let next = Settings {
            setup,
            ..self.settings.clone()
        };
        next.save(&Settings::path()?)?;
        self.settings = next;
        Ok(())
    }

    /// The `setup` block of `steelgum_status`.
    pub(super) fn agent_setup(&self) -> Value {
        json!({
            "state": self.setup.check.label(),
            "problems_window_open": self.setup.check.is_open(),
            "problems": self.setup_problems().iter().map(|entry| entry.id).collect::<Vec<_>>(),
            "dismissed": self.settings.setup.dismissed,
            "error": self.setup.error,
            "report": self.setup.check.report(),
        })
    }
}
