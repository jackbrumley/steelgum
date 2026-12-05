//! How a command that checks something exits: a playtest runner given
//! `--playtest`, `cargo dev --playtest` and `cargo dev verify-game`.
//!
//! A script or agent tells a check that ran and failed from one that could
//! not run by the exit code alone, without reading the output:
//!
//! | Code | Meaning |
//! | --- | --- |
//! | 0 | The check ran and passed. |
//! | 1 | The check ran and failed, such as a route whose expectations failed. |
//! | 2 | The check could not run: bad arguments, an unreadable route, a failed build or a runner error. |
//!
//! Any other code, such as a panic's 101, also means the check could not
//! run.

use std::process::ExitStatus;

/// The outcome of a check, as its exit code reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckExit {
    Passed,
    Failed,
    CouldNotRun,
}

impl CheckExit {
    /// The outcome of a check that ran.
    pub fn ran(passed: bool) -> Self {
        if passed { Self::Passed } else { Self::Failed }
    }

    /// The process exit code.
    pub fn code(self) -> u8 {
        match self {
            Self::Passed => 0,
            Self::Failed => 1,
            Self::CouldNotRun => 2,
        }
    }

    /// Read a checking child's exit status. A status without a code, from a
    /// signal, or with an unknown code means the check could not run.
    pub fn from_status(status: ExitStatus) -> Self {
        match status.code() {
            Some(0) => Self::Passed,
            Some(1) => Self::Failed,
            _ => Self::CouldNotRun,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CheckExit;

    #[test]
    fn each_outcome_has_a_distinct_code() {
        assert_eq!(CheckExit::ran(true).code(), 0);
        assert_eq!(CheckExit::ran(false).code(), 1);
        assert_eq!(CheckExit::CouldNotRun.code(), 2);
    }
}
