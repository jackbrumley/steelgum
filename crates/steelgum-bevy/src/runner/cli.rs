//! The standard command line of a game binary built on the runner.
//!
//! ```text
//! GAME [--scene PATH] [--time-of-day HOUR] [GAME OPTIONS]  play in a window
//! GAME [--scene PATH] --headless                       load, run one tick, print state
//! GAME [--scene PATH] --playtest ROUTE.json [--trace-state]
//!                                                     play a route headless, print a report
//! GAME [--scene PATH] --capture SHOTS.json --capture-dir DIR
//! GAME --describe | --capture-interface | --version | --help
//! GAME GAME-COMMAND [VALUE]
//! ```
//!
//! `--time-of-day HOUR` works with every run mode: it fixes the scene's
//! clock, for a sun that follows the time of day or a day cycle.
//!
//! A game adds its own commands and options through
//! [`super::GameSetup::command`] and [`super::GameSetup::option`].

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

use steelgum::capture::INTERFACE_FLAG;
use steelgum::declaration::DESCRIBE_FLAG;
use steelgum::playtest::TRACE_STATE_FLAG;

/// Fixes the scene's clock at an hour from 0 to below 24.
pub(crate) const TIME_OF_DAY_FLAG: &str = "--time-of-day";

/// A game command or option on the command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FlagSpec {
    /// The flag with its dashes, such as `--difficulty`.
    pub flag: String,
    /// The name of its value in help, such as `HOUR`, or `None` for a switch.
    pub value: Option<String>,
    pub help: String,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    Help,
    Version,
    Describe,
    CaptureInterface,
    /// A game command, which runs instead of the game.
    Game {
        flag: String,
        value: Option<OsString>,
    },
    Run(RunArgs),
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct RunArgs {
    pub scene: Option<PathBuf>,
    /// A fixed hour for the scene's clock.
    pub time_of_day: Option<f32>,
    pub mode: ModeArgs,
    /// Game options by flag, with their value when they take one.
    pub options: BTreeMap<String, Option<OsString>>,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) enum ModeArgs {
    #[default]
    Play,
    Headless,
    Playtest {
        route: PathBuf,
        /// Add the state timeline even when the route does not ask for it.
        trace_state: bool,
    },
    Capture {
        shots: PathBuf,
        directory: PathBuf,
    },
}

/// Flags that print something and exit; each must stand alone.
fn standalone(flag: &str) -> Option<Command> {
    match flag {
        "--help" | "-h" => Some(Command::Help),
        "--version" => Some(Command::Version),
        DESCRIBE_FLAG => Some(Command::Describe),
        INTERFACE_FLAG => Some(Command::CaptureInterface),
        _ => None,
    }
}

