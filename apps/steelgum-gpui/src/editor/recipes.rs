//! Recipes in the Assets panel: the project's `steelgum.recipe` documents,
//! each run in headless Blender through the `recipe.run` command, which
//! calls the same operation as `steelgum_run_recipe` and `--run-recipe`.

use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use gpui::{AnyElement, Context, SharedString, prelude::*};
use serde_json::{Map, Value, json};
use steelgum::job::JobControl;
use steelgum_platform::error_chain::ErrorChain;

use super::ReviewWindow;
use crate::recipes::{RecipeArgs, execute};
use crate::ui::{sidebar_command, sidebar_item, sidebar_list, sidebar_note};

/// Where the panel's one recipe run is. Only one runs at a time.
#[derive(Default)]
pub(super) enum RecipeRun {
    #[default]
    Idle,
    Running {
        recipe: PathBuf,
        control: JobControl,
    },
    Finished {
        recipe: PathBuf,
        outcome: Result<String, String>,
    },
}

/// The listed recipes and the current run.
#[derive(Default)]
pub(super) struct RecipePanel {
    /// The project's recipes, read when the Assets panel refreshes.
    listing: Option<Result<Vec<PathBuf>, String>>,
    run: RecipeRun,
}

impl RecipePanel {
    pub(super) fn running(&self) -> bool {
        matches!(self.run, RecipeRun::Running { .. })
    }

    /// Whether the open project lists a recipe, so the setup check names
    /// Blender when it is missing.
    pub(super) fn has_recipes(&self) -> bool {
        matches!(&self.listing, Some(Ok(recipes)) if !recipes.is_empty())
    }
}

/// One line for the panel from a run's report or plan.
fn outcome_line(report: &Value) -> String {
    if let Some(written) = report["written"].as_array() {
        return format!("Wrote {} files", written.len());
    }
    let outputs = report["plan"]["outputs"].as_array().map_or(0, Vec::len);
    match report["blender"]["problem"].as_str() {
        Some(problem) => format!("Valid: {outputs} outputs planned. {problem}"),
        None => format!("Valid: {outputs} outputs planned. Blender found"),
    }
}

impl ReviewWindow {
    /// Read the project's recipe list again.
    pub(super) fn refresh_recipes(&mut self) {
        self.recipes.listing = self
            .project
            .source
            .as_ref()
            .map(|(root, _)| steelgum::recipe::list(root));
    }

    /// Start a recipe run in the background, or plan it with `dry_run`.
    pub(super) fn run_recipe(&mut self, args: RecipeArgs, cx: &mut Context<Self>) -> Result<()> {
        if self.recipes.running() {
            bail!("A recipe is already running; stop it with recipe.cancel first.");
        }
        let root = self
            .project
            .source
            .as_ref()
            .map(|(root, _)| root.clone())
            .context("Open a project to run its recipes.")?;
        let state = crate::user_dirs::state().context("No Steelgum state folder is available")?;
        let control = JobControl::default();
        self.recipes.run = RecipeRun::Running {
            recipe: args.recipe.clone(),
            control: control.clone(),
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let recipe = args.recipe.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    execute(&root, &state, &args, &control)
                        .map(|report| outcome_line(&report))
                        .map_err(|error| ErrorChain(error.as_ref()).to_string())
                })
                .await;
            let updated = this.update(cx, |view, cx| {
                view.recipes.run = RecipeRun::Finished { recipe, outcome };
                view.refresh_assets(cx);
            });
            if updated.is_err() {
                steelgum_platform::log::info(format_args!(
                    "A recipe run finished after its window closed"
                ));
            }
        })
        .detach();
        Ok(())
    }

    pub(super) fn cancel_recipe(&mut self) -> Result<()> {
        match &self.recipes.run {
            RecipeRun::Running { control, .. } => {
                control.cancel();
                Ok(())
            }
            _ => bail!("No recipe is running."),
        }
    }

    /// The Recipes section under the asset list.
    pub(super) fn recipe_rows(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut section = sidebar_list().child(sidebar_note("Recipes"));
        section = match &self.recipes.listing {
            None => section,
            Some(Err(problem)) => section.child(sidebar_note(problem.clone())),
            Some(Ok(recipes)) if recipes.is_empty() => section.child(sidebar_note(
                "No recipes. List a steelgum.recipe document in steelgum.json data_documents.",
            )),
            Some(Ok(recipes)) => section.children(recipes.iter().map(|recipe| {
                let id: SharedString = format!("recipe-{}", recipe.display()).into();
                let shown = recipe.display().to_string();
                let arguments: Map<String, Value> =
                    [("recipe".to_owned(), json!(shown))].into_iter().collect();
                sidebar_item(id, shown.clone(), false)
                    .tooltip(crate::ui::text_tooltip(format!("Run {shown} in Blender")))
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Err(error) =
                            view.run_command("recipe.run", &arguments, Some(window), cx)
                        {
                            view.status = Some(ErrorChain(error.as_ref()).to_string());
                        }
                        cx.notify();
                    }))
            })),
        };
        section = match &self.recipes.run {
            RecipeRun::Idle => section,
            RecipeRun::Running { recipe, control } => {
                let progress = control
                    .progress()
                    .1
                    .unwrap_or_else(|| "Starting Blender".into());
                section
                    .child(sidebar_note(format!(
                        "Running {}: {progress}",
                        recipe.display()
                    )))
                    .child(
                        sidebar_command("cancel-recipe", "Stop Recipe", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                if let Err(error) =
                                    view.run_command("recipe.cancel", &Map::new(), Some(window), cx)
                                {
                                    view.status = Some(ErrorChain(error.as_ref()).to_string());
                                }
                                cx.notify();
                            }),
                        ),
                    )
            }
            RecipeRun::Finished { recipe, outcome } => section.child(sidebar_note(match outcome {
                Ok(line) => format!("{}: {line}", recipe.display()),
                Err(problem) => format!("{}: {problem}", recipe.display()),
            })),
        };
        section.into_any_element()
    }
}
