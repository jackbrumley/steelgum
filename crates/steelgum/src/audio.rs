//! Sound banks: the sounds a game plays, by event ID.
//!
//! A game never names a sound file. It emits a sound event, such as
//! `door.open`, and the project's sound banks say what that event sounds
//! like: one or more clips, picked at random or in turn, at a volume and a
//! random pitch, heard everywhere or from a point in the world up to a
//! distance. Banks are documents of the registered kind
//! `steelgum.sound-bank`, listed in `steelgum.json` `data_documents`.
//! Validation checks that every clip is a WAV file Steelgum can play and no
//! longer than its event allows. This module has no renderer or audio
//! backend; `steelgum_bevy::audio` plays the events.

use crate::kinds::TextLayout;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kinds::{
    EngineKind, FileBase, KindContext, KindId, Location, NamedFile, NamedFiles, Problem, Scope,
    Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

pub mod wav;

/// The registered kind ID, also written at the top of every bank.
pub const SOUND_BANK_KIND: KindId = KindId::new("steelgum.sound-bank");
const SOUND_BANK_VERSION: u32 = 1;
/// The most events one bank may hold.
pub const MAX_EVENTS: usize = 1024;
/// The most clips one event may choose between.
pub const MAX_CLIPS: usize = 32;
const MAX_CLIP_BYTES: u64 = 64 * 1024 * 1024;

/// A bank of sound events.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SoundBank {
    /// Always `steelgum.sound-bank`: sound banks carry the file header from
    /// version 1.
    pub kind: String,
    pub version: u32,
    #[schemars(length(max = MAX_EVENTS))]
    pub events: Vec<SoundEvent>,
}

/// What one event sounds like.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SoundEvent {
    /// Stable IDs joined by dots, such as `door.open`, unique across every
    /// bank in the project. Games emit this ID.
    #[schemars(length(min = 1, max = 128))]
    pub id: String,
    /// Project-relative WAV files. Each play picks one.
    #[schemars(length(min = 1, max = MAX_CLIPS))]
    pub clips: Vec<PathBuf>,
    /// How each play picks a clip.
    pub choice: ClipChoice,
    /// Linear gain: 1 plays the clip as recorded.
    #[schemars(range(min = 0, max = 4))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub volume: f32,
    /// The lowest and highest playback speed; each play picks one at random.
    /// 1 is the recorded pitch, 2 an octave up.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub pitch: [f32; 2],
    /// Heard everywhere, or from the position the game gives.
    pub playback: Playback,
    /// The longest any clip may last, in seconds. Validation rejects longer clips.
    #[schemars(range(min = 0.01, max = 600))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub max_seconds: f32,
}

/// How an event picks between its clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipChoice {
    /// Any clip, never the same one twice in a row when there are several.
    Random,
    /// Each clip in turn, starting again after the last.
    Sequential,
}

/// Where an event is heard from.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Playback {
    /// Heard at the same level everywhere, such as interface sounds.
    Global,
    /// Heard from a point in the world, panned and fading with distance.
    /// Listeners farther than `max_distance` metres do not hear it.
    Spatial {
        #[schemars(range(min = 0.1, max = 10000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_distance: f32,
    },
}

const PITCH_RANGE: std::ops::RangeInclusive<f32> = 0.25..=4.;

