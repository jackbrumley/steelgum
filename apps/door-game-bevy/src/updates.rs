//! The game window's update prompts. `steelgum_update::prompt::UpdateFlow`
//! decides every step; this module shows its prompts as native dialogs and
//! runs its checks and installs on their own threads.

use std::{sync::mpsc, thread};

use bevy::app::AppExit;
use bevy::prelude::*;
use rfd::{MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use steelgum_update::UpdateError;
use steelgum_update::prompt::{
    CheckOutcome, CheckTrigger, Choice, Prompt, PromptLevel, Step, UpdateFlow, run_check,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK_THREAD: &str = "update-check";
const INSTALL_THREAD: &str = "update-install";

pub(crate) struct Updates {
    flow: UpdateFlow,
    update_failed: bool,
    work: Option<Work>,
}

/// The thread the flow is waiting for. Dialogs block the frame, so only
/// checks and installs run elsewhere.
enum Work {
    Checking(mpsc::Receiver<CheckOutcome>),
    Installing(mpsc::Receiver<Result<(), UpdateError>>),
}

impl Updates {
    pub(crate) fn new(update_failed: bool) -> Self {
        Self {
            flow: UpdateFlow::new(VERSION),
            update_failed,
            work: None,
        }
    }

    pub(crate) fn window_status(&self) -> &'static str {
        match self.flow.status() {
            Some(status) => status,
            None => "F6 Updates",
        }
    }

    /// Runs the flow's steps until it waits for a thread or the next request.
    fn run(&mut self, mut step: Step, exit: &mut MessageWriter<AppExit>) {
        loop {
            step = match step {
                Step::Done => return,
                Step::Check(trigger) => {
                    match spawn(CHECK_THREAD, move || run_check(trigger, VERSION)) {
                        Ok(receiver) => {
                            self.work = Some(Work::Checking(receiver));
                            return;
                        }
                        Err(error) => self.flow.check_finished(CheckOutcome::Failed(error)),
                    }
                }
                Step::Prompt(prompt) => self.flow.choose(show(&prompt)),
                Step::Install {
                    installation,
                    version,
                } => match spawn(INSTALL_THREAD, move || {
                    steelgum_update::begin_install(&installation, &version)
                }) {
                    Ok(receiver) => {
                        self.work = Some(Work::Installing(receiver));
                        return;
                    }
                    Err(error) => self.flow.install_finished(Err(error)),
                },
                Step::Quit => {
                    exit.write(AppExit::Success);
                    return;
                }
            };
        }
    }
}

pub(crate) fn startup(mut updates: NonSendMut<Updates>, mut exit: MessageWriter<AppExit>) {
    let update_failed = updates.update_failed;
    let step = updates.flow.start(update_failed);
    updates.run(step, &mut exit);
}

pub(crate) fn poll(
    keys: Res<ButtonInput<KeyCode>>,
    mut updates: NonSendMut<Updates>,
    mut exit: MessageWriter<AppExit>,
) {
    let updates = &mut *updates;
    if keys.just_pressed(KeyCode::F6) {
        let step = updates.flow.request_check(CheckTrigger::Manual);
        updates.run(step, &mut exit);
    }
    let step = match &updates.work {
        None => return,
        Some(Work::Checking(receiver)) => match receive(receiver, CHECK_THREAD) {
            None => return,
            Some(Ok(outcome)) => updates.flow.check_finished(outcome),
            Some(Err(error)) => updates.flow.check_finished(CheckOutcome::Failed(error)),
        },
        Some(Work::Installing(receiver)) => match receive(receiver, INSTALL_THREAD) {
            None => return,
            Some(Ok(result)) => updates.flow.install_finished(result),
            Some(Err(error)) => updates.flow.install_finished(Err(error)),
        },
    };
    updates.work = None;
    updates.run(step, &mut exit);
}

fn spawn<T: Send + 'static>(
    name: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<mpsc::Receiver<T>, UpdateError> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            // Closing the window drops the receiver, and nobody needs the result.
            let _ = sender.send(work());
        })
        .map_err(|source| UpdateError::Io {
            context: format!("could not start the {name} thread"),
            source,
        })?;
    Ok(receiver)
}

/// The thread's result once it has one. A thread that ended without one is
/// an error.
fn receive<T>(receiver: &mpsc::Receiver<T>, name: &'static str) -> Option<Result<T, UpdateError>> {
    match receiver.try_recv() {
        Ok(value) => Some(Ok(value)),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err(UpdateError::ThreadStopped(name))),
    }
}

/// Shows the prompt as a blocking native dialog and returns the choice.
fn show(prompt: &Prompt) -> Choice {
    let level = match prompt.level {
        PromptLevel::Info => MessageLevel::Info,
        PromptLevel::Warning => MessageLevel::Warning,
        PromptLevel::Critical => MessageLevel::Error,
    };
    let labels: Vec<String> = prompt
        .buttons
        .iter()
        .map(|button| button.label.to_owned())
        .collect();
    // UpdateFlow prompts have one to three buttons; its tests check this.
    let buttons = match labels.as_slice() {
        [first, second, third] => {
            MessageButtons::YesNoCancelCustom(first.clone(), second.clone(), third.clone())
        }
        [first, second] => MessageButtons::OkCancelCustom(first.clone(), second.clone()),
        [only] => MessageButtons::OkCustom(only.clone()),
        _ => MessageButtons::Ok,
    };
    let result = MessageDialog::new()
        .set_level(level)
        .set_title(prompt.title)
        .set_description(prompt.description.clone())
        .set_buttons(buttons)
        .show();
    match result {
        MessageDialogResult::Ok | MessageDialogResult::Yes => prompt.choice(0),
        MessageDialogResult::No => prompt.choice(1),
        MessageDialogResult::Custom(label) => prompt.choice_labelled(&label),
        // The last button always dismisses, as Escape and closing do.
        MessageDialogResult::Cancel => Choice::Dismiss,
    }
}
