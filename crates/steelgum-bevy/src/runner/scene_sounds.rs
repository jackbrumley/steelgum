//! Scene events sound without game code.
//!
//! When the runner or the game reports a scene event, such as the scene
//! logic's `mover-opened` at the door, and a sound bank defines the event
//! `KIND.OBJECT` (here `mover-opened.door`), the runner plays it at the
//! object. A bank that defines no such event leaves the scene event silent.
//! These sounds are the engine's, so the game does not declare them.

use bevy::prelude::*;

use super::events::GameEvents;
use crate::audio::{PlaySound, SoundBanks, SoundId};

pub(crate) fn plugin(app: &mut App) {
    app.add_systems(Update, sound_scene_events);
}

/// The bank event that sounds a scene event at an object.
fn sound_for(kind: &str, object: &str) -> String {
    format!("{kind}.{object}")
}

fn sound_scene_events(
    events: Res<GameEvents>,
    banks: Res<SoundBanks>,
    mut sounds: MessageWriter<PlaySound>,
    mut seen: Local<u64>,
) {
    let (new, reported) = events.since(*seen);
    *seen = reported;
    for event in new {
        let Some(object) = &event.object else {
            continue;
        };
        let id = sound_for(&event.kind, object);
        if banks.defines(&id) {
            sounds.write(PlaySound::scene_event(SoundId::owned(id), event.position));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_event_sounds_as_kind_dot_object() {
        assert_eq!(sound_for("mover-opened", "door"), "mover-opened.door");
        assert!(steelgum::audio::valid_event_id(&sound_for(
            "trigger-activated",
            "plate"
        )));
    }
}