impl EngineKind for SoundBank {
    const ID: KindId = SOUND_BANK_KIND;
    const VERSION: u32 = SOUND_BANK_VERSION;
    const LABEL: &'static str = "Sound bank";
    const DESCRIPTION: &'static str = "Sound events a game emits by ID, each mapped to WAV clips with volume, pitch range, global or spatial playback with a maximum distance, a maximum clip length and random or sequential choice.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut seen = BTreeMap::new();
        for (index, event) in self.events.iter().enumerate() {
            let at = |field: &str| format!("/events/{index}{field}");
            let mut problem = |pointer: String, message: String| {
                problems.push(Problem { pointer, message });
            };
            if !valid_event_id(&event.id) {
                problem(
                    at("/id"),
                    format!(
                        "{:?} must be stable IDs (lowercase letters, digits, - and _) joined by dots",
                        event.id
                    ),
                );
            } else if let Some(first) = seen.insert(event.id.as_str(), index) {
                problem(at("/id"), format!("{:?} repeats event {first}", event.id));
            }
            let [low, high] = event.pitch;
            if !(PITCH_RANGE.contains(&low) && PITCH_RANGE.contains(&high) && low <= high) {
                problem(
                    at("/pitch"),
                    "pitch needs a lowest and highest speed from 0.25 to 4, lowest first".into(),
                );
            }
            let clips = match context.named_files {
                NamedFiles::Check => event.clips.as_slice(),
                NamedFiles::Skip => &[],
            };
            for (clip, path) in clips.iter().enumerate() {
                if let Err(message) = check_clip(context.root, path, event.max_seconds) {
                    problem(at(&format!("/clips/{clip}")), message);
                }
            }
        }
        problems
    }

    fn named_files(&self) -> Vec<NamedFile> {
        let mut files = Vec::new();
        for (index, event) in self.events.iter().enumerate() {
            for (clip, path) in event.clips.iter().enumerate() {
                files.push(NamedFile::path(
                    format!("/events/{index}/clips/{clip}"),
                    path.clone(),
                    FileBase::Project,
                ));
            }
        }
        files
    }
}

/// Whether an event ID is stable IDs joined by dots.
pub fn valid_event_id(id: &str) -> bool {
    id.len() <= 128 && id.split('.').all(crate::identity::valid_label)
}

/// Whether a declared sound pattern is an event ID in which `*` may stand
/// for any one of its stable IDs, as in `weapon.*.shot`.
pub fn valid_sound_pattern(pattern: &str) -> bool {
    pattern.len() <= 128
        && pattern
            .split('.')
            .all(|part| part == "*" || crate::identity::valid_label(part))
}

/// Whether an event ID fits a declared pattern.
pub fn matches_pattern(pattern: &str, id: &str) -> bool {
    let (mut parts, mut ids) = (pattern.split('.'), id.split('.'));
    loop {
        match (parts.next(), ids.next()) {
            (None, None) => return true,
            (Some("*"), Some(_)) => {}
            (Some(part), Some(segment)) if part == segment => {}
            _ => return false,
        }
    }
}

/// The declared sound patterns that no bank event fits, each with the
/// problem: a game that emits them would play nothing.
pub fn undefined_sounds(declared: &[String], banks: &[(PathBuf, SoundBank)]) -> Vec<String> {
    declared
        .iter()
        .filter(|pattern| {
            !banks
                .iter()
                .flat_map(|(_, bank)| &bank.events)
                .any(|event| matches_pattern(pattern, &event.id))
        })
        .map(|pattern| {
            format!("the game declares sound {pattern:?}, but no sound bank defines an event that fits it")
        })
        .collect()
}

/// Read a clip's WAV header and check its length against the event's limit.
fn check_clip(root: &Path, path: &Path, max_seconds: f32) -> Result<(), String> {
    let info = read_clip(root, path)?.1;
    if info.seconds > f64::from(max_seconds) {
        return Err(format!(
            "{} lasts {:.2} s, longer than the event's max_seconds of {max_seconds} s",
            path.display(),
            info.seconds
        ));
    }
    Ok(())
}

/// A clip's bytes and format, read from inside the project.
pub fn read_clip(root: &Path, path: &Path) -> Result<(Vec<u8>, wav::WavInfo), String> {
    let file = crate::project::resolve_project_path(root, path)
        .map_err(|error| format!("{}: {}", path.display(), ErrorChain(&error)))?;
    let size = std::fs::metadata(&file)
        .map_err(|error| format!("{} cannot be read: {}", path.display(), ErrorChain(&error)))?
        .len();
    if size > MAX_CLIP_BYTES {
        return Err(format!("{} is larger than 64 MiB", path.display()));
    }
    let bytes = std::fs::read(&file)
        .map_err(|error| format!("{} cannot be read: {}", path.display(), ErrorChain(&error)))?;
    let info = wav::inspect(&bytes).map_err(|problem| format!("{}: {problem}", path.display()))?;
    Ok((bytes, info))
}

