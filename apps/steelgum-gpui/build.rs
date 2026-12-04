use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    record_git_commit();

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        // Recheck the link when switching between system libraries and an override.
        println!("cargo:rerun-if-env-changed=LIBRARY_PATH");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        // The GPUI dialog backend imports TaskDialogIndirect from Common Controls v6.
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    }
}

/// Record the Git commit being built, which the MCP server's `steelgum_server`
/// tool reports. The script reruns when HEAD or the branch it names moves.
fn record_git_commit() {
    let Some(commit) = git(&["rev-parse", "HEAD"]) else {
        println!("cargo:warning=Not a Git checkout, so this build reports no commit");
        return;
    };
    println!("cargo:rustc-env=STEELGUM_GIT_COMMIT={commit}");
    let mut watched = vec![git_path("HEAD"), git_path("packed-refs")];
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        // A packed branch has no file of its own; its folder changes when one appears.
        watched.push(git_path(&branch).and_then(|reference| {
            if reference.exists() {
                Some(reference)
            } else {
                reference.parent().map(Path::to_owned)
            }
        }));
    }
    for path in watched.into_iter().flatten().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

fn git_path(name: &str) -> Option<PathBuf> {
    git(&["rev-parse", "--path-format=absolute", "--git-path", name]).map(PathBuf::from)
}

fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_owned())
}
