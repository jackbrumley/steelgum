//! Locating dependencies with a fake search path and Settings paths, their
//! install guidance on each system, the launch check's states and the
//! README's setup section.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::launch::{Attention, LaunchCheck, Step};
use super::probe::find;
use super::*;

/// Writes an executable script without this process ever holding a writable
/// handle to it. Tests run in parallel threads, and a thread that forks to run
/// a program while another thread has a script open for writing passes that
/// handle to its child; running the script then fails with "text file busy"
/// (ETXTBSY) until the child execs. A separate `sh` writes the file instead.
#[cfg(unix)]
fn write_script(path: &Path, text: &str) {
    use std::io::Write as _;
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "write-script"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("a shell to write the script");
    writer
        .stdin
        .take()
        .expect("the shell's input")
        .write_all(text.as_bytes())
        .expect("the script text");
    assert!(
        writer.wait().expect("the shell to finish").success(),
        "writing {}",
        path.display()
    );
}

/// Windows never runs these scripts, so a plain write is enough.
#[cfg(not(unix))]
fn write_script(path: &Path, text: &str) {
    std::fs::write(path, text).expect("a script");
}

struct Machine {
    _root: tempfile::TempDir,
    root: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let root = tempfile::tempdir().expect("a temporary folder");
        let path = root.path().to_owned();
        Self {
            _root: root,
            root: path,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.root.join(name);
        std::fs::create_dir_all(&folder).expect("a folder");
        folder
    }

    /// A program in `folder` that prints `output` when asked its version.
    fn program(&self, folder: &str, name: &str, output: &str) -> PathBuf {
        let path = self.folder(folder).join(name);
        write_script(&path, &format!("#!/bin/sh\necho '{output}'\n"));
        path
    }

    fn context(&self, os: Os, search_path: &[PathBuf]) -> Context {
        let mut environment = Environment::empty(os);
        environment.root = self.folder("root");
        environment.search_path = Some(std::env::join_paths(search_path).expect("a search path"));
        environment.home = Some(self.root.join("home"));
        environment.cargo_home = Some(self.root.join("home").join(".cargo"));
        environment.program_files = Some(self.root.join("Program Files"));
        Context {
            environment,
            overrides: Overrides::new(),
            rust: RustPin::steelgum(),
        }
    }
}

fn blender() -> &'static Dependency {
    DependencyId::Blender.dependency()
}

#[test]
fn locate_prefers_settings_then_the_search_path_then_known_places() {
    let machine = Machine::new();
    let on_path = machine.program("bin", "blender", "Blender 4.1.0");
    let known = machine.program("home/.local/bin", "blender", "Blender 5.3.0");
    let chosen = machine.program("custom", "blender", "Blender 4.2.0");
    let mut context = machine.context(Os::Linux, &[machine.folder("bin")]);
    assert_eq!(find(blender(), &context), Ok(on_path.clone()));
    context.environment.search_path =
        Some(std::env::join_paths([machine.folder("empty")]).expect("a search path"));
    assert_eq!(find(blender(), &context), Ok(known));
    context
        .overrides
        .insert(DependencyId::Blender, chosen.clone());
    assert_eq!(find(blender(), &context), Ok(chosen));
    context
        .overrides
        .insert(DependencyId::Blender, machine.root.join("gone/blender"));
    assert!(matches!(
        find(blender(), &context),
        Err(Status::Broken { location: Some(Location::File(path)), .. }) if path.ends_with("gone/blender")
    ));
    context.overrides.clear();
    std::fs::remove_file(machine.root.join("home/.local/bin/blender")).expect("removed");
    assert_eq!(find(blender(), &context), Err(Status::Missing));
    assert!(on_path.is_file());
}

#[test]
fn windows_looks_for_exe_files_in_program_files() {
    let machine = Machine::new();
    let newest = machine.program(
        "Program Files/Blender Foundation/Blender 5.3",
        "blender.exe",
        "",
    );
    machine.program(
        "Program Files/Blender Foundation/Blender 4.2",
        "blender.exe",
        "",
    );
    let context = machine.context(Os::Windows, &[machine.folder("bin")]);
    // A file named for Linux on the search path does not count on Windows.
    machine.program("bin", "blender", "Blender 5.3.0");
    assert_eq!(find(blender(), &context), Ok(newest));
}