/// Read the arguments after the program name.
pub(crate) fn parse(
    arguments: impl IntoIterator<Item = OsString>,
    commands: &[FlagSpec],
    options: &[FlagSpec],
) -> Result<Command, String> {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let text = |argument: &OsString| {
        argument
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("Argument {argument:?} is not valid text"))
    };
    if let Some(first) = arguments.first() {
        let first = text(first)?;
        if let Some(command) = standalone(&first) {
            return match arguments.len() {
                1 => Ok(command),
                _ => Err(format!("Use {first} on its own")),
            };
        }
        if let Some(spec) = commands.iter().find(|spec| spec.flag == first) {
            let value = arguments.get(1).cloned();
            let expected = usize::from(spec.value.is_some()) + 1;
            if arguments.len() != expected {
                return Err(match &spec.value {
                    Some(name) => format!("Use {first} {name} on its own"),
                    None => format!("Use {first} on its own"),
                });
            }
            return Ok(Command::Game { flag: first, value });
        }
    }
    let mut run = RunArgs::default();
    let (mut headless, mut playtest, mut shots, mut directory) = (false, None, None, None);
    let mut trace_state = false;
    let mut remaining = arguments.into_iter();
    while let Some(argument) = remaining.next() {
        let flag = text(&argument)?;
        let mut value = |name: &str| {
            remaining
                .next()
                .map(PathBuf::from)
                .ok_or_else(|| format!("{flag} needs {name}"))
        };
        let repeated = || format!("{flag} is given twice");
        match flag.as_str() {
            "--scene" if run.scene.is_none() => run.scene = Some(value("a scene path")?),
            "--playtest" if playtest.is_none() => playtest = Some(value("a route path")?),
            "--capture" if shots.is_none() => shots = Some(value("a shot list path")?),
            "--capture-dir" if directory.is_none() => directory = Some(value("a directory")?),
            "--headless" if !headless => headless = true,
            TIME_OF_DAY_FLAG if run.time_of_day.is_none() => {
                let hour = value("an hour")?;
                let hour = hour
                    .to_str()
                    .ok_or_else(|| format!("{flag} needs an hour"))?;
                run.time_of_day = Some(
                    steelgum::environment::parse_hour(hour)
                        .map_err(|problem| format!("{flag}: {problem}"))?,
                );
            }
            TRACE_STATE_FLAG if !trace_state => trace_state = true,
            "--scene" | "--playtest" | "--capture" | "--capture-dir" | "--headless"
            | TIME_OF_DAY_FLAG | TRACE_STATE_FLAG => {
                return Err(repeated());
            }
            _ => {
                if standalone(&flag).is_some() || commands.iter().any(|spec| spec.flag == flag) {
                    return Err(format!("Use {flag} on its own"));
                }
                let Some(spec) = options.iter().find(|spec| spec.flag == flag) else {
                    return Err(format!("Unknown option {flag:?}; use --help for usage"));
                };
                let taken = match &spec.value {
                    Some(name) => Some(
                        remaining
                            .next()
                            .ok_or_else(|| format!("{flag} needs {name}"))?,
                    ),
                    None => None,
                };
                if run.options.insert(flag.clone(), taken).is_some() {
                    return Err(repeated());
                }
            }
        }
    }
    run.mode = match (headless, playtest, shots, directory) {
        (false, None, None, None) => ModeArgs::Play,
        (true, None, None, None) => ModeArgs::Headless,
        (false, Some(route), None, None) => ModeArgs::Playtest { route, trace_state },
        (false, None, Some(shots), Some(directory)) => ModeArgs::Capture { shots, directory },
        (_, _, Some(_), None) | (_, _, None, Some(_)) => {
            return Err("Use --capture and --capture-dir together".into());
        }
        _ => return Err("Choose one of --headless, --playtest or --capture".into()),
    };
    if trace_state && !matches!(run.mode, ModeArgs::Playtest { .. }) {
        return Err(format!("{TRACE_STATE_FLAG} needs --playtest"));
    }
    Ok(Command::Run(run))
}

