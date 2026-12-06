//! The registry: every external dependency, what it is for, the minimum
//! version and why, where it is found and how to install it.

use serde::Serialize;

use super::guidance::{Download, Guidance, InstallCommand, Os};
use super::locate::{Base, KnownPath};
use super::{DependencyId, RustPin, Version};

/// Whether Steelgum works at all without a dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    /// The editor cannot do its basic work without it.
    Required,
    /// Only the features that name it need it.
    Optional,
    /// Not needed, but every use of the features that name it should have
    /// it; the launch check reports it for them like an optional one.
    Recommended,
}

impl Requirement {
    pub fn label(self) -> &'static str {
        match self {
            Self::Required => "Required",
            Self::Optional => "Optional",
            Self::Recommended => "Recommended",
        }
    }
}

/// What kind of help a dependency gives, for grouping in reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Projects,
    Rendering,
    GameBuilds,
    Assets,
    DevelopmentSpeed,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Self::Projects => "Projects",
            Self::Rendering => "Rendering",
            Self::GameBuilds => "Game builds",
            Self::Assets => "Assets",
            Self::DevelopmentSpeed => "Development speed",
        }
    }
}

/// A Steelgum feature that relies on an external dependency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// Opening a project, which is a Git repository, and its Changes.
    OpenProjects,
    /// The editor viewport, game windows and isolated renders.
    Rendering,
    /// Building and playing a game with its runner.
    BuildAndPlay,
    /// Building a game that plays sound on Linux.
    GameAudio,
    /// Running asset recipes, the scripts that generate models.
    Recipes,
    /// Compiling Steelgum itself from a source checkout.
    SourceBuilds,
    /// Raising a game repository's ledger in a project upgrade.
    GameLedger,
}

impl Feature {
    /// What the feature does, to finish "Steelgum needs it to ...".
    pub fn purpose(self) -> &'static str {
        match self {
            Self::OpenProjects => "open projects, which are Git repositories",
            Self::Rendering => "draw the viewport, game windows and renders",
            Self::BuildAndPlay => "build and play games",
            Self::GameAudio => "build games that play sound",
            Self::Recipes => "run asset recipes",
            Self::SourceBuilds => {
                "compile Steelgum from source quickly, sharing one cache across worktrees"
            }
            Self::GameLedger => "upgrade the game ledger of a project that has one",
        }
    }
}

/// The oldest version Steelgum accepts.
#[derive(Clone, Copy, Debug)]
pub enum Minimum {
    /// Any version works.
    Any,
    /// This version or newer.
    Version(&'static str),
    /// The Rust version the project's `rust-toolchain.toml` pins.
    RustPin,
}

impl Minimum {
    /// The minimum for a project that pins `rust`, or `None` for any.
    pub fn resolve(self, rust: &RustPin) -> Option<Version> {
        match self {
            Self::Any => None,
            Self::Version(text) => Version::parse(text),
            Self::RustPin => rust.version(),
        }
    }
}

/// How Steelgum finds a dependency and reads its version.
#[derive(Clone, Copy, Debug)]
pub enum Probe {
    /// A program, run with `version_arguments`. Its version follows
    /// `version_prefix` at the start of a line of its output.
    Executable {
        program: &'static str,
        version_arguments: &'static [&'static str],
        version_prefix: &'static str,
        /// Ask rustup for the pinned toolchain, so the version read is the
        /// one a game build would use.
        pinned_rust: bool,
        /// What else must hold for the program to be in use.
        in_use: InUse,
        known: &'static [(Os, KnownPath)],
    },
    /// A library's pkg-config file, found on `PKG_CONFIG_PATH` and then in
    /// the system's pkg-config folders. Its `Version:` line is the version.
    PkgConfig {
        file: &'static str,
        known: &'static [(Os, KnownPath)],
    },
    /// A GPU renderer, which only its own start-up can check.
    Renderer,
}

/// What, besides being installed, a program needs to do its job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InUse {
    /// Nothing: features run it directly.
    Always,
    /// Cargo runs it as `build.rustc-wrapper`, set in the user's Cargo
    /// config or by `RUSTC_WRAPPER`.
    RustcWrapper,
}