#[cfg(unix)]
#[test]
fn check_reads_versions_and_compares_them_with_the_minimum() {
    let machine = Machine::new();
    machine.program("old", "blender", "Blender 4.1.1");
    machine.program("new", "blender", "Read prefs\nBlender 5.3.0");
    machine.program("odd", "blender", "Blender unknown");
    let old = machine.context(Os::Linux, &[machine.folder("old")]);
    assert!(matches!(
        check(DependencyId::Blender, &old),
        Status::TooOld { found, minimum, .. }
            if found.to_string() == "4.1.1" && minimum.to_string() == "4.2"
    ));
    let new = machine.context(Os::Linux, &[machine.folder("new")]);
    assert!(matches!(
        check(DependencyId::Blender, &new),
        Status::Found { version, .. } if version == "5.3.0"
    ));
    let found = locate(DependencyId::Blender, &new).expect("Blender is found");
    assert!(found.path.ends_with("new/blender"));
    let odd = machine.context(Os::Linux, &[machine.folder("odd")]);
    assert!(matches!(
        check(DependencyId::Blender, &odd),
        Status::Broken { reason, .. } if reason.contains("Blender unknown")
    ));
}

#[cfg(unix)]
#[test]
fn sccache_counts_only_when_cargo_uses_it_as_the_rustc_wrapper() {
    let machine = Machine::new();
    machine.program("bin", "sccache", "sccache 0.21.0");
    machine.program("old", "sccache", "sccache 0.20.1");
    let context = machine.context(Os::Linux, &[machine.folder("bin")]);
    assert!(matches!(
        check(DependencyId::Sccache, &context),
        Status::Broken { reason, .. } if reason.contains("rustc-wrapper = \"sccache\"")
    ));
    let config = machine.folder("home/.cargo").join("config.toml");
    std::fs::write(&config, "[build]\nrustc-wrapper = \"/usr/bin/ccache\"\n").expect("a config");
    assert!(matches!(
        check(DependencyId::Sccache, &context),
        Status::Broken { reason, .. } if reason.contains("ccache")
    ));
    let wrapper = machine.root.join("home/.cargo/bin/sccache");
    std::fs::write(
        &config,
        format!("[build]\nrustc-wrapper = \"{}\"\n", wrapper.display()),
    )
    .expect("a config");
    assert!(matches!(
        check(DependencyId::Sccache, &context),
        Status::Found { version, .. } if version == "0.21.0"
    ));
    let old = machine.context(Os::Linux, &[machine.folder("old")]);
    assert!(matches!(
        check(DependencyId::Sccache, &old),
        Status::TooOld { minimum, .. } if minimum.to_string() == "0.21.0"
    ));
}

#[test]
fn sccache_is_reported_only_for_source_builds() {
    let none = BTreeSet::new();
    let missing = report(&[(DependencyId::Sccache, Status::Missing)]);
    assert!(missing.ready(), "sccache is never required");
    let installed = Attention {
        features: &[Feature::OpenProjects],
        dismissed: &none,
    };
    let source = Attention {
        features: &[Feature::OpenProjects, Feature::SourceBuilds],
        dismissed: &none,
    };
    let mut check = LaunchCheck::default();
    check.start();
    check.finished(missing.clone(), installed);
    assert!(!check.is_open());
    let mut check = LaunchCheck::default();
    check.start();
    check.finished(missing.clone(), source);
    assert!(check.is_open());
    let entry = missing.entry(DependencyId::Sccache).expect("sccache");
    assert_eq!(entry.category, Category::DevelopmentSpeed);
    assert!(entry.need().starts_with("Recommended, to compile Steelgum"));
    let linux = DependencyId::Sccache
        .dependency()
        .guidance_for(Os::Linux)
        .expect("Linux steps")
        .text(&RustPin::steelgum());
    assert!(linux.contains("cargo install sccache --locked"), "{linux}");
    assert!(linux.contains("~/.config/sccache/config"), "{linux}");
    assert!(linux.contains("rustc-wrapper = \"sccache\""), "{linux}");
    assert!(
        linux.contains("https://github.com/mozilla/sccache/releases"),
        "{linux}"
    );
}

#[cfg(unix)]
#[test]
fn a_tool_that_fails_is_broken_with_its_message() {
    let machine = Machine::new();
    let path = machine.folder("bin").join("git");
    write_script(&path, "#!/bin/sh\necho 'fatal: bad install' >&2\nexit 3\n");
    let context = machine.context(Os::Linux, &[machine.folder("bin")]);
    assert!(matches!(
        check(DependencyId::Git, &context),
        Status::Broken { reason, .. } if reason.contains("fatal: bad install")
    ));
}

#[test]
fn pkg_config_files_come_from_pkg_config_path() {
    let machine = Machine::new();
    let file = machine.folder("pc").join("alsa.pc");
    std::fs::write(&file, "prefix=/usr\nName: alsa\nVersion: 1.2.11\n").expect("a file");
    let mut context = machine.context(Os::Linux, &[]);
    context.environment.pkg_config_path =
        Some(std::env::join_paths([machine.folder("pc")]).expect("a search path"));
    assert!(matches!(
        check(DependencyId::Alsa, &context),
        Status::Found { version, location: Location::File(path) } if version == "1.2.11" && path == file
    ));
}

