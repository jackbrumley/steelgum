#![forbid(unsafe_code)]

mod game;
mod updates;

use bevy::app::AppExit;
use steelgum_bevy::runner::Runner;

fn main() -> AppExit {
    Runner::new(env!("CARGO_MANIFEST_DIR"))
        .plugin(game::DoorGamePlugin)
        .run()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod visibility_tests;