/// Every sound bank the project lists, loaded and checked, keyed by path.
/// An event ID defined in two banks is an error, because a game could not
/// tell which one it plays. With [`NamedFiles::Skip`] the clips are not
/// opened, only the banks' data is checked.
pub fn load_banks(
    root: &Path,
    named_files: NamedFiles,
) -> Result<Vec<(PathBuf, SoundBank)>, String> {
    let mut banks = Vec::new();
    for (path, kind) in
        crate::documents::registered(root).map_err(|error| ErrorChain(&error).to_string())?
    {
        if kind != SOUND_BANK_KIND.as_str() {
            continue;
        }
        banks.push((path.clone(), load_bank(root, &path, named_files)?));
    }
    check_unique_events(&banks)?;
    Ok(banks)
}

/// One bank file, checked.
pub fn load_bank(root: &Path, path: &Path, named_files: NamedFiles) -> Result<SoundBank, String> {
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let file = crate::project::resolve_project_path(root, path).map_err(|error| shown(&error))?;
    let text = std::fs::read_to_string(&file).map_err(|error| shown(&error))?;
    let value = crate::json_text::parse_value(text.as_bytes()).map_err(|error| shown(&error))?;
    crate::kinds::load::<SoundBank>(
        value,
        &KindContext {
            root,
            document: path,
            named_files,
        },
    )
    .map_err(|error| shown(&error))
}

/// Reject an event ID that more than one bank defines.
pub fn check_unique_events(banks: &[(PathBuf, SoundBank)]) -> Result<(), String> {
    let mut owners: BTreeMap<&str, &Path> = BTreeMap::new();
    for (path, bank) in banks {
        for event in &bank.events {
            if let Some(first) = owners.insert(&event.id, path) {
                return Err(format!(
                    "sound event {:?} is defined in both {} and {}",
                    event.id,
                    first.display(),
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

/// Picks the clip and pitch of each play, deterministically from a seed,
/// so a playtest or capture plays the same sounds every run.
#[derive(Clone, Debug)]
pub struct SoundPicker {
    state: u64,
    /// The last clip each event played, for sequential and no-repeat random choice.
    last: BTreeMap<String, usize>,
}

/// One play of an event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub clip: usize,
    /// Playback speed: 1 is the recorded pitch.
    pub pitch: f32,
}

impl SoundPicker {
    pub fn new(seed: u64) -> Self {
        Self {
            // A zero state would stay zero.
            state: seed | 1,
            last: BTreeMap::new(),
        }
    }

    pub fn pick(&mut self, event: &SoundEvent) -> Pick {
        let count = event.clips.len();
        let previous = self.last.get(&event.id).copied();
        let clip = match (event.choice, previous) {
            (_, None) if count == 1 => 0,
            (ClipChoice::Sequential, None) => 0,
            (ClipChoice::Sequential, Some(previous)) => (previous + 1) % count,
            (ClipChoice::Random, None) => self.below(count),
            (ClipChoice::Random, Some(previous)) if count > 1 => {
                // Pick among the others, then skip over the previous clip.
                let other = self.below(count - 1);
                if other >= previous { other + 1 } else { other }
            }
            (ClipChoice::Random, Some(_)) => 0,
        };
        self.last.insert(event.id.clone(), clip);
        let [low, high] = event.pitch;
        let pitch = low + (high - low) * self.unit();
        Pick { clip, pitch }
    }

    /// xorshift64*: small, fast and plenty random for picking sounds.
    fn next(&mut self) -> u64 {
        self.state ^= self.state >> 12;
        self.state ^= self.state << 25;
        self.state ^= self.state >> 27;
        self.state.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests;
