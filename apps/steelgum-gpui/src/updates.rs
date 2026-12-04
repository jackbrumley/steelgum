use std::ffi::OsString;

use anyhow::{Context as _, Result, bail};
use gpui::{
    App, AsyncWindowContext, Context, Div, Global, PromptButton, PromptLevel, Window, div,
    prelude::*,
};
use steelgum_update::{Installation, UpdateCheck};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
struct UpdateActivity {
    busy: bool,
    last_checked: Option<String>,
}

impl Global for UpdateActivity {}

pub(crate) fn settings_panel<T: 'static>(cx: &mut Context<T>) -> Div {
    use crate::ui::tokens::SPACE_2;
    use crate::ui::{action, note};

    let activity = cx.default_global::<UpdateActivity>();
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap(SPACE_2)
        .child(note(format!("Current version {VERSION}")))
        .child(note(format!(
            "Last checked: {}",
            activity.last_checked.as_deref().unwrap_or("Never")
        )))
        .when(activity.busy, |panel| {
            panel.child(note("Checking for updates…"))
        })
        .when(!activity.busy, |panel| {
            panel.child(
                action("check-for-updates", "Check for Updates", false)
                    .on_click(cx.listener(|_, _, window, cx| check(window, cx, true))),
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
    if update_failed {
        window
            .spawn(cx, async move |cx| warn_failed_install(cx).await)
            .detach();
    } else {
        check(window, cx, false);
    }
}

pub(crate) fn check(window: &mut Window, cx: &mut App, manual: bool) {
    let updates = cx.default_global::<UpdateActivity>();
    if updates.busy {
        return;
    }
    updates.busy = true;
    window.refresh();

    window
        .spawn(cx, async move |cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let installation = steelgum_update::installed_app()?;
                    if !manual && installation.is_none() {
                        return Ok(None);
                    }
                    let check = steelgum_update::check_for_updates(VERSION)?;
                    Ok::<_, steelgum_update::UpdateError>(Some((installation, check)))
                })
                .await;
            if !matches!(result, Ok(None)) {
                let _ = cx.update(|window, cx| {
                    cx.default_global::<UpdateActivity>().last_checked = Some(check_time());
                    window.refresh();
                });
            }
            match result {
                Ok(Some((installed, check))) if check.update_available => {
                    offer_update(cx, installed, check).await;
                }
                Ok(Some((_, check))) if manual => {
                    let description = if check.latest_version.is_some() {
                        format!("You are already on the latest version ({VERSION}).")
                    } else {
                        format!("No stable Steelgum release has been published. Current build: {VERSION}.")
                    };
                    let _ = cx
                        .prompt(
                            PromptLevel::Info,
                            "Steelgum Updates",
                            Some(&format!("{description}{}", checked_now())),
                            &[PromptButton::ok("Close")],
                        )
                        .await;
                }
                Err(error) => {
                    record_failure(&error.to_string());
                    if manual {
                        show_error(cx, &error.to_string()).await;
                    }
                }
                _ => {}
            }
            let _ = cx.update(|window, cx| {
                cx.default_global::<UpdateActivity>().busy = false;
                window.refresh();
            });
        })
        .detach();
}

async fn offer_update(
    cx: &mut AsyncWindowContext,
    installation: Option<Installation>,
    check: UpdateCheck,
) {
    let Some(latest) = check.latest_version.as_ref() else {
        return;
    };
    let description = format!(
        "Steelgum {} → {latest}{}",
        check.current_version,
        checked_now()
    );
    let notes = PromptButton::new("View Release Notes");
    let later = PromptButton::cancel("Later");
    let Some(installation) = installation else {
        if cx
            .prompt(
                PromptLevel::Info,
                "Steelgum Update Available",
                Some(&description),
                &[notes, later],
            )
            .await
            == Ok(0)
        {
            view_release_notes(cx, &check).await;
        }
        return;
    };
    let choice = cx
        .prompt(
            PromptLevel::Info,
            "Steelgum Update Available",
            Some(&description),
            &[PromptButton::ok("Update Now"), notes, later],
        )
        .await;
    match choice {
        Ok(0) => {
            let latest = latest.clone();
            let result = cx
                .background_executor()
                .spawn(async move { steelgum_update::begin_install(&installation, &latest) })
                .await;
            match result {
                Ok(()) => {
                    let _ = cx.update(|_, cx| cx.quit());
                }
                Err(error) => {
                    record_failure(&error.to_string());
                    if cx
                        .prompt(
                            PromptLevel::Critical,
                            "Steelgum could not start the updater",
                            Some(&error.to_string()),
                            &[
                                PromptButton::new("Open Download Page"),
                                PromptButton::cancel("Close"),
                            ],
                        )
                        .await
                        == Ok(0)
                    {
                        view_release_notes(cx, &check).await;
                    }
                }
            }
        }
        Ok(1) => view_release_notes(cx, &check).await,
        _ => {}
    }
}

async fn warn_failed_install(cx: &mut AsyncWindowContext) {
    let log = match steelgum_update::update_log_path() {
        Ok(path) => path,
        Err(error) => {
            show_error(cx, &error.to_string()).await;
            return;
        }
    };
    let description = format!(
        "Steelgum could not install the update, so this version is still installed.\n\nUpdate log: {}",
        log.display()
    );
    if cx
        .prompt(
            PromptLevel::Warning,
            "Steelgum Update Failed",
            Some(&description),
            &[
                PromptButton::new("Open Update Log"),
                PromptButton::cancel("Close"),
            ],
        )
        .await
        == Ok(0)
        && let Err(error) = steelgum_update::open_update_log()
    {
        show_error(cx, &error.to_string()).await;
    }
}

async fn view_release_notes(cx: &mut AsyncWindowContext, check: &UpdateCheck) {
    if let Err(error) = steelgum_update::open_release_notes(check) {
        show_error(cx, &error.to_string()).await;
    }
}

async fn show_error(cx: &mut AsyncWindowContext, description: &str) {
    let _ = cx
        .prompt(
            PromptLevel::Critical,
            "Steelgum Updates",
            Some(description),
            &[PromptButton::cancel("Close")],
        )
        .await;
}

fn checked_now() -> String {
    format!("\n\nLast checked {}", check_time())
}

fn check_time() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S %Z")
        .to_string()
}

fn record_failure(message: &str) {
    if let Err(error) = steelgum_update::log_message(message) {
        eprintln!("{message}\n{error}");
    }
}
