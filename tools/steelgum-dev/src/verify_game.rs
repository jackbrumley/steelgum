//! `cargo dev verify-game GAME [--json] [--verbose] [--only STEPS] [--skip STEPS]`:
//! check a game against this checkout.
//!
//! The steps live in `steelgum::verify_game`, shared with the
//! `steelgum_verify_game` MCP tool. This file parses arguments and prints.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use steelgum::job::JobControl;
use steelgum::verify_game::{
    GameVerification, Options as VerifyOptions, Progress, STEPS, StepResult, select_steps, verify,
};
use steelgum_platform::error_chain::ErrorChain;

pub const USAGE: &str = "       cargo dev verify-game GAME_FOLDER [--json] [--verbose] [--only STEP[,STEP]] [--skip STEP[,STEP]]
         steps: compatibility, steelgum-dependency, format, clippy, test, sounds";

#[derive(Debug, PartialEq)]
struct Options {
    game: PathBuf,
    json: bool,
    verify: VerifyOptions,
}

fn parse(arguments: &[OsString]) -> Result<Options, String> {
    let mut game = None;
    let mut json = false;
    let mut verbose = false;
    let mut only = Vec::new();
    let mut skip = Vec::new();
    let mut arguments = arguments.iter().map(|argument| argument.to_string_lossy());
    while let Some(argument) = arguments.next() {
        let list = match argument.as_ref() {
            "--json" => {
                json = true;
                continue;
            }
            "--verbose" => {
                verbose = true;
                continue;
            }
            "--only" => &mut only,
            "--skip" => &mut skip,
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            folder => {
                if game.replace(PathBuf::from(folder)).is_some() {
                    return Err("name one game folder".into());
                }
                continue;
            }
        };
        let names = arguments
            .next()
            .ok_or_else(|| format!("{argument} needs a list of steps: {}", STEPS.join(",")))?;
        list.extend(names.split(',').map(|name| name.trim().to_owned()));
    }
    let game = game.ok_or("name the game folder to verify")?;
    let steps = select_steps(&only, &skip)?;
    Ok(Options {
        game,
        json,
        verify: VerifyOptions { steps, verbose },
    })
}

/// Run the checks. Returns whether every step passed.
pub fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn std::error::Error>> {
    let options = parse(arguments).map_err(|message| format!("{message}\n{usage}"))?;
    let engine = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let control = JobControl::default();
    ctrlc::set_handler({
        let control = control.clone();
        move || control.cancel()
    })?;
    let json = options.json;
    let verification = verify(
        &options.game,
        &engine,
        &options.verify,
        &control,
        |progress| {
            // Progress goes to standard error so `--json` keeps standard output clean.
            match progress {
                Progress::Starting { index, total, name } => {
                    eprintln!("==> [{index}/{total}] {name}");
                }
                Progress::Finished(step) => eprintln!("{}", line(step)),
            }
        },
    )
    .map_err(|error| {
        format!(
            "could not open {}: {}",
            options.game.display(),
            ErrorChain(&error)
        )
    })?;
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
    if let Some(report) = &verification.compatibility
        && (!report.errors.is_empty() || !report.warnings.is_empty())
    {
        println!("\nCompatibility");
        for problem in &report.errors {
            println!("  error   {problem}");
        }
        for problem in &report.warnings {
            println!("  warning {problem}");
        }
    }
    for step in verification.steps.iter().filter(|step| !step.passed) {
        if !step.output.is_empty() {
            println!("\nLast output of {}:\n{}", step.name, step.output);
        }
        if !step.errors.is_empty() {
            println!("\nErrors in {}:", step.name);
            for message in &step.errors {
                println!("{message}");
            }
            if step.omitted_errors > 0 {
                println!("... and {} more", step.omitted_errors);
            }
        }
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
    if !verification.skipped.is_empty() {
        println!("  Skipped: {}", verification.skipped.join(", "));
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
    fn parses_the_game_folder_and_flags() {
        let parsed = parse(&args(&["../game", "--json", "--verbose"])).unwrap();
        assert_eq!(parsed.game, PathBuf::from("../game"));
        assert!(parsed.json && parsed.verify.verbose);
        assert_eq!(parsed.verify.steps, STEPS);
        let plain = parse(&args(&["game"])).unwrap();
        assert!(!plain.json && !plain.verify.verbose);
        assert!(parse(&args(&[])).is_err());
        assert!(parse(&args(&["a", "b"])).is_err());
        assert!(parse(&args(&["game", "--fast"])).is_err());
    }

    #[test]
    fn selects_steps_with_only_and_skip() {
        let only = parse(&args(&["game", "--only", "compatibility,test"])).unwrap();
        assert_eq!(only.verify.steps, ["compatibility", "test"]);
        let skip = parse(&args(&["game", "--skip", "test", "--skip", "clippy"])).unwrap();
        assert_eq!(
            skip.verify.steps,
            ["compatibility", "steelgum-dependency", "format", "sounds"]
        );
        let unknown = parse(&args(&["game", "--only", "lint"])).unwrap_err();
        assert!(unknown.contains("unknown step \"lint\""), "{unknown}");
        assert!(parse(&args(&["game", "--only"])).is_err());
    }
}
