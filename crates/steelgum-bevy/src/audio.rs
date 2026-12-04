//! Plays a project's sound banks when the game emits sound events.
//!
//! A game never loads or names a sound file. It writes a [`PlaySound`]
//! message with a [`SoundId`] and, for a sound heard from a place, a world
//! position. [`SoundPlugin`] loads every `steelgum.sound-bank` document the
//! project lists, checks them (see `steelgum::audio`), picks each play's clip
//! and pitch, and spawns a Bevy audio player. A spatial event is heard from
//! its position by the [`SpatialListener`]; when no entity listens, the first
//! 3D camera gets the listener. Listeners beyond an event's `max_distance` do
//! not hear it. Banks reload live through `on_reload` when live reload runs.
//!
//! Every play also spawns its [`PlayedSound`] record, so tests and tools can
//! see what was dispatched even when nothing is audible.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::audio::{AudioSource, GlobalVolume, PlaybackSettings, SpatialListener, Volume};
use bevy::prelude::*;
use steelgum::audio::{Playback, SoundBank, SoundEvent, SoundPicker, check_unique_events};

#[cfg(feature = "live-reload")]
use crate::live_reload::{LiveReloadApp, ReloadRejected, Reloaded};

/// Picks are seeded, so playtests and captures play the same sounds each run.
const PICKER_SEED: u64 = 0x5EE1_6A3D;
/// Ears apart when Steelgum adds a listener to a camera, in metres.
const EAR_GAP: f32 = 0.2;

/// A sound event's ID, as a game names it once in a constant:
/// `const DOOR_OPEN: SoundId = SoundId::new("door.open");`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundId(&'static str);

impl SoundId {
    pub const fn new(id: &'static str) -> Self {
        Self(id)
    }

    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// Play a sound event. The project's sound banks decide what it sounds like.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct PlaySound {
    pub event: SoundId,
    /// Where it happened. A spatial event needs one; a global event ignores it.
    pub position: Option<[f32; 3]>,
}

impl PlaySound {
    /// An event with no place, such as an interface sound.
    pub fn global(event: SoundId) -> Self {
        Self {
            event,
            position: None,
        }
    }

    /// An event at a point in the world.
    pub fn at(event: SoundId, position: [f32; 3]) -> Self {
        Self {
            event,
            position: Some(position),
        }
    }
}

/// The record of one dispatched play, on the entity that plays it.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct PlayedSound {
    pub event: String,
    /// The index of the clip in the event's `clips`.
    pub clip: usize,
    pub volume: f32,
    /// Playback speed: 1 is the recorded pitch.
    pub pitch: f32,
    pub position: Option<[f32; 3]>,
}

/// Whether a run makes sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audibility {
    Audible,
    /// Plays every event at zero volume, such as in captures and playtests.
    Silent,
}

/// Every event of the project's banks, with its clips decoded once.
#[derive(Resource)]
pub struct SoundBanks {
    banks: Vec<(PathBuf, SoundBank)>,
    events: BTreeMap<String, LoadedEvent>,
    picker: SoundPicker,
}

struct LoadedEvent {
    event: SoundEvent,
    clips: Vec<Handle<AudioSource>>,
}

impl SoundBanks {
    /// The IDs of every event the banks define.
    pub fn event_ids(&self) -> impl Iterator<Item = &str> {
        self.events.keys().map(String::as_str)
    }

