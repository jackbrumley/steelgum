//! Scene events and transitions a game reports, the fixed tick they carry,
//! and telemetry to the editor's Play session.
//!
//! Playtest reports collect the events and transitions. When the editor
//! sets `STEELGUM_TELEMETRY=1`, each event and the game's scalar state
//! values also go to stderr as `steelgum::telemetry` packets, which the
//! editor's timeline and HUD labels read.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use serde_json::Value;
use steelgum::playtest::report::{SceneTransition, VisitedScene};
use steelgum::project::HudValue;
use steelgum::telemetry::{MAX_SCENE_EVENTS, PREFIX, Packet, SceneEvent};

use super::state::{GameState, RunnerSystems};
use steelgum_platform::error_chain::ErrorChain;

/// The environment variable the editor sets to read telemetry.
pub const TELEMETRY_VARIABLE: &str = "STEELGUM_TELEMETRY";
/// Scalar state is resent at least this often, in ticks, so a late reader catches up.
const HUD_REFRESH_TICKS: u32 = 6;

/// Fixed simulation ticks run so far.
#[derive(Clone, Copy, Debug, Default, Resource)]
pub struct FixedTick(pub u32);

/// What the game reports happening in its scenes.
#[derive(Resource)]
pub struct GameEvents {
    root: Option<PathBuf>,
    tick: u32,
    events: Vec<SceneEvent>,
    transitions: Vec<SceneTransition>,
    /// Scenes entered through transitions whose file could be read.
    visited: Vec<VisitedScene>,
    fingerprints: HashMap<PathBuf, Option<String>>,
    /// Each scene's object and group UUIDs by label, read once per scene.
    uuids: HashMap<PathBuf, HashMap<String, steelgum::Uuid>>,
    /// Events not yet written as telemetry.
    unsent: usize,
    /// Every scene event reported so far, including any dropped from `events`.
    reported: u64,
}

impl GameEvents {
    pub(crate) fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            tick: 0,
            events: Vec::new(),
            transitions: Vec::new(),
            visited: Vec::new(),
            fingerprints: HashMap::new(),
            uuids: HashMap::new(),
            unsent: 0,
            reported: 0,
        }
    }

    /// Something happened at an object in a project scene, such as a door
    /// opening. `kind` is a stable ID such as `door-opened`; `label` is
    /// what the editor's timeline shows.
    pub fn scene_event(
        &mut self,
        scene: &Path,
        kind: &str,
        label: &str,
        object: Option<&str>,
        position: Option<[f32; 3]>,
    ) -> Result<(), String> {
        let event = SceneEvent {
            tick: self.tick,
            scene: scene.to_owned(),
            kind: kind.to_owned(),
            label: label.to_owned(),
            object: object.map(str::to_owned),
            object_uuid: object.and_then(|label| self.object_uuid(scene, label)),
            position,
            scene_sha256: self.fingerprint(scene),
        };
        if !event.is_valid() {
            return Err(format!(
                "scene event {kind:?} at {} is not valid: the scene must be project-relative, the kind a stable ID and the label one line",
                scene.display()
            ));
        }
        if self.events.len() >= MAX_SCENE_EVENTS {
            self.events.remove(0);
            self.unsent = self.unsent.saturating_sub(1);
        }
        self.events.push(event);
        self.unsent += 1;
        self.reported += 1;
        Ok(())
    }

    /// The player left `from` through the exit object `exit` and arrived
    /// in `to` at the object `arrival`.
    pub fn transition(&mut self, from: &Path, exit: &str, to: &Path, arrival: &str) {
        if let Some(sha256) = self.fingerprint(to) {
            self.visited.push(VisitedScene {
                scene: to.to_owned(),
                sha256,
            });
        }
        self.transitions.push(SceneTransition {
            tick: self.tick,
            from: from.to_owned(),
            exit: exit.to_owned(),
            to: to.to_owned(),
            arrival: arrival.to_owned(),
        });
    }

    pub fn events(&self) -> &[SceneEvent] {
        &self.events
    }

    /// The events reported after the first `seen`, and the count to pass next time.
    #[cfg(feature = "audio")]
    pub(crate) fn since(&self, seen: u64) -> (&[SceneEvent], u64) {
        let new = usize::try_from(self.reported.saturating_sub(seen))
            .map_or(self.events.len(), |new| new.min(self.events.len()));
        (&self.events[self.events.len() - new..], self.reported)
    }

    pub fn transitions(&self) -> &[SceneTransition] {
        &self.transitions
    }

    pub fn visited(&self) -> &[VisitedScene] {
        &self.visited
    }

    /// The UUID of the object or group `label` in a scene file, read once
    /// per scene, so the editor finds the object after a rename.
    fn object_uuid(&mut self, scene: &Path, label: &str) -> Option<steelgum::Uuid> {
        let root = self.root.as_ref()?;
        self.uuids
            .entry(scene.to_owned())
            .or_insert_with(|| match steelgum::scene_links::read_scene(root, scene) {
                Ok(file) => (file.scene.objects().iter())
                    .map(|object| (object.id.clone(), object.uuid))
                    .chain((file.scene.groups().iter()).map(|group| (group.id.clone(), group.uuid)))
                    .collect(),
                Err(error) => {
                    steelgum_platform::log::warn(format_args!(
                        "Steelgum runner: could not read {} for its object UUIDs: {}",
                        scene.display(),
                        ErrorChain(&error)
                    ));
                    HashMap::new()
                }
            })
            .get(label)
            .copied()
    }

    /// The scene file's fingerprint as it is now, read once per scene, so
    /// the editor can tell whether a position still matches the file.
    fn fingerprint(&mut self, scene: &Path) -> Option<String> {
        let root = self.root.as_ref()?;
        self.fingerprints
            .entry(scene.to_owned())
            .or_insert_with(|| match std::fs::read(root.join(scene)) {
                Ok(bytes) => Some(steelgum::playtest::fingerprint(&bytes)),
                Err(error) => {
                    steelgum_platform::log::warn(format_args!(
                        "Steelgum runner: could not read {} for its fingerprint: {}",
                        scene.display(),
                        ErrorChain(&error)
                    ));
                    None
                }
            })
            .clone()
    }
}

