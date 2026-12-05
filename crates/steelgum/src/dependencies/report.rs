//! A check of every dependency, as JSON for agents, as text for a terminal,
//! and the README's setup section generated from the registry.

use std::fmt::Write as _;
use std::path::PathBuf;

use serde::Serialize;

use super::guidance::{Download, Os, Step};
use super::{
    Category, Context, Dependency, DependencyId, Feature, Minimum, REGISTRY, Requirement, RustPin,
    Status, Version,
};

/// How to install one dependency on the checked system.
#[derive(Clone, Debug, Serialize)]
pub struct Install {
    pub commands: Vec<Step>,
    pub downloads: &'static [Download],
    pub note: Option<&'static str>,
}

/// One dependency's result, with everything a person needs to fix it.
#[derive(Clone, Debug, Serialize)]
pub struct Entry {
    pub id: DependencyId,
    pub name: &'static str,
    pub requirement: Requirement,
    pub category: Category,
    pub features: &'static [Feature],
    /// What Steelgum needs it for, to finish "Steelgum needs it to ...".
    pub purpose: String,
    pub minimum_version: Option<Version>,
    pub minimum_reason: &'static str,
    #[serde(flatten)]
    pub status: Status,
    /// The path the person set in Settings → Setup, if any.
    pub path_in_settings: Option<PathBuf>,
    pub install: Install,
}

impl Entry {
    pub(super) fn new(dependency: &'static Dependency, status: Status, context: &Context) -> Self {
        let install = match dependency.guidance_for(context.environment.os) {
            Some(guidance) => Install {
                commands: guidance.commands(&context.rust),
                downloads: guidance.downloads,
                note: guidance.note,
            },
            // `check_all` lists only the dependencies that apply here.
            None => Install {
                commands: Vec::new(),
                downloads: &[],
                note: None,
            },
        };
        Self {
            id: dependency.id,
            name: dependency.name,
            requirement: dependency.requirement,
            category: dependency.category,
            features: dependency.features,
            purpose: dependency.purpose(),
            minimum_version: dependency.minimum.resolve(&context.rust),
            minimum_reason: dependency.minimum_reason,
            status,
            path_in_settings: context.overrides.get(&dependency.id).cloned(),
            install,
        }
    }

    pub fn is_required(&self) -> bool {
        self.requirement == Requirement::Required
    }

    /// Whether a project that uses `features` needs this dependency.
    pub fn needed_by(&self, features: &[Feature]) -> bool {
        self.id.dependency().needed_by(features)
    }

    /// "Optional, to run asset recipes", for a list.
    pub fn need(&self) -> String {
        format!("{}, to {}", self.requirement.label(), self.purpose)
    }
}

/// Every dependency that applies to one system, checked.
#[derive(Clone, Debug)]
pub struct Report {
    pub os: Os,
    /// The Rust version the checked project pins.
    pub rust: RustPin,
    pub entries: Vec<Entry>,
}

#[derive(Serialize)]
struct ReportJson<'a> {
    os: Os,
    /// No required dependency has a problem.
    ready: bool,
    rust_channel: &'a str,
    dependencies: &'a [Entry],
}

impl Serialize for Report {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ReportJson {
            os: self.os,
            ready: self.ready(),
            rust_channel: self.rust.channel(),
            dependencies: &self.entries,
        }
        .serialize(serializer)
    }
}

impl Report {
    pub(super) fn new(os: Os, rust: RustPin, entries: Vec<Entry>) -> Self {
        Self { os, rust, entries }
    }

    /// No required dependency has a problem.
    pub fn ready(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.status.is_ok() || !entry.is_required())
    }

    pub fn entry(&self, id: DependencyId) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// Dependencies with a problem that a project using `features` needs.
    pub fn problems_for<'a, 'f>(
        &'a self,
        features: &'f [Feature],
    ) -> impl Iterator<Item = &'a Entry> + use<'a, 'f> {
        self.entries
            .iter()
            .filter(move |entry| !entry.status.is_ok() && entry.needed_by(features))
    }

    /// The report for a terminal: one line per dependency, and the install
    /// steps under each one with a problem.
    pub fn text(&self) -> String {
        let mut text = format!("Steelgum setup on {}\n\n", self.os.label());
        let mut problems = 0;
        for entry in &self.entries {
            if entry.status.is_ok() {
                let _ = writeln!(text, "[ok]      {}: {}", entry.name, entry.status.summary());
                continue;
            }
            problems += 1;
            let _ = writeln!(text, "[problem] {}: {}", entry.name, entry.status.summary());
            let _ = writeln!(text, "          {}.", entry.need());
            if let Some(minimum) = &entry.minimum_version {
                let _ = writeln!(
                    text,
                    "          Minimum version {minimum}. {}",
                    entry.minimum_reason
                );
            }
            if let Some(guidance) = entry.id.dependency().guidance_for(self.os) {
                for line in guidance.text(&self.rust).lines() {
                    let _ = writeln!(text, "          {line}");
                }
            }
            let _ = writeln!(
                text,
                "          If it is installed somewhere else, set its path in Settings → Setup."
            );
        }
        let _ = write!(
            text,
            "\n{}\n",
            match problems {
                0 => "Everything Steelgum uses is installed.".to_owned(),
                count => format!(
                    "{count} to fix. Required ones stop Steelgum working; optional ones stop only the features named."
                ),
            }
        );
        text
    }
}

/// The "Setting up a development machine" table and steps in README.md,
/// generated from the registry. A test keeps the README equal to this.
pub fn readme_section() -> String {
    let rust = RustPin::steelgum();
    let mut text = String::from(
        "| Dependency | Category | Need | Steelgum needs it to | Minimum version |\n| --- | --- | --- | --- | --- |\n",
    );
    for dependency in &REGISTRY {
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} |",
            dependency.name,
            dependency.category.label(),
            dependency.requirement.label(),
            dependency.purpose(),
            minimum_text(dependency, &rust)
        );
    }
    for dependency in &REGISTRY {
        let _ = write!(
            text,
            "\n**{}.** {}\n\n",
            dependency.name, dependency.minimum_reason
        );
        for guidance in dependency.guidance {
            for step in guidance.commands(&rust) {
                // A command with a backtick, such as PowerShell's escapes,
                // needs a double-backtick code span.
                let fence = if step.command.contains('`') {
                    "`` "
                } else {
                    "`"
                };
                let close = if step.command.contains('`') {
                    " ``"
                } else {
                    "`"
                };
                let _ = writeln!(
                    text,
                    "- {}, {}: {fence}{}{close}",
                    guidance.os.label(),
                    step.with,
                    step.command
                );
            }
            for download in guidance.downloads {
                let _ = writeln!(
                    text,
                    "- {}: [{}]({})",
                    guidance.os.label(),
                    download.label,
                    download.url
                );
            }
            if let Some(note) = guidance.note {
                let _ = writeln!(text, "- {}: {note}", guidance.os.label());
            }
        }
    }
    text
}

fn minimum_text(dependency: &Dependency, rust: &RustPin) -> String {
    match dependency.minimum {
        Minimum::Any => "Any".to_owned(),
        Minimum::Version(version) => version.to_owned(),
        Minimum::RustPin => format!("The project's rust-toolchain.toml ({})", rust.channel()),
    }
}
