//! Dotted version numbers read from a tool's own report, such as
//! `git version 2.43.0` or `Blender 5.3.0`, and compared part by part.

use std::cmp::Ordering;
use std::fmt;

use serde::Serialize;

/// A dotted version such as `4.2` or `1.99.1`. Missing trailing parts
/// count as zero, so `4.2` equals `4.2.0`.
#[derive(Clone, Debug, Eq)]
pub struct Version(Vec<u32>);

impl Version {
    /// Parse the leading numeric parts of `text`: `2.45.1.windows.1` reads
    /// as `2.45.1` and `1.100.0-nightly` as `1.100.0`. `None` when `text`
    /// does not start with a number.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = Vec::new();
        for part in text.split('.') {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            if digits.is_empty() {
                break;
            }
            parts.push(digits.parse().ok()?);
            if digits.len() != part.len() {
                break;
            }
        }
        (!parts.is_empty()).then_some(Self(parts))
    }

    /// The version that follows `prefix` at the start of a line of a tool's
    /// report, such as `cargo 1.99.1 (58cf8f9c3 2026-10-13)` with the prefix
    /// `cargo `. The first line that starts with the prefix is used.
    pub fn after_prefix(report: &str, prefix: &str) -> Option<Self> {
        report
            .lines()
            .map(str::trim_start)
            .find_map(|line| line.strip_prefix(prefix))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(Self::parse)
    }

    fn part(&self, index: usize) -> u32 {
        // A shorter version has zeros in the parts it does not write.
        self.0.get(index).copied().unwrap_or(0)
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let length = self.0.len().max(other.0.len());
        (0..length)
            .map(|index| self.part(index).cmp(&other.part(index)))
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text: Vec<String> = self.0.iter().map(u32::to_string).collect();
        formatter.write_str(&text.join("."))
    }
}

impl Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    #[test]
    fn reads_each_tools_report() {
        let blender = "Blender 5.3.0\n\tbuild date: 2026-11-10\n";
        assert_eq!(
            Version::after_prefix(blender, "Blender "),
            Some(version("5.3.0"))
        );
        let blender_with_warning =
            "Read prefs: \"/home/user/.config/blender\"\nBlender 4.2.3 LTS\n";
        assert_eq!(
            Version::after_prefix(blender_with_warning, "Blender "),
            Some(version("4.2.3"))
        );
        let git = "git version 2.43.0\n";
        assert_eq!(
            Version::after_prefix(git, "git version "),
            Some(version("2.43.0"))
        );
        let git_windows = "git version 2.45.1.windows.1\n";
        assert_eq!(
            Version::after_prefix(git_windows, "git version "),
            Some(version("2.45.1"))
        );
        let cargo = "cargo 1.99.1 (58cf8f9c3 2026-10-13)\n";
        assert_eq!(
            Version::after_prefix(cargo, "cargo "),
            Some(version("1.99.1"))
        );
        let nightly = "cargo 1.101.0-nightly (abc 2026-12-01)\n";
        assert_eq!(
            Version::after_prefix(nightly, "cargo "),
            Some(version("1.101.0"))
        );
        let rustup = "rustup 1.29.0 (28d1352db 2026-03-05)\ninfo: This is the version for the rustup toolchain manager\n";
        assert_eq!(
            Version::after_prefix(rustup, "rustup "),
            Some(version("1.29.0"))
        );
        let alsa = "prefix=/usr\nName: alsa\nVersion: 1.2.11\n";
        assert_eq!(
            Version::after_prefix(alsa, "Version: "),
            Some(version("1.2.11"))
        );
    }

    #[test]
    fn a_report_without_the_prefix_or_a_number_has_no_version() {
        assert_eq!(
            Version::after_prefix("bash: blender: command not found", "Blender "),
            None
        );
        assert_eq!(Version::after_prefix("Blender unknown\n", "Blender "), None);
        assert_eq!(Version::parse(""), None);
        assert_eq!(Version::parse("v1.2"), None);
    }

    #[test]
    fn compares_part_by_part_with_missing_parts_as_zero() {
        assert!(version("4.2") == version("4.2.0"));
        assert!(version("4.10") > version("4.9.9"));
        assert!(version("5.3.0") > version("4.2"));
        assert!(version("4.1.1") < version("4.2"));
        assert!(version("1.99.1") >= version("1.99.1"));
        assert!(version("1.99.0") < version("1.99.1"));
        assert!(version("2.11") <= version("2.43.0"));
        assert_eq!(version("2.45.1").to_string(), "2.45.1");
    }
}
