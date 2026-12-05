//! The update prompt flow shared by the desktop apps: when to check, what
//! each prompt says, what each button does and what goes in the update log.
//!
//! The flow is plain Rust. An app shows the prompts it describes, runs the
//! check or install it asks for off the UI thread, and feeds each result
//! back. The app keeps only its rendering and its threads.

use std::mem;

use steelgum_platform::error_chain::ErrorChain;

use crate::{
    Installation, UpdateCheck, UpdateError, VersionLabel, check_for_updates, installed_app,
    log_message, open_release_notes, open_update_log, update_log_path,
};

const UPDATES_TITLE: &str = "Steelgum Updates";
const CHECKING: &str = "Checking for updates…";
const INSTALLING: &str = "Starting update. Steelgum will restart shortly.";

/// What started an update check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckTrigger {
    /// The automatic check at startup. It runs only in an installed copy
    /// and shows nothing unless an update is available.
    Startup,
    /// The person asked. Every result is shown.
    Manual,
}

/// The result of [`run_check`], passed to [`UpdateFlow::check_finished`].
#[derive(Debug)]
pub enum CheckOutcome {
    /// A startup check in a copy that no Steelgum installer put in place.
    Skipped,
    Checked {
        installation: Option<Installation>,
        check: UpdateCheck,
    },
    Failed(UpdateError),
}

/// Finds the installation and asks the release site for the newest version.
/// It blocks on the network, so run it off the UI thread.
pub fn run_check(trigger: CheckTrigger, current_version: &str) -> CheckOutcome {
    let installation = match installed_app() {
        Ok(installation) => installation,
        Err(error) => return CheckOutcome::Failed(error),
    };
    if trigger == CheckTrigger::Startup && installation.is_none() {
        return CheckOutcome::Skipped;
    }
    match check_for_updates(current_version) {
        Ok(check) => CheckOutcome::Checked {
            installation,
            check,
        },
        Err(error) => CheckOutcome::Failed(error),
    }
}

/// What the app does next.
#[derive(Debug)]
pub enum Step {
    /// Nothing until the next request.
    Done,
    /// Run [`run_check`] off the UI thread and pass its outcome to
    /// [`UpdateFlow::check_finished`].
    Check(CheckTrigger),
    /// Show the prompt and pass the chosen button to [`UpdateFlow::choose`].
    Prompt(Prompt),
    /// Run [`crate::begin_install`] off the UI thread and pass its result
    /// to [`UpdateFlow::install_finished`].
    Install {
        installation: Installation,
        version: VersionLabel,
    },
    /// The installer has taken over. Quit so it can replace the app.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub level: PromptLevel,
    pub title: &'static str,
    pub description: String,
    /// One to three buttons. The last one is always [`Choice::Dismiss`], so
    /// Escape or closing the prompt matches it.
    pub buttons: Vec<PromptButton>,
}

impl Prompt {
    /// The choice of the button at `index`. A platform reports an index
    /// past the buttons only for a prompt closed without a button.
    pub fn choice(&self, index: usize) -> Choice {
        self.buttons
            .get(index)
            .map_or(Choice::Dismiss, |button| button.choice)
    }

