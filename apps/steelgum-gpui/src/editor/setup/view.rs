//! The problems window and Settings → Setup. Both show a dependency the
//! same way: what is wrong, what it is for, the minimum version and the
//! install commands for this system, each with a Copy button.

use gpui::{AnyElement, Context, Div, SharedString, Stateful, div, prelude::*, px};
use steelgum::dependencies::{Entry, Requirement, Status};

use crate::editor::ReviewWindow;
use crate::editor::workspace::SettingsPage;
use crate::ui::tokens::{
    BORDER, DIFF_ADDED, ERROR, PANEL, PREVIEW_DIMMER, RADIUS_CONTROL, SHELL, SPACE_1, SPACE_2,
    SPACE_3, SPACE_4, TYPE_CONTROL, TYPE_HEADING, WEIGHT_HEADING,
};
use crate::ui::{action, note, pending_button, primary_button};
use steelgum_platform::error_chain::ErrorChain;

/// Where a dependency is shown, which decides its buttons.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// The problems window: an optional one can be dismissed.
    Window,
    /// Settings → Setup: a dismissed one can be reported again.
    Page,
}

impl ReviewWindow {
    /// The problems window, over the whole editor while it is open.
    pub(in crate::editor) fn setup_window(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.setup.check.is_open() {
            return None;
        }
        let problems = self.setup_problems();
        let title = match problems.len() {
            0 => "Everything Steelgum needs is installed".to_owned(),
            1 => "One thing to set up on this computer".to_owned(),
            count => format!("{count} things to set up on this computer"),
        };
        let panel = div()
            .id("setup-window")
            .occlude()
            .w(px(680.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(SPACE_3)
            .p(SPACE_4)
            .bg(PANEL)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .text_size(TYPE_CONTROL)
            .child(
                div()
                    .text_size(TYPE_HEADING)
                    .font_weight(WEIGHT_HEADING)
                    .child(title),
            )
            .when(!problems.is_empty(), |panel| {
                panel.child(note(
                    "Steelgum checked this computer for the programs it uses. Install what is listed, or set the path to a copy installed elsewhere, then check again.",
                ))
            })
            .children(
                problems
                    .iter()
                    .map(|entry| self.dependency_card(entry, Place::Window, cx)),
            )
            .child(self.setup_buttons(cx));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .items_center()
                .justify_center()
                .p(SPACE_4)
                .bg(PREVIEW_DIMMER)
                .child(panel)
                .into_any_element(),
        )
    }

    fn setup_buttons(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .gap(SPACE_2)
            .child(self.check_again_button(cx))
            .child(
                action("setup-open-page", "Open Settings → Setup", false).on_click(cx.listener(
                    |view, _, window, cx| {
                        view.invoke_command("setup.open", window, cx);
                    },
                )),
            )
            .child(primary_button("setup-close", "Close").on_click(cx.listener(
                |view, _, window, cx| {
                    view.invoke_command("setup.close_problems", window, cx);
                },
            )))
    }

    fn check_again_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.setup.check.is_checking() {
            return pending_button("setup-check", "Checking…");
        }
        action("setup-check", "Check again", false).on_click(cx.listener(|view, _, window, cx| {
            view.invoke_command("setup.check", window, cx);
        }))
    }

