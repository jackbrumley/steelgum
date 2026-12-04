//! Transitions of the update flow that touch neither the network, the
//! browser nor the update log.

use super::*;

fn check(latest: Option<&str>, update_available: bool) -> UpdateCheck {
    UpdateCheck {
        current_version: VersionLabel("1.0.0".into()),
        latest_version: latest.map(|version| VersionLabel(version.into())),
        update_available,
        release_url: None,
        notes_url: None,
    }
}

fn checking(trigger: CheckTrigger) -> UpdateFlow {
    let mut flow = UpdateFlow::new("1.0.0");
    assert!(matches!(flow.request_check(trigger), Step::Check(found) if found == trigger));
    flow
}

fn prompt(step: Step) -> Prompt {
    match step {
        Step::Prompt(prompt) => {
            // The apps map one to three buttons onto native dialogs, and
            // treat Escape or closing as the last one.
            assert!((1..=3).contains(&prompt.buttons.len()), "{prompt:?}");
            assert_eq!(
                prompt.buttons.last().map(|button| button.choice),
                Some(Choice::Dismiss)
            );
            prompt
        }
        other => panic!("expected a prompt, got {other:?}"),
    }
}

fn choices(prompt: &Prompt) -> Vec<Choice> {
    prompt.buttons.iter().map(|button| button.choice).collect()
}

#[test]
fn a_new_check_waits_for_the_running_one() {
    let mut flow = checking(CheckTrigger::Manual);
    assert!(flow.is_busy());
    assert_eq!(flow.status(), Some(CHECKING));
    assert!(matches!(
        flow.request_check(CheckTrigger::Manual),
        Step::Done
    ));
}

#[test]
fn a_manual_request_makes_the_startup_check_show_its_result() {
    let mut flow = checking(CheckTrigger::Startup);
    assert!(matches!(
        flow.request_check(CheckTrigger::Manual),
        Step::Done
    ));
    let notice = prompt(flow.check_finished(CheckOutcome::Checked {
        installation: None,
        check: check(Some("1.0.0"), false),
    }));
    assert_eq!(notice.level, PromptLevel::Info);
    assert!(
        notice
            .description
            .starts_with("You are already on the latest version (1.0.0).")
    );
}

#[test]
fn a_startup_check_without_an_update_stays_quiet() {
    let mut flow = checking(CheckTrigger::Startup);
    let step = flow.check_finished(CheckOutcome::Checked {
        installation: None,
        check: check(Some("1.0.0"), false),
    });
    assert!(matches!(step, Step::Done));
    assert!(!flow.is_busy());
    assert!(flow.last_checked().is_some());
}

#[test]
fn a_skipped_check_records_no_time() {
    let mut flow = checking(CheckTrigger::Startup);
    assert!(matches!(
        flow.check_finished(CheckOutcome::Skipped),
        Step::Done
    ));
    assert!(flow.last_checked().is_none());
}

#[test]
fn a_manual_check_without_releases_says_so() {
    let mut flow = checking(CheckTrigger::Manual);
    let notice = prompt(flow.check_finished(CheckOutcome::Checked {
        installation: None,
        check: check(None, false),
    }));
    assert!(
        notice
            .description
            .starts_with("No stable Steelgum release has been published. Current build: 1.0.0.")
    );
    assert_eq!(choices(&notice), [Choice::Dismiss]);
    assert!(matches!(flow.choose(Choice::Dismiss), Step::Done));
    assert!(!flow.is_busy());
}

#[test]
fn an_uninstalled_copy_is_offered_release_notes_only() {
    let mut flow = checking(CheckTrigger::Manual);
    let offer = prompt(flow.check_finished(CheckOutcome::Checked {
        installation: None,
        check: check(Some("2.0.0"), true),
    }));
    assert_eq!(offer.title, "Steelgum Update Available");
    assert!(
        offer
            .description
            .starts_with("Steelgum 1.0.0 → 2.0.0\n\nLast checked ")
    );
    assert_eq!(choices(&offer), [Choice::ViewReleaseNotes, Choice::Dismiss]);
    assert_eq!(offer.choice_labelled("Later"), Choice::Dismiss);
    assert_eq!(offer.choice(5), Choice::Dismiss);
}

#[test]
fn update_now_installs_and_quits() {
    let mut flow = checking(CheckTrigger::Startup);
    let offer = prompt(flow.check_finished(CheckOutcome::Checked {
        installation: Some(Installation::for_tests()),
        check: check(Some("2.0.0"), true),
    }));
    assert_eq!(
        choices(&offer),
        [Choice::UpdateNow, Choice::ViewReleaseNotes, Choice::Dismiss]
    );
    let step = flow.choose(offer.choice(0));
    assert!(matches!(&step, Step::Install { version, .. } if version.to_string() == "2.0.0"));
    assert_eq!(flow.status(), Some(INSTALLING));
    assert!(matches!(flow.install_finished(Ok(())), Step::Quit));
    assert_eq!(flow.status(), Some(INSTALLING));
}

#[test]
fn startup_after_a_failed_install_warns_instead_of_checking() {
    let mut flow = UpdateFlow::new("1.0.0");
    let warning = prompt(flow.start(true));
    if warning.level == PromptLevel::Warning {
        assert_eq!(warning.title, "Steelgum Update Failed");
        assert_eq!(choices(&warning), [Choice::OpenUpdateLog, Choice::Dismiss]);
    } else {
        // This machine has no configuration folder to hold the log.
        assert_eq!(choices(&warning), [Choice::Dismiss]);
    }
    assert!(matches!(flow.choose(Choice::Dismiss), Step::Done));
    assert!(matches!(
        flow.start(false),
        Step::Check(CheckTrigger::Startup)
    ));
}