    /// The choice of the button with this label, for platforms that answer
    /// with the label.
    pub fn choice_labelled(&self, label: &str) -> Choice {
        self.buttons
            .iter()
            .find(|button| button.label == label)
            .map_or(Choice::Dismiss, |button| button.choice)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptLevel {
    Info,
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PromptButton {
    pub label: &'static str,
    pub choice: Choice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    UpdateNow,
    ViewReleaseNotes,
    OpenDownloadPage,
    OpenUpdateLog,
    /// Close the prompt without acting.
    Dismiss,
}

const fn button(label: &'static str, choice: Choice) -> PromptButton {
    PromptButton { label, choice }
}

/// The update flow of one app window, as a state machine.
#[derive(Debug)]
pub struct UpdateFlow {
    version: &'static str,
    phase: Phase,
    last_checked: Option<String>,
}

#[derive(Debug)]
enum Phase {
    Idle,
    Checking(CheckTrigger),
    /// A prompt is open. Its choice decides the next step.
    Prompting(Question),
    Installing {
        check: UpdateCheck,
    },
}

/// What the open prompt asks about.
#[derive(Debug)]
enum Question {
    Offer {
        check: UpdateCheck,
        latest: VersionLabel,
        installation: Option<Installation>,
    },
    InstallFailed {
        check: UpdateCheck,
    },
    FailedInstallWarning,
    /// A message with only a close button.
    Notice,
}

impl UpdateFlow {
    /// A flow for the running app, whose version is `version`.
    pub fn new(version: &'static str) -> Self {
        Self {
            version,
            phase: Phase::Idle,
            last_checked: None,
        }
    }

    /// When the last check finished, as local time, if one has.
    pub fn last_checked(&self) -> Option<&str> {
        self.last_checked.as_deref()
    }

    /// Whether a check, prompt or install is under way. A new check waits.
    pub fn is_busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// A line for the app to show while work runs without a prompt.
    pub fn status(&self) -> Option<&'static str> {
        match self.phase {
            Phase::Checking(_) => Some(CHECKING),
            Phase::Installing { .. } => Some(INSTALLING),
            Phase::Idle | Phase::Prompting(_) => None,
        }
    }

    /// The first step at app startup. After a failed install the app warns
    /// instead of checking again.
    pub fn start(&mut self, update_failed: bool) -> Step {
        if update_failed {
            self.warn_failed_install()
        } else {
            self.request_check(CheckTrigger::Startup)
        }
    }

    /// Starts a check when nothing else is under way. A manual request
    /// during a startup check makes that check show its result.
    pub fn request_check(&mut self, trigger: CheckTrigger) -> Step {
        match self.phase {
            Phase::Idle => {
                self.phase = Phase::Checking(trigger);
                Step::Check(trigger)
            }
            Phase::Checking(CheckTrigger::Startup) if trigger == CheckTrigger::Manual => {
                self.phase = Phase::Checking(CheckTrigger::Manual);
                Step::Done
            }
            _ => Step::Done,
        }
    }

    pub fn check_finished(&mut self, outcome: CheckOutcome) -> Step {
        let Phase::Checking(trigger) = self.phase else {
            return self.unexpected("a check result");
        };
        self.phase = Phase::Idle;
        let manual = trigger == CheckTrigger::Manual;
        match outcome {
            CheckOutcome::Skipped => Step::Done,
            CheckOutcome::Checked {
                installation,
                check,
            } => {
                self.last_checked = Some(local_time());
                match check.latest_version.clone() {
                    Some(latest) if check.update_available => {
                        self.offer(check, latest, installation)
                    }
                    latest => {
                        if !manual {
                            return Step::Done;
                        }
                        let description = if latest.is_some() {
                            format!("You are already on the latest version ({}).", self.version)
                        } else {
                            format!(
                                "No stable Steelgum release has been published. Current build: {}.",
                                self.version
                            )
                        };
                        let description = format!("{description}{}", self.checked_suffix());
                        self.notice(PromptLevel::Info, description)
                    }
                }
            }
            CheckOutcome::Failed(error) => {
                self.last_checked = Some(local_time());
                record(&ErrorChain(&error).to_string());
                if manual {
                    self.notice(PromptLevel::Critical, ErrorChain(&error).to_string())
                } else {
                    Step::Done
                }
            }
        }
    }

    pub fn choose(&mut self, choice: Choice) -> Step {
        let Phase::Prompting(question) = mem::replace(&mut self.phase, Phase::Idle) else {
            return self.unexpected("a prompt choice");
        };
        match (question, choice) {
            (_, Choice::Dismiss) => Step::Done,
            (
                Question::Offer {
                    check,
                    latest,
                    installation: Some(installation),
                },
                Choice::UpdateNow,
            ) => {
                self.phase = Phase::Installing { check };
                Step::Install {
                    installation,
                    version: latest,
                }
            }
            (Question::Offer { check, .. }, Choice::ViewReleaseNotes)
            | (Question::InstallFailed { check }, Choice::OpenDownloadPage) => {
                match open_release_notes(&check) {
                    Ok(()) => Step::Done,
                    Err(error) => {
                        self.notice(PromptLevel::Critical, ErrorChain(&error).to_string())
                    }
                }
            }
            (Question::FailedInstallWarning, Choice::OpenUpdateLog) => match open_update_log() {
                Ok(()) => Step::Done,
                Err(error) => self.notice(PromptLevel::Critical, ErrorChain(&error).to_string()),
            },
            (question, choice) => {
                record(&format!(
                    "The update prompt for {question:?} has no {choice:?} button"
                ));
                Step::Done
            }
        }
    }

    pub fn install_finished(&mut self, result: Result<(), UpdateError>) -> Step {
        let Phase::Installing { check } = mem::replace(&mut self.phase, Phase::Idle) else {
            return self.unexpected("an install result");
        };
        match result {
            Ok(()) => {
                self.phase = Phase::Installing { check };
                Step::Quit
            }
            Err(error) => {
                let description = ErrorChain(&error).to_string();
                record(&description);
                self.ask(
                    Question::InstallFailed { check },
                    Prompt {
                        level: PromptLevel::Critical,
                        title: "Steelgum could not start the updater",
                        description,
                        buttons: vec![
                            button("Open Download Page", Choice::OpenDownloadPage),
                            button("Close", Choice::Dismiss),
                        ],
                    },
                )
            }
        }
    }

    fn warn_failed_install(&mut self) -> Step {
        match update_log_path() {
            Ok(path) => self.ask(
                Question::FailedInstallWarning,
                Prompt {
                    level: PromptLevel::Warning,
                    title: "Steelgum Update Failed",
                    description: format!(
                        "Steelgum could not install the update, so this version is still installed.\n\nUpdate log: {}",
                        path.display()
                    ),
                    buttons: vec![
                        button("Open Update Log", Choice::OpenUpdateLog),
                        button("Close", Choice::Dismiss),
                    ],
                },
            ),
            Err(error) => self.notice(
                PromptLevel::Critical,
                format!(
                    "Steelgum could not install the update. {}",
                    ErrorChain(&error)
                ),
            ),
        }
    }

    fn offer(
        &mut self,
        check: UpdateCheck,
        latest: VersionLabel,
        installation: Option<Installation>,
    ) -> Step {
        let description = format!(
            "Steelgum {} → {latest}{}",
            check.current_version,
            self.checked_suffix()
        );
        let mut buttons = Vec::with_capacity(3);
        if installation.is_some() {
            buttons.push(button("Update Now", Choice::UpdateNow));
        }
        buttons.push(button("View Release Notes", Choice::ViewReleaseNotes));
        buttons.push(button("Later", Choice::Dismiss));
        self.ask(
            Question::Offer {
                check,
                latest,
                installation,
            },
            Prompt {
                level: PromptLevel::Info,
                title: "Steelgum Update Available",
                description,
                buttons,
            },
        )
    }

    fn notice(&mut self, level: PromptLevel, description: String) -> Step {
        self.ask(
            Question::Notice,
            Prompt {
                level,
                title: UPDATES_TITLE,
                description,
                buttons: vec![button("Close", Choice::Dismiss)],
            },
        )
    }

    fn ask(&mut self, question: Question, prompt: Prompt) -> Step {
        self.phase = Phase::Prompting(question);
        Step::Prompt(prompt)
    }

    fn checked_suffix(&self) -> String {
        match &self.last_checked {
            Some(time) => format!("\n\nLast checked {time}"),
            None => String::new(),
        }
    }

    /// An event the current phase does not expect is an app defect. It is
    /// logged and the flow stays where it is.
    fn unexpected(&self, event: &str) -> Step {
        record(&format!(
            "The update flow ignored {event} while {:?}",
            self.phase
        ));
        Step::Done
    }
}

fn local_time() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S %Z")
        .to_string()
}

/// Writes a failure to the update log, or to the diagnostic log when the
/// update log fails.
fn record(message: &str) {
    if let Err(error) = log_message(message) {
        steelgum_platform::log::error(format_args!(
            "{message} (the update log could not record it: {})",
            ErrorChain(&error)
        ));
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
