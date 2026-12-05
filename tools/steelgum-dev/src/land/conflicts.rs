//! Conflicts a rebase stopped on, read from `git status --porcelain=v1 -z`.

use std::fmt;

/// The commit the rebase stopped on and the files it could not merge.
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictReport {
    /// Short hash and subject of the branch commit that conflicted.
    pub commit: String,
    pub files: Vec<ConflictFile>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConflictFile {
    pub path: String,
    pub kind: ConflictKind,
}

/// Git's unmerged states. In a rebase, "ours" is `dev` and "theirs" is the
/// branch commit being replayed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ConflictKind {
    BothChanged,
    BothAdded,
    BothDeleted,
    AddedOnDev,
    AddedOnBranch,
    DeletedOnDev,
    DeletedOnBranch,
}

impl ConflictKind {
    fn from_status(status: &str) -> Option<Self> {
        Some(match status {
            "UU" => Self::BothChanged,
            "AA" => Self::BothAdded,
            "DD" => Self::BothDeleted,
            "AU" => Self::AddedOnDev,
            "UA" => Self::AddedOnBranch,
            "DU" => Self::DeletedOnDev,
            "UD" => Self::DeletedOnBranch,
            _ => return None,
        })
    }

    fn describe(self) -> &'static str {
        match self {
            Self::BothChanged => "changed on dev and on the branch",
            Self::BothAdded => "added on dev and on the branch",
            Self::BothDeleted => "deleted on dev and on the branch",
            Self::AddedOnDev => "added on dev",
            Self::AddedOnBranch => "added on the branch",
            Self::DeletedOnDev => "deleted on dev, changed on the branch",
            Self::DeletedOnBranch => "changed on dev, deleted on the branch",
        }
    }
}

/// The unmerged files in `git status --porcelain=v1 -z` output.
pub fn unmerged_files(status: &str) -> Vec<ConflictFile> {
    let mut files = Vec::new();
    let mut entries = status.split('\0').filter(|entry| !entry.is_empty());
    while let Some(entry) = entries.next() {
        let Some((code, path)) = entry.split_at_checked(2) else {
            continue;
        };
        // A rename or copy is followed by its source path as its own entry.
        if code.starts_with(['R', 'C']) {
            entries.next();
            continue;
        }
        if let Some(kind) = ConflictKind::from_status(code) {
            files.push(ConflictFile {
                path: path.trim_start().to_owned(),
                kind,
            });
        }
    }
    files
}

impl fmt::Display for ConflictReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            formatter,
            "The rebase onto dev stopped at {} with {} conflicting file{}:",
            self.commit,
            self.files.len(),
            if self.files.len() == 1 { "" } else { "s" }
        )?;
        for file in &self.files {
            writeln!(formatter, "  {} ({})", file.path, file.kind.describe())?;
        }
        write!(
            formatter,
            "The rebase was aborted and dev is unchanged. Rebase the branch onto dev, \
             resolve these files, commit, and run land again."
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_unmerged_state_and_skips_others() {
        let status = "UU src/lib.rs\0M  README.md\0AA new.rs\0DU gone.rs\0UD kept.rs\0\
                      ?? scratch.txt\0R  renamed.rs\0UU looks-unmerged-but-is-a-source.rs\0";
        let files = unmerged_files(status);
        assert_eq!(
            files,
            vec![
                ConflictFile {
                    path: "src/lib.rs".into(),
                    kind: ConflictKind::BothChanged
                },
                ConflictFile {
                    path: "new.rs".into(),
                    kind: ConflictKind::BothAdded
                },
                ConflictFile {
                    path: "gone.rs".into(),
                    kind: ConflictKind::DeletedOnDev
                },
                ConflictFile {
                    path: "kept.rs".into(),
                    kind: ConflictKind::DeletedOnBranch
                },
            ]
        );
    }

    #[test]
    fn keeps_spaces_in_paths() {
        let files = unmerged_files("UU docs/a file.md\0");
        assert_eq!(files[0].path, "docs/a file.md");
    }

    #[test]
    fn report_names_the_commit_and_each_file() {
        let report = ConflictReport {
            commit: "abc1234 feat: add doors".into(),
            files: unmerged_files("UU crates/steelgum/src/lib.rs\0UD docs/old.md\0"),
        };
        let text = report.to_string();
        assert!(text.starts_with(
            "The rebase onto dev stopped at abc1234 feat: add doors with 2 conflicting files:"
        ));
        assert!(text.contains("  crates/steelgum/src/lib.rs (changed on dev and on the branch)"));
        assert!(text.contains("  docs/old.md (changed on dev, deleted on the branch)"));
        assert!(text.contains("dev is unchanged"));
    }
}