pub(crate) fn plugin(app: &mut App, root: Option<PathBuf>) {
    app.init_resource::<FixedTick>()
        .insert_resource(GameEvents::new(root))
        .add_systems(FixedFirst, count_tick);
    if std::env::var(TELEMETRY_VARIABLE).is_ok_and(|value| value == "1") {
        app.add_systems(PostUpdate, send_telemetry.in_set(RunnerSystems::Collect));
    }
}

fn count_tick(mut tick: ResMut<FixedTick>, mut events: ResMut<GameEvents>) {
    tick.0 = tick.0.saturating_add(1);
    events.tick = tick.0;
}

/// Scalar state values in the form a HUD label binds to.
fn hud_values(state: &GameState) -> BTreeMap<String, HudValue> {
    state
        .values()
        .iter()
        .filter_map(|(key, value)| {
            let value = match value {
                Value::Bool(flag) => HudValue::Bool(*flag),
                Value::Number(number) => HudValue::Integer(number.as_i64()?),
                Value::String(text) => HudValue::Text(text.clone()),
                _ => return None,
            };
            value.is_valid().then(|| (key.clone(), value))
        })
        .collect()
}

fn send_telemetry(
    mut events: ResMut<GameEvents>,
    state: Res<GameState>,
    tick: Res<FixedTick>,
    mut last_sent: Local<Option<(u32, BTreeMap<String, HudValue>)>>,
) {
    let start = events.events.len() - events.unsent;
    for event in &events.events[start..] {
        emit(&Packet::Scene {
            event: event.clone(),
        });
    }
    events.unsent = 0;
    let values = hud_values(&state);
    let due = last_sent.as_ref().is_none_or(|(sent_at, sent)| {
        *sent != values || tick.0.saturating_sub(*sent_at) >= HUD_REFRESH_TICKS
    });
    if due && !values.is_empty() {
        emit(&Packet::Hud {
            values: values.clone(),
        });
        *last_sent = Some((tick.0, values));
    }
}

fn emit(packet: &Packet) {
    match serde_json::to_string(packet) {
        Ok(json) => eprintln!("{PREFIX}{json}"),
        Err(error) => steelgum_platform::log::error(format_args!(
            "Steelgum runner: could not write telemetry: {}",
            ErrorChain(&error)
        )),
    }
}