/// One external dependency.
#[derive(Debug)]
pub struct Dependency {
    pub id: DependencyId,
    pub name: &'static str,
    pub requirement: Requirement,
    pub category: Category,
    pub features: &'static [Feature],
    pub minimum: Minimum,
    /// Why the minimum is what it is.
    pub minimum_reason: &'static str,
    pub probe: Probe,
    /// The install steps for each system it applies to. A dependency
    /// applies only to the systems listed here.
    pub guidance: &'static [Guidance],
}

impl Dependency {
    pub fn applies_to(&self, os: Os) -> bool {
        self.guidance_for(os).is_some()
    }

    pub fn guidance_for(&self, os: Os) -> Option<&'static Guidance> {
        self.guidance.iter().find(|guidance| guidance.os == os)
    }

    /// What it is for, to finish "Steelgum needs it to ...".
    pub fn purpose(&self) -> String {
        let purposes: Vec<&str> = self
            .features
            .iter()
            .map(|feature| feature.purpose())
            .collect();
        purposes.join(" and ")
    }

    /// Whether a project that uses `features` needs this dependency.
    pub fn needed_by(&self, features: &[Feature]) -> bool {
        self.requirement == Requirement::Required
            || self
                .features
                .iter()
                .any(|feature| features.contains(feature))
    }
}

/// The registry entry for `id`.
pub(super) fn entry(id: DependencyId) -> &'static Dependency {
    match id {
        DependencyId::Git => &REGISTRY[0],
        DependencyId::GpuDriver => &REGISTRY[1],
        DependencyId::Rustup => &REGISTRY[2],
        DependencyId::Cargo => &REGISTRY[3],
        DependencyId::Alsa => &REGISTRY[4],
        DependencyId::Blender => &REGISTRY[5],
        DependencyId::Sccache => &REGISTRY[6],
        DependencyId::Python => &REGISTRY[7],
    }
}

const fn command(with: &'static str, command: &'static str) -> InstallCommand {
    InstallCommand { with, command }
}

const fn download(label: &'static str, url: &'static str) -> Download {
    Download { label, url }
}

const APT: &str = "apt (Debian, Ubuntu)";
const DNF: &str = "dnf (Fedora)";
const PACMAN: &str = "pacman (Arch)";
const WINGET: &str = "winget";
/// Python's program name: Windows installers name it `python`, and its
/// `python3` is often only a shortcut to the Microsoft Store.
#[cfg(windows)]
const PYTHON_PROGRAM: &str = "python";
#[cfg(not(windows))]
const PYTHON_PROGRAM: &str = "python3";
const NEW_TERMINAL: &str = "Restart Steelgum afterwards so it sees the new PATH.";