    /// Settings → Setup: every dependency's status, all the time.
    pub(in crate::editor) fn setup_page(&self, cx: &mut Context<Self>) -> Div {
        let mut page = div()
            .flex()
            .flex_col()
            .gap(SPACE_3)
            .child(note(
                "The programs and libraries Steelgum uses on this computer. Steelgum looks for each at the path set here, then on PATH, then where its installer puts it.",
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(SPACE_2)
                    .child(self.check_again_button(cx))
                    .child(
                        action("setup-show-problems", "Show problems", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.invoke_command("setup.show_problems", window, cx);
                            }),
                        ),
                    ),
            )
            .when_some(self.setup.error.as_deref(), |page, message| {
                page.child(div().text_color(ERROR).child(message.to_owned()))
            });
        match self.setup.check.report() {
            Some(report) => {
                for entry in &report.entries {
                    page = page.child(self.dependency_card(entry, Place::Page, cx));
                }
            }
            None => page = page.child(note("Checking this computer…")),
        }
        page
    }

    fn dependency_card(&self, entry: &Entry, place: Place, cx: &mut Context<Self>) -> AnyElement {
        let id = entry.id;
        let problem = !entry.status.is_ok();
        let dismissed = self.settings.setup.dismissed.contains(&id);
        let minimum = match &entry.minimum_version {
            Some(version) => format!("Minimum version {version}. {}", entry.minimum_reason),
            None => entry.minimum_reason.to_owned(),
        };
        div()
            .id(SharedString::from(format!("setup-{id}")))
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .p(SPACE_3)
            .bg(SHELL)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .child(
                div()
                    .flex()
                    .gap(SPACE_2)
                    .child(div().font_weight(WEIGHT_HEADING).child(entry.name))
                    .child(
                        div()
                            .text_color(if problem { ERROR } else { DIFF_ADDED })
                            .child(status_label(&entry.status)),
                    ),
            )
            .child(div().child(entry.status.summary()))
            .child(note(format!("{}.", entry.need())))
            .child(note(minimum))
            .when_some(entry.path_in_settings.as_ref(), |card, path| {
                card.child(note(format!("Path set in Settings: {}", path.display())))
            })
            .when(problem, |card| card.child(self.install_steps(entry, cx)))
            .child(self.card_buttons(entry, place, dismissed, cx))
            .into_any_element()
    }

    fn install_steps(&self, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let id = entry.id;
        let mut steps = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .pt(SPACE_1)
            .child(note(format!("To install it on {}:", os_label())));
        for (index, step) in entry.install.commands.iter().enumerate() {
            let copied = self.setup.copied.as_deref() == Some(step.command.as_str());
            steps = steps.child(
                div()
                    .id(("setup-command", index))
                    .flex()
                    .items_center()
                    .gap(SPACE_2)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(note(step.with))
                            .child(div().font_family("monospace").child(step.command.clone())),
                    )
                    .child(
                        action("copy", if copied { "Copied" } else { "Copy" }, copied)
                            .aria_label(format!("Copy: {}", step.command))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let result = view.copy_install_command(id, index, cx);
                                view.report_setup_failure(result, cx);
                            })),
                    ),
            );
        }
        for (index, download) in entry.install.downloads.iter().enumerate() {
            let url = download.url;
            steps = steps.child(
                div().id(("setup-download", index)).flex().child(
                    action(
                        "open-link",
                        format!("Open {}: {url}", download.label),
                        false,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.open_url(url))),
                ),
            );
        }
        steps.when_some(entry.install.note, |steps, text| steps.child(note(text)))
    }

    fn card_buttons(
        &self,
        entry: &Entry,
        place: Place,
        dismissed: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = entry.id;
        let optional = entry.requirement == Requirement::Optional;
        div()
            .flex()
            .flex_wrap()
            .gap(SPACE_2)
            .pt(SPACE_1)
            .child(
                action("set-path", "Set path…", false).on_click(
                    cx.listener(move |view, _, _, cx| view.choose_dependency_path(id, cx)),
                ),
            )
            .when(entry.path_in_settings.is_some(), |row| {
                row.child(
                    action("clear-path", "Search for it again", false).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let result = view.set_dependency_path(id, None, cx);
                            view.report_setup_failure(result, cx);
                        },
                    )),
                )
            })
            .when(place == Place::Window && optional, |row| {
                row.child(
                    action("dismiss", "Don't show again until it's needed", false).on_click(
                        cx.listener(move |view, _, _, cx| {
                            let result = view.dismiss_dependency(id, cx);
                            view.report_setup_failure(result, cx);
                        }),
                    ),
                )
            })
            .when(place == Place::Page && dismissed, |row| {
                row.child(
                    action("remind", "Show at launch again", false).on_click(cx.listener(
                        move |view, _, _, cx| {
                            let result = view.remind_dependency(id, cx);
                            view.report_setup_failure(result, cx);
                        },
                    )),
                )
            })
    }

    fn report_setup_failure(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.status = Some(ErrorChain(error.as_ref()).to_string());
            cx.notify();
        }
    }

    /// Open Settings → Setup.
    pub(in crate::editor) fn open_setup_page(&mut self, cx: &mut Context<Self>) {
        self.setup.check.close();
        self.open_app_settings(SettingsPage::Setup, cx);
    }
}

fn status_label(status: &Status) -> &'static str {
    match status {
        Status::Found { .. } => "Ready",
        Status::TooOld { .. } => "Too old",
        Status::Missing => "Missing",
        Status::Broken { .. } => "Not working",
    }
}

fn os_label() -> &'static str {
    steelgum::dependencies::Os::CURRENT.label()
}