    /// Replace the banks and read their clips.
    fn set(
        &mut self,
        root: &Path,
        banks: Vec<(PathBuf, SoundBank)>,
        sources: &mut Assets<AudioSource>,
    ) -> Result<(), String> {
        check_unique_events(&banks)?;
        let mut events = BTreeMap::new();
        for (_, bank) in &banks {
            for event in &bank.events {
                let clips = event
                    .clips
                    .iter()
                    .map(|path| {
                        let (bytes, _) = steelgum::audio::read_clip(root, path)?;
                        Ok(sources.add(AudioSource {
                            bytes: Arc::from(bytes),
                        }))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                events.insert(
                    event.id.clone(),
                    LoadedEvent {
                        event: event.clone(),
                        clips,
                    },
                );
            }
        }
        self.banks = banks;
        self.events = events;
        Ok(())
    }
}

/// Loads the project's sound banks and plays [`PlaySound`] messages.
pub struct SoundPlugin {
    root: Option<PathBuf>,
    audibility: Audibility,
}

impl SoundPlugin {
    /// `root` is the project folder, or `None` outside a project, where no
    /// event is defined.
    pub fn new(root: Option<PathBuf>, audibility: Audibility) -> Self {
        Self { root, audibility }
    }

    /// Load and check the banks and add the plugin. A bank that fails its
    /// checks stops the game with the problems, before anything plays.
    pub fn add_to(self, app: &mut App) -> Result<(), String> {
        let banks = match &self.root {
            Some(root) => steelgum::audio::load_banks(root)?,
            None => Vec::new(),
        };
        // Bevy's AudioPlugin registers clips when the app has one; a test
        // or headless app without it still needs the store.
        if !app.world().contains_resource::<Assets<AudioSource>>() {
            app.init_asset::<AudioSource>();
        }
        let mut sounds = SoundBanks {
            banks: Vec::new(),
            events: BTreeMap::new(),
            picker: SoundPicker::new(PICKER_SEED),
        };
        if let Some(root) = &self.root {
            let mut sources = app.world_mut().resource_mut::<Assets<AudioSource>>();
            sounds.set(root, banks, &mut sources)?;
        }
        if self.audibility == Audibility::Silent {
            app.insert_resource(GlobalVolume::from(Volume::SILENT));
        }
        app.insert_resource(sounds)
            .insert_resource(SoundRoot(self.root.clone()))
            .add_message::<PlaySound>()
            .add_systems(PostUpdate, (listen_from_camera, play).chain());
        #[cfg(feature = "live-reload")]
        app.on_reload::<SoundBank, _>(reload_bank);
        Ok(())
    }
}

/// The project folder clips are read from.
#[derive(Resource)]
struct SoundRoot(Option<PathBuf>);

/// Give the first 3D camera ears when nothing else listens.
fn listen_from_camera(
    mut commands: Commands,
    listeners: Query<(), With<SpatialListener>>,
    cameras: Query<Entity, With<Camera3d>>,
) {
    if !listeners.is_empty() {
        return;
    }
    if let Some(camera) = cameras.iter().next() {
        commands
            .entity(camera)
            .insert(SpatialListener::new(EAR_GAP));
    }
}

fn play(
    mut commands: Commands,
    mut messages: MessageReader<PlaySound>,
    mut banks: ResMut<SoundBanks>,
    listeners: Query<&GlobalTransform, With<SpatialListener>>,
    mut reported: Local<std::collections::BTreeSet<String>>,
) {
    let banks = &mut *banks;
    for message in messages.read() {
        let id = message.event.as_str();
        let Some(loaded) = banks.events.get(id) else {
            if reported.insert(id.to_owned()) {
                error!("Sound event {id:?} is not defined in any of the project's sound banks");
            }
            continue;
        };
        let event = &loaded.event;
        let position = match (event.playback, message.position) {
            (Playback::Global, _) => None,
            (Playback::Spatial { .. }, Some(position)) => Some(position),
            (Playback::Spatial { .. }, None) => {
                error!("Sound event {id:?} is spatial, so it needs a position");
                continue;
            }
        };
        if let (Playback::Spatial { max_distance }, Some(position)) = (event.playback, position)
            && let Some(listener) = listeners.iter().next()
            && listener.translation().distance(Vec3::from_array(position)) > max_distance
        {
            continue;
        }
        let pick = banks.picker.pick(event);
        let settings = PlaybackSettings::DESPAWN
            .with_volume(Volume::Linear(event.volume))
            .with_speed(pick.pitch)
            .with_spatial(position.is_some());
        let mut player = commands.spawn((
            AudioPlayer::new(loaded.clips[pick.clip].clone()),
            settings,
            PlayedSound {
                event: id.to_owned(),
                clip: pick.clip,
                volume: event.volume,
                pitch: pick.pitch,
                position,
            },
        ));
        // Only a spatial sound has a place; a global one plays at the listener.
        if let Some(position) = position {
            player.insert(Transform::from_translation(Vec3::from_array(position)));
        }
    }
}

/// Apply an edited bank, keeping the others. A bank whose events clash with
/// another bank, or whose clips cannot be read, is rejected and the last
/// valid banks keep playing.
#[cfg(feature = "live-reload")]
fn reload_bank(
    mut reloads: MessageReader<Reloaded<SoundBank>>,
    root: Res<SoundRoot>,
    mut banks: ResMut<SoundBanks>,
    mut sources: ResMut<Assets<AudioSource>>,
    mut rejected: MessageWriter<ReloadRejected>,
) {
    let Some(root) = root.0.as_deref() else {
        return;
    };
    for reload in reloads.read() {
        let mut next = banks.banks.clone();
        match next.iter_mut().find(|(path, _)| *path == reload.path) {
            Some((_, bank)) => *bank = SoundBank::clone(&reload.document),
            None => next.push((reload.path.clone(), SoundBank::clone(&reload.document))),
        }
        if let Err(reason) = banks.set(root, next, &mut sources) {
            warn!(
                "Steelgum live reload kept the last valid sound banks: {}: {reason}",
                reload.path.display()
            );
            rejected.write(ReloadRejected {
                path: reload.path.clone(),
                reason,
            });
        } else {
            info!("Steelgum reloaded sound bank {}", reload.path.display());
        }
    }
}

#[cfg(test)]
mod tests;