/// Every dependency, in the order reports list them.
pub static REGISTRY: [Dependency; 8] = [
    Dependency {
        id: DependencyId::Git,
        name: "Git",
        requirement: Requirement::Required,
        category: Category::Projects,
        features: &[Feature::OpenProjects],
        minimum: Minimum::Version("2.11"),
        minimum_reason: "The Changes panel reads `git status --porcelain=v1`, which Git 2.11 introduced.",
        probe: Probe::Executable {
            program: "git",
            version_arguments: &["--version"],
            version_prefix: "git version ",
            pinned_rust: false,
            in_use: InUse::Always,
            known: &[
                (Os::Linux, KnownPath::at(Base::Root, "usr/bin/git")),
                (Os::Linux, KnownPath::at(Base::Root, "usr/local/bin/git")),
                (
                    Os::Windows,
                    KnownPath::at(Base::ProgramFiles, "Git/cmd/git.exe"),
                ),
                (
                    Os::Windows,
                    KnownPath::at(Base::LocalAppData, "Programs/Git/cmd/git.exe"),
                ),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command(APT, "sudo apt install git"),
                    command(DNF, "sudo dnf install git"),
                    command(PACMAN, "sudo pacman -S git"),
                ],
                downloads: &[download(
                    "Git for Linux",
                    "https://git-scm.com/downloads/linux",
                )],
                note: None,
            },
            Guidance {
                os: Os::Windows,
                commands: &[command(
                    WINGET,
                    "winget install --id Git.Git -e --source winget",
                )],
                downloads: &[download(
                    "Git for Windows",
                    "https://git-scm.com/downloads/win",
                )],
                note: Some(NEW_TERMINAL),
            },
        ],
    },
    Dependency {
        id: DependencyId::GpuDriver,
        name: "GPU driver",
        requirement: Requirement::Required,
        category: Category::Rendering,
        features: &[Feature::Rendering],
        minimum: Minimum::Any,
        minimum_reason: "Any driver works if a renderer starts with it: Vulkan on Linux, Direct3D 12 or Vulkan on Windows.",
        probe: Probe::Renderer,
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command(APT, "sudo apt install mesa-vulkan-drivers vulkan-tools"),
                    command(DNF, "sudo dnf install mesa-vulkan-drivers vulkan-tools"),
                    command(
                        PACMAN,
                        "sudo pacman -S vulkan-icd-loader vulkan-tools vulkan-radeon vulkan-intel",
                    ),
                ],
                downloads: &[download(
                    "NVIDIA drivers",
                    "https://www.nvidia.com/en-us/drivers/",
                )],
                note: Some(
                    "NVIDIA cards need NVIDIA's own driver instead of Mesa. Run `vulkaninfo --summary` to see whether Vulkan works.",
                ),
            },
            Guidance {
                os: Os::Windows,
                commands: &[],
                downloads: &[
                    download(
                        "AMD drivers",
                        "https://www.amd.com/en/support/download/drivers.html",
                    ),
                    download(
                        "Intel drivers",
                        "https://www.intel.com/content/www/us/en/download-center/home.html",
                    ),
                    download("NVIDIA drivers", "https://www.nvidia.com/en-us/drivers/"),
                ],
                note: Some("Install the current driver from your GPU's maker."),
            },
        ],
    },
    Dependency {
        id: DependencyId::Rustup,
        name: "rustup",
        requirement: Requirement::Optional,
        category: Category::GameBuilds,
        features: &[Feature::BuildAndPlay],
        minimum: Minimum::Any,
        minimum_reason: "Any rustup installs the toolchain a project's rust-toolchain.toml pins.",
        probe: Probe::Executable {
            program: "rustup",
            version_arguments: &["--version"],
            version_prefix: "rustup ",
            pinned_rust: false,
            in_use: InUse::Always,
            known: &[
                (Os::Linux, KnownPath::at(Base::CargoHome, "bin/rustup")),
                (
                    Os::Windows,
                    KnownPath::at(Base::CargoHome, "bin/rustup.exe"),
                ),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command(
                        "rustup installer",
                        "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh",
                    ),
                    command(APT, "sudo apt install rustup build-essential"),
                    command(DNF, "sudo dnf install rustup gcc && rustup-init"),
                    command(PACMAN, "sudo pacman -S rustup base-devel"),
                ],
                downloads: &[download("rustup", "https://rustup.rs/")],
                note: Some(
                    "Game builds also need a C linker: build-essential, gcc or base-devel above.",
                ),
            },
            Guidance {
                os: Os::Windows,
                commands: &[
                    command(WINGET, "winget install --id Rustlang.Rustup -e"),
                    command(
                        "winget (the C++ build tools Rust links with)",
                        "winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override \"--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended\"",
                    ),
                ],
                downloads: &[download("rustup", "https://rustup.rs/")],
                note: Some(NEW_TERMINAL),
            },
        ],
    },
    Dependency {
        id: DependencyId::Cargo,
        name: "Rust toolchain (Cargo)",
        requirement: Requirement::Optional,
        category: Category::GameBuilds,
        features: &[Feature::BuildAndPlay],
        minimum: Minimum::RustPin,
        minimum_reason: "Games build with the Rust version their rust-toolchain.toml pins, which Steelgum's own pin matches.",
        probe: Probe::Executable {
            program: "cargo",
            version_arguments: &["--version"],
            version_prefix: "cargo ",
            pinned_rust: true,
            in_use: InUse::Always,
            known: &[
                (Os::Linux, KnownPath::at(Base::CargoHome, "bin/cargo")),
                (Os::Windows, KnownPath::at(Base::CargoHome, "bin/cargo.exe")),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[command("rustup", "rustup toolchain install {rust_channel}")],
                downloads: &[download("rustup", "https://rustup.rs/")],
                note: Some("Install rustup first if the command is missing."),
            },
            Guidance {
                os: Os::Windows,
                commands: &[command("rustup", "rustup toolchain install {rust_channel}")],
                downloads: &[download("rustup", "https://rustup.rs/")],
                note: Some("Install rustup first if the command is missing."),
            },
        ],
    },
    Dependency {
        id: DependencyId::Alsa,
        name: "ALSA development files",
        requirement: Requirement::Optional,
        category: Category::GameBuilds,
        features: &[Feature::GameAudio],
        minimum: Minimum::Any,
        minimum_reason: "Games link to the system's ALSA library for sound; any version links.",
        probe: Probe::PkgConfig {
            file: "alsa.pc",
            known: &[
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/lib/x86_64-linux-gnu/pkgconfig/alsa.pc"),
                ),
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/lib64/pkgconfig/alsa.pc"),
                ),
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/lib/pkgconfig/alsa.pc"),
                ),
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/share/pkgconfig/alsa.pc"),
                ),
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/local/lib/pkgconfig/alsa.pc"),
                ),
            ],
        },
        guidance: &[Guidance {
            os: Os::Linux,
            commands: &[
                command(APT, "sudo apt install libasound2-dev"),
                command(DNF, "sudo dnf install alsa-lib-devel"),
                command(PACMAN, "sudo pacman -S alsa-lib"),
            ],
            downloads: &[download(
                "ALSA",
                "https://www.alsa-project.org/wiki/Download",
            )],
            note: None,
        }],
    },
    Dependency {
        id: DependencyId::Blender,
        name: "Blender",
        requirement: Requirement::Optional,
        category: Category::Assets,
        features: &[Feature::Recipes],
        minimum: Minimum::Version("4.2"),
        minimum_reason: "The recipe step scripts use the Principled BSDF and node group interfaces of Blender 4.0 and the mesh normals without Auto Smooth of 4.1; 4.2 is the first LTS release with all of them. They are tested with Blender 5.3.",
        probe: Probe::Executable {
            program: "blender",
            version_arguments: &["--version"],
            version_prefix: "Blender ",
            pinned_rust: false,
            in_use: InUse::Always,
            known: &[
                (Os::Linux, KnownPath::at(Base::Home, ".local/bin/blender")),
                (Os::Linux, KnownPath::at(Base::Root, "snap/bin/blender")),
                (
                    Os::Linux,
                    KnownPath::at(
                        Base::Root,
                        "var/lib/flatpak/exports/bin/org.blender.Blender",
                    ),
                ),
                (
                    Os::Linux,
                    KnownPath::at(
                        Base::Home,
                        ".local/share/flatpak/exports/bin/org.blender.Blender",
                    ),
                ),
                (
                    Os::Linux,
                    KnownPath::newest(Base::Root, "opt", "blender", "blender"),
                ),
                (
                    Os::Windows,
                    KnownPath::newest(
                        Base::ProgramFiles,
                        "Blender Foundation",
                        "Blender",
                        "blender.exe",
                    ),
                ),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command("snap", "sudo snap install blender --classic"),
                    command("Flatpak", "flatpak install flathub org.blender.Blender"),
                    command(APT, "sudo apt install blender"),
                    command(DNF, "sudo dnf install blender"),
                    command(PACMAN, "sudo pacman -S blender"),
                ],
                downloads: &[download("Blender", "https://www.blender.org/download/")],
                note: Some(
                    "Distribution packages can be older than 4.2. If yours is, use snap, Flatpak or the download.",
                ),
            },
            Guidance {
                os: Os::Windows,
                commands: &[command(
                    WINGET,
                    "winget install --id BlenderFoundation.Blender -e",
                )],
                downloads: &[download("Blender", "https://www.blender.org/download/")],
                note: None,
            },
        ],
    },
    Dependency {
        id: DependencyId::Sccache,
        name: "sccache",
        requirement: Requirement::Recommended,
        category: Category::DevelopmentSpeed,
        features: &[Feature::SourceBuilds],
        minimum: Minimum::Version("0.21.0"),
        minimum_reason: "Steelgum's development machines share one compile cache through sccache 0.21.0; older releases are untested with the pinned Rust toolchain.",
        probe: Probe::Executable {
            program: "sccache",
            version_arguments: &["--version"],
            version_prefix: "sccache ",
            pinned_rust: false,
            in_use: InUse::RustcWrapper,
            known: &[
                (Os::Linux, KnownPath::at(Base::CargoHome, "bin/sccache")),
                (
                    Os::Windows,
                    KnownPath::at(Base::CargoHome, "bin/sccache.exe"),
                ),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command("cargo", "cargo install sccache --locked"),
                    command(
                        "cache folder and size (30 GiB)",
                        "mkdir -p ~/.config/sccache && printf '[cache.disk]\\ndir = \"%s/.cache/sccache\"\\nsize = 32212254720\\n' \"$HOME\" > ~/.config/sccache/config",
                    ),
                    command(
                        "make Cargo use it",
                        "printf '\\n[build]\\nrustc-wrapper = \"sccache\"\\n' >> ~/.cargo/config.toml",
                    ),
                ],
                downloads: &[download(
                    "sccache prebuilt releases",
                    "https://github.com/mozilla/sccache/releases",
                )],
                note: Some(
                    "Installed editors do not need it. Run `sccache --show-stats` during a build: cache hits should rise.",
                ),
            },
            Guidance {
                os: Os::Windows,
                commands: &[
                    command("cargo", "cargo install sccache --locked"),
                    command("cache size (30 GiB)", "setx SCCACHE_CACHE_SIZE 30G"),
                    command(
                        "make Cargo use it (PowerShell)",
                        "Add-Content \"$env:USERPROFILE\\.cargo\\config.toml\" \"`n[build]`nrustc-wrapper = `\"sccache`\"\"",
                    ),
                ],
                downloads: &[download(
                    "sccache prebuilt releases",
                    "https://github.com/mozilla/sccache/releases",
                )],
                note: Some(
                    "Installed editors do not need it. Run `sccache --show-stats` during a build: cache hits should rise.",
                ),
            },
        ],
    },
    Dependency {
        id: DependencyId::Python,
        name: "Python 3",
        requirement: Requirement::Optional,
        category: Category::Projects,
        features: &[Feature::GameLedger],
        minimum: Minimum::Version("3.8"),
        minimum_reason: "The game ledger's versions module (`scripts/game_ledger_versions.py`), which a project upgrade runs, uses assignment expressions and positional-only parameters from Python 3.8.",
        probe: Probe::Executable {
            program: PYTHON_PROGRAM,
            version_arguments: &["--version"],
            version_prefix: "Python ",
            pinned_rust: false,
            in_use: InUse::Always,
            known: &[
                (Os::Linux, KnownPath::at(Base::Root, "usr/bin/python3")),
                (
                    Os::Linux,
                    KnownPath::at(Base::Root, "usr/local/bin/python3"),
                ),
                (
                    Os::Windows,
                    KnownPath::newest(
                        Base::LocalAppData,
                        "Programs/Python",
                        "Python3",
                        "python.exe",
                    ),
                ),
            ],
        },
        guidance: &[
            Guidance {
                os: Os::Linux,
                commands: &[
                    command(APT, "sudo apt install python3"),
                    command(DNF, "sudo dnf install python3"),
                    command(PACMAN, "sudo pacman -S python"),
                ],
                downloads: &[download("Python", "https://www.python.org/downloads/")],
                note: None,
            },
            Guidance {
                os: Os::Windows,
                commands: &[command(WINGET, "winget install --id Python.Python.3.12 -e")],
                downloads: &[download(
                    "Python",
                    "https://www.python.org/downloads/windows/",
                )],
                note: Some(NEW_TERMINAL),
            },
        ],
    },
];

#[cfg(test)]
mod tests;