#[test]
fn the_renderer_result_decides_the_gpu_driver() {
    let machine = Machine::new();
    let context = machine.context(Os::Linux, &[]);
    let gpu = |renderer: &RendererProbe| {
        check_all(&context, renderer)
            .entry(DependencyId::GpuDriver)
            .expect("the GPU driver applies to Linux")
            .status
            .clone()
    };
    assert!(matches!(
        gpu(&RendererProbe::Failed { reason: "no adapter".to_owned() }),
        Status::Broken { reason, location: None } if reason == "no adapter"
    ));
    assert_eq!(
        gpu(&RendererProbe::Started {
            adapter: "AMD Radeon RX 7800 XT (RADV NAVI32)".to_owned(),
            driver: "radv Mesa 25.2".to_owned(),
            software: false,
        }),
        Status::Found {
            version: "radv Mesa 25.2".to_owned(),
            location: Location::Adapter("AMD Radeon RX 7800 XT (RADV NAVI32)".to_owned()),
        }
    );
    // Locating it as a program for a feature is a mistake, and says so.
    assert!(locate(DependencyId::GpuDriver, &context).is_err());
}

#[test]
fn guidance_gives_each_system_its_own_commands() {
    let rust = RustPin::steelgum();
    let linux = DependencyId::Blender
        .dependency()
        .guidance_for(Os::Linux)
        .expect("Linux steps")
        .text(&rust);
    assert!(linux.starts_with("To install it on Linux:\n"));
    assert!(linux.contains("snap: sudo snap install blender --classic"));
    assert!(linux.contains("Flatpak: flatpak install flathub org.blender.Blender"));
    assert!(linux.contains("https://www.blender.org/download/"));
    assert!(!linux.contains("winget"));
    let windows = DependencyId::Blender
        .dependency()
        .guidance_for(Os::Windows)
        .expect("Windows steps")
        .text(&rust);
    assert!(windows.contains("winget: winget install --id BlenderFoundation.Blender -e"));
    assert!(!windows.contains("apt"));
    let cargo = DependencyId::Cargo
        .dependency()
        .guidance_for(Os::Linux)
        .expect("Linux steps")
        .text(&rust);
    assert!(cargo.contains(&format!("rustup toolchain install {}", rust.channel())));
    assert!(
        DependencyId::Alsa
            .dependency()
            .guidance_for(Os::Windows)
            .is_none()
    );
}

#[test]
fn point_of_use_errors_name_the_dependency_and_the_setup_page() {
    let error = needs_setup(
        DependencyId::Cargo,
        std::io::Error::new(std::io::ErrorKind::NotFound, "No such file or directory"),
    );
    let text = crate::error_chain::ErrorChain(&error).to_string();
    assert!(
        text.starts_with(
            "Rust toolchain (Cargo) could not be found. Steelgum needs it to build and play games."
        ),
        "{text}"
    );
    assert!(text.contains("rustup toolchain install"), "{text}");
    assert!(text.contains("Settings → Setup"), "{text}");
    assert!(text.ends_with("No such file or directory"), "{text}");
    let machine = Machine::new();
    let context = machine.context(Os::Linux, &[]);
    let missing = locate(DependencyId::Blender, &context).expect_err("Blender is missing");
    assert!(
        missing
            .to_string()
            .starts_with("Blender not found. Steelgum needs it to run asset recipes."),
        "{missing}"
    );
}

fn report(statuses: &[(DependencyId, Status)]) -> Report {
    let machine = Machine::new();
    let context = machine.context(Os::Linux, &[]);
    let entries = statuses
        .iter()
        .map(|(id, status)| Entry::new(id.dependency(), status.clone(), &context))
        .collect();
    Report::new(Os::Linux, RustPin::steelgum(), entries)
}

fn found() -> Status {
    Status::Found {
        version: "1".to_owned(),
        location: Location::File(PathBuf::from("/usr/bin/tool")),
    }
}