/// The help text, with the game's own commands and options.
pub(crate) fn usage(program: &str, commands: &[FlagSpec], options: &[FlagSpec]) -> String {
    let mut text = format!(
        "Usage: {program} [--scene PATH] [--time-of-day HOUR] [OPTIONS]\n\
         \x20      {program} [--scene PATH] --headless\n\
         \x20      {program} [--scene PATH] --playtest ROUTE.json [{TRACE_STATE_FLAG}]\n\
         \x20      {program} [--scene PATH] --capture SHOTS.json --capture-dir DIRECTORY\n\
         \x20      {program} {DESCRIBE_FLAG} | {INTERFACE_FLAG} | --version | --help\n"
    );
    let line = |spec: &FlagSpec| match &spec.value {
        Some(value) => format!("  {} {value}\n      {}\n", spec.flag, spec.help),
        None => format!("  {}\n      {}\n", spec.flag, spec.help),
    };
    if !commands.is_empty() {
        text.push_str("\nCommands:\n");
        commands.iter().for_each(|spec| text.push_str(&line(spec)));
    }
    if !options.is_empty() {
        text.push_str("\nOptions:\n");
        options.iter().for_each(|spec| text.push_str(&line(spec)));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specs(flags: &[(&str, Option<&str>)]) -> Vec<FlagSpec> {
        flags
            .iter()
            .map(|(flag, value)| FlagSpec {
                flag: (*flag).to_owned(),
                value: value.map(str::to_owned),
                help: "Help.".into(),
            })
            .collect()
    }

    fn read(arguments: &[&str]) -> Result<Command, String> {
        parse(
            arguments.iter().map(OsString::from),
            &specs(&[
                ("--export-models", Some("DIRECTORY")),
                ("--check-updates", None),
            ]),
            &specs(&[("--difficulty", Some("LEVEL")), ("--update-failed", None)]),
        )
    }

    fn run(arguments: &[&str]) -> RunArgs {
        match read(arguments) {
            Ok(Command::Run(run)) => run,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn reads_each_run_mode_with_a_scene() {
        assert_eq!(run(&[]).mode, ModeArgs::Play);
        let headless = run(&["--headless", "--scene", "scenes/a.json"]);
        assert_eq!(headless.mode, ModeArgs::Headless);
        assert_eq!(headless.scene, Some(PathBuf::from("scenes/a.json")));
        assert_eq!(
            run(&["--playtest", "playtests/a.json"]).mode,
            ModeArgs::Playtest {
                route: "playtests/a.json".into(),
                trace_state: false
            }
        );
        assert_eq!(
            run(&["--trace-state", "--playtest", "playtests/a.json"]).mode,
            ModeArgs::Playtest {
                route: "playtests/a.json".into(),
                trace_state: true
            }
        );
        assert_eq!(
            run(&["--capture-dir", "out", "--capture", "shots.json"]).mode,
            ModeArgs::Capture {
                shots: "shots.json".into(),
                directory: "out".into()
            }
        );
    }

    #[test]
    fn standalone_flags_and_game_commands_stand_alone() {
        assert_eq!(read(&["--describe"]), Ok(Command::Describe));
        assert_eq!(
            read(&["--capture-interface"]),
            Ok(Command::CaptureInterface)
        );
        assert_eq!(read(&["-h"]), Ok(Command::Help));
        assert_eq!(read(&["--version"]), Ok(Command::Version));
        assert_eq!(
            read(&["--export-models", "out"]),
            Ok(Command::Game {
                flag: "--export-models".into(),
                value: Some("out".into())
            })
        );
        assert_eq!(
            read(&["--check-updates"]),
            Ok(Command::Game {
                flag: "--check-updates".into(),
                value: None
            })
        );
        for arguments in [
            &["--describe", "--scene", "a.json"][..],
            &["--scene", "a.json", "--describe"],
            &["--export-models"],
            &["--check-updates", "now"],
            &["--scene", "a.json", "--check-updates"],
        ] {
            assert!(
                read(arguments).unwrap_err().contains("on its own"),
                "{arguments:?}"
            );
        }
    }

    #[test]
    fn game_options_keep_their_values() {
        let options = run(&["--difficulty", "hard", "--update-failed"]).options;
        assert_eq!(options["--difficulty"], Some(OsString::from("hard")));
        assert_eq!(options["--update-failed"], None);
    }

    #[test]
    fn the_runner_reads_a_time_of_day_for_every_mode() {
        assert_eq!(run(&["--time-of-day", "6.5"]).time_of_day, Some(6.5));
        let playtest = run(&["--playtest", "r.json", "--time-of-day", "18"]);
        assert_eq!(playtest.time_of_day, Some(18.));
        assert!(run(&[]).time_of_day.is_none());
        for (arguments, expected) in [
            (&["--time-of-day", "24"][..], "from 0 to below 24"),
            (&["--time-of-day", "noon"], "from 0 to below 24"),
            (&["--time-of-day", "1", "--time-of-day", "2"], "given twice"),
        ] {
            let error = read(arguments).unwrap_err();
            assert!(error.contains(expected), "{expected:?} in {error:?}");
        }
    }

    #[test]
    fn rejects_conflicting_missing_and_repeated_arguments() {
        for (arguments, expected) in [
            (&["--scene"][..], "--scene needs a scene path"),
            (&["--scene", "a", "--scene", "b"], "given twice"),
            (&["--headless", "--playtest", "r.json"], "Choose one of"),
            (&["--headless", "--headless"], "given twice"),
            (&["--capture", "s.json"], "together"),
            (&["--capture-dir", "out"], "together"),
            (
                &[
                    "--playtest",
                    "r.json",
                    "--capture",
                    "s",
                    "--capture-dir",
                    "d",
                ],
                "Choose one of",
            ),
            (&["--difficulty"], "--difficulty needs LEVEL"),
            (&["--time-of-day"], "--time-of-day needs an hour"),
            (&["--update-failed", "--update-failed"], "given twice"),
            (&["--fly"], "Unknown option \"--fly\""),
            (&["--trace-state"], "--trace-state needs --playtest"),
            (
                &["--headless", "--trace-state"],
                "--trace-state needs --playtest",
            ),
            (
                &["--playtest", "r.json", "--trace-state", "--trace-state"],
                "given twice",
            ),
        ] {
            let error = read(arguments).unwrap_err();
            assert!(error.contains(expected), "{expected:?} in {error:?}");
        }
    }

    #[test]
    fn usage_lists_the_game_commands_and_options() {
        let text = usage(
            "door",
            &specs(&[("--check-updates", None)]),
            &specs(&[("--difficulty", Some("LEVEL"))]),
        );
        assert!(text.contains("door --describe | --capture-interface"));
        assert!(text.contains("Commands:\n  --check-updates\n"));
        assert!(text.contains("Options:\n  --difficulty LEVEL\n"));
        assert!(text.contains("[--time-of-day HOUR]"));
    }
}
