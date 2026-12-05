//! The editor's setup check as a state machine: the check at launch, the
//! problems window, "Check again" and "Don't show again".
//!
//! The front end runs the check on a background thread when a step says
//! [`Step::Check`], and passes the report to [`LaunchCheck::finished`].
//! Which problems the window lists depends on the open project's features
//! and the optional dependencies the person dismissed, so callers pass an
//! [`Attention`] whenever that matters.

use std::collections::BTreeSet;

use super::{DependencyId, Entry, Feature, Report};

/// What the front end must do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Run the check in the background and call [`LaunchCheck::finished`].
    Check,
    /// Nothing: a check is already running, or none is needed.
    Wait,
}

/// Whether the problems window shows when a running check ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// The launch check: show it only when something needs attention.
    IfNeeded,
    /// The person asked to see it, so show it even when all is well.
    Always,
    /// A check started from the Setup page, which shows the result itself.
    Quietly,
}

/// Whether the problems window is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modal {
    Closed,
    Open,
}

/// The open project's needs and the person's choices, which decide what
/// the problems window lists.
#[derive(Clone, Copy, Debug)]
pub struct Attention<'a> {
    /// Features the open project uses.
    pub features: &'a [Feature],
    /// Optional dependencies the person chose not to hear about at launch.
    pub dismissed: &'a BTreeSet<DependencyId>,
}

#[derive(Clone, Debug, Default)]
pub enum LaunchCheck {
    /// Nothing has been checked yet.
    #[default]
    NotStarted,
    /// A check is running. The last result stays readable meanwhile.
    Checking {
        previous: Option<Report>,
        then: Reveal,
    },
    /// The last check's result.
    Checked { report: Report, modal: Modal },
}

impl LaunchCheck {
    /// The check at launch.
    pub fn start(&mut self) -> Step {
        match self {
            Self::NotStarted => {
                *self = Self::Checking {
                    previous: None,
                    then: Reveal::IfNeeded,
                };
                Step::Check
            }
            Self::Checking { .. } | Self::Checked { .. } => Step::Wait,
        }
    }

    /// "Check again". An open window stays open to show the new result.
    pub fn check_again(&mut self) -> Step {
        match std::mem::take(self) {
            Self::NotStarted => self.start(),
            Self::Checking { previous, then } => {
                *self = Self::Checking { previous, then };
                Step::Wait
            }
            Self::Checked { report, modal } => {
                *self = Self::Checking {
                    previous: Some(report),
                    then: match modal {
                        Modal::Open => Reveal::Always,
                        Modal::Closed => Reveal::Quietly,
                    },
                };
                Step::Check
            }
        }
    }

    /// A check ended with `report`.
    pub fn finished(&mut self, report: Report, attention: Attention<'_>) {
        let then = match self {
            Self::Checking { then, .. } => *then,
            // A result nobody waited for still replaces the old one.
            Self::NotStarted => Reveal::Quietly,
            Self::Checked { modal, .. } => match modal {
                Modal::Open => Reveal::Always,
                Modal::Closed => Reveal::Quietly,
            },
        };
        let open = match then {
            Reveal::Always => true,
            Reveal::IfNeeded => !problems(&report, attention).is_empty(),
            Reveal::Quietly => false,
        };
        *self = Self::Checked {
            report,
            modal: if open { Modal::Open } else { Modal::Closed },
        };
    }

    /// The check could not run at all, such as when the project's
    /// `rust-toolchain.toml` is unreadable. The front end shows why; the
    /// last result, if any, stays.
    pub fn failed(&mut self) {
        *self = match std::mem::take(self) {
            Self::Checking {
                previous: Some(report),
                ..
            } => Self::Checked {
                report,
                modal: Modal::Closed,
            },
            Self::Checking { previous: None, .. } => Self::NotStarted,
            other => other,
        };
    }

    /// Show the problems window, now or when the running check ends.
    pub fn open(&mut self) -> Step {
        match self {
            Self::NotStarted => {
                *self = Self::Checking {
                    previous: None,
                    then: Reveal::Always,
                };
                Step::Check
            }
            Self::Checking { then, .. } => {
                *then = Reveal::Always;
                Step::Wait
            }
            Self::Checked { modal, .. } => {
                *modal = Modal::Open;
                Step::Wait
            }
        }
    }

    /// Close the problems window.
    pub fn close(&mut self) {
        match self {
            Self::NotStarted => {}
            Self::Checking { then, .. } => *then = Reveal::Quietly,
            Self::Checked { modal, .. } => *modal = Modal::Closed,
        }
    }

    /// The person dismissed an optional dependency. The window closes once
    /// nothing in it is left.
    pub fn dismissed(&mut self, attention: Attention<'_>) {
        if let Self::Checked {
            report,
            modal: modal @ Modal::Open,
        } = self
            && problems(report, attention).is_empty()
        {
            *modal = Modal::Closed;
        }
    }

    pub fn is_open(&self) -> bool {
        matches!(
            self,
            Self::Checked {
                modal: Modal::Open,
                ..
            }
        )
    }

    pub fn is_checking(&self) -> bool {
        matches!(self, Self::Checking { .. })
    }

    /// The latest report, which stays readable while a new check runs.
    pub fn report(&self) -> Option<&Report> {
        match self {
            Self::NotStarted => None,
            Self::Checking { previous, .. } => previous.as_ref(),
            Self::Checked { report, .. } => Some(report),
        }
    }

    /// The state's name for agents: `not_started`, `checking` or `checked`.
    pub fn label(&self) -> &'static str {
        match self {
            Self::NotStarted => "not_started",
            Self::Checking { .. } => "checking",
            Self::Checked { .. } => "checked",
        }
    }

    /// The problems the window lists.
    pub fn problems<'a>(&'a self, attention: Attention<'_>) -> Vec<&'a Entry> {
        match self.report() {
            Some(report) => problems(report, attention),
            None => Vec::new(),
        }
    }
}

/// Problems a project with these needs must hear about: every required
/// dependency with a problem, and each optional one it uses unless the
/// person dismissed it.
fn problems<'a>(report: &'a Report, attention: Attention<'_>) -> Vec<&'a Entry> {
    report
        .problems_for(attention.features)
        .filter(|entry| entry.is_required() || !attention.dismissed.contains(&entry.id))
        .collect()
}
