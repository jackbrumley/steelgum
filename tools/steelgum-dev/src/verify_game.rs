//! `cargo dev verify-game GAME [--json]`: check a game against this checkout.
//!
//! The steps live in `steelgum::verify_game`, shared with the
//! `steelgum_verify_game` MCP tool. This file parses arguments and prints.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use steelgum::job::JobControl;
use steelgum::verify_game::{GameVerification, Progress, StepResult, verify};

pub const USAGE: &str = "       cargo dev verify-game GAME_FOLDER [--json]";

#[derive(Debug, PartialEq)]
struct Options {
    game: PathBuf,
    json: bool,
}

fn parse(arguments: &[OsString]) -> Result<Options, String> {
    let mut game = None;
    let mut json = false;
    for argument in arguments {
        if argument == "--json" {
            json = true;
        } else if argument.to_string_lossy().starts_with('-') {
            return Err(format!("unknown option {}", argument.to_string_lossy()));
        } else if game.replace(PathBuf::from(argument)).is_some() {
            return Err("name one game folder".into());
        }
    }
    let game = game.ok_or("name the game folder to verify")?;
    Ok(Options { game, json })
}

/// Run the checks. Returns whether every step passed.
pub fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let options = parse(arguments).map_err(|error| format!("{error}\n{usage}"))?;
    let engine = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let control = JobControl::default();
    ctrlc::set_handler({
        let control = control.clone();
        move || control.cancel()
    })?;
    let json = options.json;
    let verification = verify(&options.game, &engine, &control, |progress| {
        // Progress goes to standard error so `--json` keeps standard output clean.
        match progress {
            Progress::Starting { index, total, name } => {
                eprintln!("==> [{index}/{total}] {name}");
            }
            Progress::Finished(step) => eprintln!("{}", line(step)),
        }
    })
    .map_err(|error| format!("could not open {}: {error}", options.game.display()))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&verification)?);
    } else {
        print_summary(&verification);
    }
    Ok(verification.passed)
}

fn line(step: &StepResult) -> String {
    format!(
        "{} {:<19} {} ({:.1}s)",
        if step.passed { "PASS" } else { "FAIL" },
        step.name,
        step.summary,
        step.seconds
    )
}

fn print_summary(verification: &GameVerification) {
    let report = &verification.compatibility;
    if !report.errors.is_empty() || !report.warnings.is_empty() {
        println!("\nCompatibility");
        for problem in &report.errors {
            println!("  error   {problem}");
        }
        for problem in &report.warnings {
            println!("  warning {problem}");
        }
    }
    for step in verification
        .steps
        .iter()
        .filter(|step| !step.output.is_empty())
    {
        println!("\nLast output of {}:\n{}", step.name, step.output);
    }
    println!(
        "\nVerified {} against Steelgum {} ({})",
        verification.game.display(),
        verification.engine.root.display(),
        verification.engine.describe()
    );
    for step in &verification.steps {
        println!("  {}", line(step));
    }
    let failed = verification
        .steps
        .iter()
        .filter(|step| !step.passed)
        .count();
    if verification.cancelled {
        println!("Cancelled.");
    } else if failed == 0 {
        println!("All {} steps passed.", verification.steps.len());
    } else {
        println!("{failed} of {} steps failed.", verification.steps.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_the_game_folder_and_json_flag() {
        assert_eq!(
            parse(&args(&["../game", "--json"])),
            Ok(Options {
                game: PathBuf::from("../game"),
                json: true
            })
        );
        assert_eq!(
            parse(&args(&["game"])),
            Ok(Options {
                game: PathBuf::from("game"),
                json: false
            })
        );
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["a", "b"])).is_err());
        assert!(parse(&args(&["game", "--fast"])).is_err());
    }
}
