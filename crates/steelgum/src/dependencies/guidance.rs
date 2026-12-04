//! How to install a dependency on each operating system: the exact
//! commands for each package manager, and the official download page.

use std::fmt::Write as _;

use serde::Serialize;

use super::RustPin;

/// Where a command names the Rust version the project pins.
const RUST_CHANNEL: &str = "{rust_channel}";

/// The operating systems Steelgum supports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Os {
    Linux,
    Windows,
}

impl Os {
    /// This computer's system. Steelgum supports Linux and Windows; other
    /// Unix-like systems get the Linux guidance, the closest match.
    pub const CURRENT: Self = if cfg!(windows) {
        Self::Windows
    } else {
        Self::Linux
    };

    pub fn label(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        }
    }

    /// An executable's file name on this system: `git` or `git.exe`.
    pub fn executable(self, program: &str) -> String {
        match self {
            Self::Linux => program.to_owned(),
            Self::Windows => format!("{program}.exe"),
        }
    }
}

/// One way to install a dependency, such as `apt` with its command.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct InstallCommand {
    /// The package manager and the systems that use it, such as
    /// `apt (Debian, Ubuntu)`.
    pub with: &'static str,
    /// The exact command to run. `{rust_channel}` stands for the Rust
    /// version the project pins; [`Guidance::commands`] fills it in.
    pub command: &'static str,
}

/// An official download page.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Download {
    pub label: &'static str,
    pub url: &'static str,
}

/// How to install a dependency on one operating system.
#[derive(Clone, Copy, Debug)]
pub struct Guidance {
    pub os: Os,
    pub commands: &'static [InstallCommand],
    pub downloads: &'static [Download],
    /// Anything a person must know beyond the commands.
    pub note: Option<&'static str>,
}

/// An install command with the project's Rust version filled in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    pub with: &'static str,
    pub command: String,
}

impl Guidance {
    /// The commands, with `{rust_channel}` replaced by the pinned channel.
    pub fn commands(&self, rust: &RustPin) -> Vec<Step> {
        self.commands
            .iter()
            .map(|install| Step {
                with: install.with,
                command: install.command.replace(RUST_CHANNEL, rust.channel()),
            })
            .collect()
    }

    /// The steps as text for a terminal or an error message, one per line,
    /// ending with a line break.
    pub fn text(&self, rust: &RustPin) -> String {
        let mut text = format!("To install it on {}:\n", self.os.label());
        for step in self.commands(rust) {
            let _ = writeln!(text, "  {}: {}", step.with, step.command);
        }
        for download in self.downloads {
            let _ = writeln!(text, "  {}: {}", download.label, download.url);
        }
        if let Some(note) = self.note {
            let _ = writeln!(text, "  Note: {note}");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUIDANCE: Guidance = Guidance {
        os: Os::Linux,
        commands: &[
            InstallCommand {
                with: "apt (Debian, Ubuntu)",
                command: "sudo apt install git",
            },
            InstallCommand {
                with: "rustup",
                command: "rustup toolchain install {rust_channel}",
            },
        ],
        downloads: &[Download {
            label: "Download",
            url: "https://git-scm.com/downloads",
        }],
        note: Some("Restart Steelgum afterwards."),
    };

    #[test]
    fn text_lists_each_command_link_and_note() {
        let text = GUIDANCE.text(&RustPin::steelgum());
        let channel = RustPin::steelgum().channel().to_owned();
        assert_eq!(
            text,
            format!(
                "To install it on Linux:\n  apt (Debian, Ubuntu): sudo apt install git\n  rustup: rustup toolchain install {channel}\n  Download: https://git-scm.com/downloads\n  Note: Restart Steelgum afterwards.\n"
            )
        );
    }

    #[test]
    fn executables_carry_the_windows_suffix() {
        assert_eq!(Os::Linux.executable("git"), "git");
        assert_eq!(Os::Windows.executable("git"), "git.exe");
    }
}
