//! Game commands the runner delivers, such as a playtest route step's
//! `equip`. The game declares each with a `CommandKey<T>` and reads it
//! from the [`GameCommand`] message in its own systems:
//!
//! ```ignore
//! const EQUIP: CommandKey<Loadout> = CommandKey::new("equip", "Equip a loadout.");
//!
//! fn equip(mut commands: MessageReader<GameCommand>, mut player: ResMut<Player>) {
//!     for command in commands.read() {
//!         match command.read(EQUIP) {
//!             Some(Ok(loadout)) => player.equip(loadout),
//!             Some(Err(error)) => error!("{error}"),
//!             None => {}
//!         }
//!     }
//! }
//! ```

use bevy::prelude::*;
use serde::de::DeserializeOwned;
use serde_json::Value;
use steelgum::declaration::CommandKey;
use steelgum_platform::error_chain::ErrorChain;

/// One declared game command and its arguments, already checked against
/// the declared schema when the route was loaded.
#[derive(Clone, Debug, Message, PartialEq)]
pub struct GameCommand {
    pub name: String,
    pub arguments: Value,
}

impl GameCommand {
    /// The arguments as `T` when this is `key`'s command, `None` for
    /// another command. An error means the declared schema and `T`
    /// disagree, a defect in the game's declaration.
    pub fn read<T: DeserializeOwned>(&self, key: CommandKey<T>) -> Option<Result<T, String>> {
        (self.name == key.name()).then(|| {
            serde_json::from_value(self.arguments.clone()).map_err(|error| {
                format!(
                    "the arguments of command {:?} do not read as its declared type: {}",
                    self.name,
                    ErrorChain(&error)
                )
            })
        })
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_message::<GameCommand>();
}
