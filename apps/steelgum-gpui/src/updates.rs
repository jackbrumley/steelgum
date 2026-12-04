//! The editor's update prompts. `steelgum_update::prompt::UpdateFlow` decides
//! every step; this module renders its prompts with GPUI and runs its checks
//! and installs on the background executor.

use std::ffi::OsString;

use anyhow::{Context as _, Result, bail};
use gpui::{App, AsyncWindowContext, Context, Div, Global, PromptButton, Window, div, prelude::*};
use steelgum_update::prompt::{
    CheckTrigger, Choice, Prompt, PromptLevel, Step, UpdateFlow, run_check,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The app's one update flow.
struct Updates(UpdateFlow);

impl Default for Updates {
    fn default() -> Self {
        Self(UpdateFlow::new(VERSION))
    }
}

impl Global for Updates {}

pub(crate) fn settings_panel<T: 'static>(cx: &mut Context<T>) -> Div {
    use crate::ui::tokens::SPACE_2;
    use crate::ui::{action, note};

    let flow = &cx.default_global::<Updates>().0;
    let last_checked = match flow.last_checked() {
        Some(time) => format!("Last checked: {time}"),
        None => "Last checked: Never".to_owned(),
    };
    let status = flow.status();
    let busy = flow.is_busy();
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(SPACE_2)
        .child(note(format!("Current version {VERSION}")))
        .child(note(last_checked))
        .when_some(status, |panel, status| panel.child(note(status)))
        .when(!busy, |panel| {
            panel.child(
                action("check-for-updates", "Check for Updates", false)
                    .on_click(cx.listener(|_, _, window, cx| check(window, cx))),
            )
        })
}

/// `steelgum --version`.
pub(crate) fn print_version(arguments: &[OsString]) -> Result<()> {
    no_arguments(arguments)?;
    println!("steelgum {VERSION}");
    Ok(())
}

/// `steelgum --check-updates`: print the update check as JSON.
pub(crate) fn check_cli(arguments: &[OsString]) -> Result<()> {
    no_arguments(arguments)?;
    let check = steelgum_update::check_for_updates(VERSION)?;
    println!("{}", serde_json::to_string_pretty(&check)?);
    Ok(())
}

/// `steelgum --update`: install the newest stable version.
pub(crate) fn update_cli(arguments: &[OsString]) -> Result<()> {
    no_arguments(arguments)?;
    let installation =
        steelgum_update::installed_app()?.context("Use the installed Steelgum to update")?;
    let check = steelgum_update::check_for_updates(VERSION)?;
    if !check.update_available {
        bail!("No newer stable Steelgum version is available");
    }
    let latest = check.latest_version.context("The update has no version")?;
    steelgum_update::begin_install(&installation, &latest)?;
    Ok(())
}

fn no_arguments(arguments: &[OsString]) -> Result<()> {
    if let Some(extra) = arguments.first() {
        bail!("This command takes no arguments, not {}", extra.display());
    }
    Ok(())
}

pub(crate) fn startup(window: &mut Window, cx: &mut App, update_failed: bool) {
    let step = cx.default_global::<Updates>().0.start(update_failed);
    drive(window, cx, step);
}

/// Checks for updates because the person asked.
pub(crate) fn check(window: &mut Window, cx: &mut App) {
    let step = cx
        .default_global::<Updates>()
        .0
        .request_check(CheckTrigger::Manual);
    drive(window, cx, step);
}

fn drive(window: &mut Window, cx: &mut App, step: Step) {
    window.refresh();
    if matches!(step, Step::Done) {
        return;
    }
    window
        .spawn(cx, async move |cx| run(cx, step).await)
        .detach();
}

/// Runs the flow's steps until it waits for the next request.
async fn run(cx: &mut AsyncWindowContext, mut step: Step) {
    loop {
        step = match step {
            Step::Done => return,
            Step::Check(trigger) => {
                let outcome = cx
                    .background_executor()
                    .spawn(async move { run_check(trigger, VERSION) })
                    .await;
                advance(cx, |flow| flow.check_finished(outcome))
            }
            Step::Prompt(prompt) => {
                let choice = ask(cx, &prompt).await;
                advance(cx, |flow| flow.choose(choice))
            }
            Step::Install {
                installation,
                version,
            } => {
                let result = cx
                    .background_executor()
                    .spawn(async move { steelgum_update::begin_install(&installation, &version) })
                    .await;
                advance(cx, |flow| flow.install_finished(result))
            }
            Step::Quit => {
                // The window may already be closing; the app quits either way.
                let _ = cx.update(|_, cx| cx.quit());
                return;
            }
        };
    }
}

/// Passes an event to the flow and redraws the window.
fn advance(cx: &mut AsyncWindowContext, event: impl FnOnce(&mut UpdateFlow) -> Step) -> Step {
    let result = cx.update(|window, cx| {
        let step = event(&mut cx.default_global::<Updates>().0);
        window.refresh();
        step
    });
    match result {
        Ok(step) => step,
        // The window has closed, so there is nowhere to show the next step.
        Err(_) => Step::Done,
    }
}

async fn ask(cx: &mut AsyncWindowContext, prompt: &Prompt) -> Choice {
    let level = match prompt.level {
        PromptLevel::Info => gpui::PromptLevel::Info,
        PromptLevel::Warning => gpui::PromptLevel::Warning,
        PromptLevel::Critical => gpui::PromptLevel::Critical,
    };
    let buttons: Vec<PromptButton> = prompt
        .buttons
        .iter()
        .map(|button| match button.choice {
            Choice::UpdateNow => PromptButton::ok(button.label),
            Choice::Dismiss => PromptButton::cancel(button.label),
            Choice::ViewReleaseNotes | Choice::OpenDownloadPage | Choice::OpenUpdateLog => {
                PromptButton::new(button.label)
            }
        })
        .collect();
    match cx
        .prompt(level, prompt.title, Some(&prompt.description), &buttons)
        .await
    {
        Ok(index) => prompt.choice(index),
        // The prompt closed with its window.
        Err(_) => Choice::Dismiss,
    }
}
