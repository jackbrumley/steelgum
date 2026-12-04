//! The Rust toolchain a project pins in `rust-toolchain.toml`, which is
//! the Cargo version a game build needs.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::Version;

/// Steelgum's own pin, which games built against this checkout share. A
/// test keeps it equal to the channel in the repository's
/// `rust-toolchain.toml`.
const STEELGUM_CHANNEL: &str = "1.99.1";
const TOOLCHAIN_FILE: &str = "rust-toolchain.toml";

#[derive(Debug, Error)]
pub enum ToolchainError {
    #[error("could not read {}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("{} has no `channel = \"...\"` line", path.display())]
    NoChannel { path: PathBuf },
}

/// The toolchain channel a project builds with, such as `1.99.1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustPin {
    channel: String,
}

impl RustPin {
    /// The channel in Steelgum's own `rust-toolchain.toml`.
    pub fn steelgum() -> Self {
        Self {
            channel: STEELGUM_CHANNEL.to_owned(),
        }
    }

    /// The channel `folder/rust-toolchain.toml` pins, or Steelgum's own when
    /// the folder has no such file.
    pub fn for_folder(folder: &Path) -> Result<Self, ToolchainError> {
        let path = folder.join(TOOLCHAIN_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Self::steelgum()),
            Err(source) => return Err(ToolchainError::Read { path, source }),
        };
        channel(&text)
            .map(|channel| Self { channel })
            .ok_or(ToolchainError::NoChannel { path })
    }

    /// The channel as `rustup toolchain install` takes it.
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// The minimum Cargo version, when the channel is a version number
    /// rather than a name such as `stable`.
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.channel)
    }
}

/// The `channel` value of a `rust-toolchain.toml`.
fn channel(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "channel").then(|| value.trim().trim_matches('"').to_owned())
        })
        .filter(|channel| !channel.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steelgum_pins_the_repository_toolchain() {
        let file = include_str!("../../../../rust-toolchain.toml");
        let pin = channel(file).expect("Steelgum's rust-toolchain.toml names a channel");
        assert!(Version::parse(&pin).is_some(), "{pin} is a version number");
        assert_eq!(
            STEELGUM_CHANNEL, pin,
            "update STEELGUM_CHANNEL with the toolchain"
        );
    }

    #[test]
    fn reads_a_projects_pin_and_uses_steelgums_without_a_file() -> Result<(), ToolchainError> {
        let folder = tempfile::tempdir().expect("a temporary folder");
        assert_eq!(RustPin::for_folder(folder.path())?, RustPin::steelgum());
        let file = folder.path().join(TOOLCHAIN_FILE);
        std::fs::write(
            &file,
            "# pinned\n[toolchain]\nchannel = \"1.98.0\"\ncomponents = [\"clippy\"]\n",
        )
        .expect("a toolchain file");
        let pin = RustPin::for_folder(folder.path())?;
        assert_eq!(pin.channel(), "1.98.0");
        assert_eq!(pin.version(), Version::parse("1.98"));
        std::fs::write(&file, "[toolchain]\nchannel = \"stable\"\n").expect("a toolchain file");
        assert_eq!(RustPin::for_folder(folder.path())?.version(), None);
        std::fs::write(&file, "[toolchain]\n").expect("a toolchain file");
        assert!(matches!(
            RustPin::for_folder(folder.path()),
            Err(ToolchainError::NoChannel { .. })
        ));
        Ok(())
    }
}