#[test]
fn launch_check_shows_problems_the_project_needs() {
    let none = BTreeSet::new();
    let editing = Attention {
        features: &[Feature::OpenProjects, Feature::Rendering],
        dismissed: &none,
    };
    let all_found = report(&[
        (DependencyId::Git, found()),
        (DependencyId::Blender, Status::Missing),
    ]);
    let mut check = LaunchCheck::default();
    assert_eq!(check.start(), Step::Check);
    assert_eq!(check.start(), Step::Wait);
    assert!(check.is_checking());
    // Blender is optional and this project runs no recipes.
    check.finished(all_found.clone(), editing);
    assert!(!check.is_open());
    assert!(check.problems(editing).is_empty());

    let recipes = Attention {
        features: &[Feature::OpenProjects, Feature::Recipes],
        dismissed: &none,
    };
    let mut check = LaunchCheck::default();
    check.start();
    check.finished(all_found.clone(), recipes);
    assert!(check.is_open());
    let listed: Vec<_> = check
        .problems(recipes)
        .iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(listed, [DependencyId::Blender]);

    // Dismissing the last problem closes the window, and the dismissal
    // keeps it closed at the next launch.
    let dismissed = BTreeSet::from([DependencyId::Blender]);
    let quiet = Attention {
        features: recipes.features,
        dismissed: &dismissed,
    };
    check.dismissed(quiet);
    assert!(!check.is_open());
    let mut next_launch = LaunchCheck::default();
    next_launch.start();
    next_launch.finished(all_found, quiet);
    assert!(!next_launch.is_open());
}

#[test]
fn required_problems_cannot_be_dismissed() {
    let dismissed = BTreeSet::from([DependencyId::Git]);
    let attention = Attention {
        features: &[],
        dismissed: &dismissed,
    };
    let broken = report(&[(DependencyId::Git, Status::Missing)]);
    assert!(!broken.ready());
    let mut check = LaunchCheck::default();
    check.start();
    check.finished(broken, attention);
    assert!(check.is_open());
    check.dismissed(attention);
    assert!(check.is_open());
    assert_eq!(check.problems(attention).len(), 1);
}

#[test]
fn check_again_keeps_an_open_window_open_and_a_closed_one_closed() {
    let none = BTreeSet::new();
    let attention = Attention {
        features: &[],
        dismissed: &none,
    };
    let fixed = report(&[(DependencyId::Git, found())]);
    let mut check = LaunchCheck::default();
    assert_eq!(check.open(), Step::Check);
    check.finished(fixed.clone(), attention);
    assert!(check.is_open(), "the person asked to see it");
    assert_eq!(check.check_again(), Step::Check);
    assert_eq!(check.check_again(), Step::Wait);
    assert!(check.report().is_some(), "the last result stays readable");
    check.finished(fixed.clone(), attention);
    assert!(check.is_open());
    check.close();
    assert_eq!(check.check_again(), Step::Check);
    check.finished(fixed, attention);
    assert!(!check.is_open());
    assert_eq!(check.label(), "checked");
    // A check that could not run keeps the last result.
    assert_eq!(check.check_again(), Step::Check);
    check.failed();
    assert_eq!(check.label(), "checked");
    assert!(check.report().is_some());
    let mut fresh = LaunchCheck::default();
    fresh.start();
    fresh.failed();
    assert_eq!(fresh.label(), "not_started");
    assert_eq!(fresh.start(), Step::Check);
}

#[test]
fn report_text_and_json_describe_each_problem() {
    let report = report(&[
        (DependencyId::Git, found()),
        (DependencyId::Blender, Status::Missing),
    ]);
    let text = report.text();
    assert!(
        text.contains("[ok]      Git: found 1 at /usr/bin/tool"),
        "{text}"
    );
    assert!(text.contains("[problem] Blender: not found"), "{text}");
    assert!(text.contains("Optional, to run asset recipes."), "{text}");
    assert!(text.contains("Minimum version 4.2."), "{text}");
    assert!(
        text.contains("sudo snap install blender --classic"),
        "{text}"
    );
    let json = serde_json::to_value(&report).expect("a JSON report");
    assert_eq!(json["ready"], true);
    assert_eq!(json["dependencies"][1]["id"], "blender");
    assert_eq!(json["dependencies"][1]["status"], "missing");
    assert_eq!(json["dependencies"][1]["minimum_version"], "4.2");
    assert_eq!(json["dependencies"][0]["path"], "/usr/bin/tool");
    assert!(json["dependencies"][1]["install"]["commands"][0]["command"].is_string());
}

#[test]
fn readme_setup_section_matches_the_registry() {
    let readme_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(&readme_path).expect("README.md");
    let start =
        "<!-- setup-table: generated from crates/steelgum/src/dependencies/registry.rs -->\n";
    let end = "<!-- end setup-table -->";
    let begin = readme
        .find(start)
        .expect("README.md marks the setup section")
        + start.len();
    let finish = readme[begin..]
        .find(end)
        .expect("README.md ends the setup section")
        + begin;
    let expected = readme_section();
    assert!(
        readme[begin..finish] == expected,
        "README.md's setup section is out of date. Replace the text between the markers with:\n\n{expected}"
    );
}
