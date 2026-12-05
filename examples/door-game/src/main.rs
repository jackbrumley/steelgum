use std::{env, error::Error, io, process::ExitCode};

use door_game::DoorGame;
use steelgum_platform::error_chain::ErrorChain;

const USAGE: &str = "Usage: door-game --demo [scene.json] | --inspect [scene.json] | --version";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            steelgum_platform::log::error(ErrorChain(&*error));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let command = command
        .as_deref()
        .map(|argument| argument.to_str().ok_or_else(invalid_usage))
        .transpose()?;
    let path = args.next();
    if args.next().is_some() {
        return Err(invalid_usage().into());
    }
    match command {
        Some("--version") if path.is_none() => {
            println!("door-game {}", env!("CARGO_PKG_VERSION"));
        }
        None | Some("--help" | "-h") if path.is_none() => println!("{USAGE}"),
        Some("--demo" | "--inspect") => {
            let mut game = if let Some(path) = path {
                DoorGame::load_scene(path)?
            } else {
                DoorGame::demo_scene()?
            };
            if command == Some("--demo") {
                game.run_demo()?;
                println!("{}", serde_json::to_string_pretty(&game.status())?);
            } else {
                println!("{}", game.scene().to_json()?);
            }
        }
        _ => return Err(invalid_usage().into()),
    }
    Ok(())
}

fn invalid_usage() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, USAGE)
}
