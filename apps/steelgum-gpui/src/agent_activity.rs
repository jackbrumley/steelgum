//! A per-worktree log of what agents did through Steelgum's MCP tools.
//!
//! Each MCP server appends one entry per tool call: which server and client
//! made it, the optional agent label, a summary, the objects the call touched
//! or framed, and copies of the images it rendered with their camera poses.
//! The editor's Agents panel watches the log. It is local tool state, kept in
//! the Steelgum state directory outside the project, and never enters Git.
//!
//! Several MCP server processes append at once, so every write holds a file
//! lock, rereads the log and replaces it atomically.
//!
//! The log is the per-user kind `steelgum.agent-activity`: a header line
//! with `kind` and `version`, then one entry per line. Version 1 is the log
//! without a header line; version 2 adds it. Reading an older log upgrades
//! it and writes it back, under the lock.

use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use steelgum::kinds::TextLayout;

use anyhow::{Context as _, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use steelgum::kinds::per_user;
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, Problem, Scope, Unheaded,
};

mod images;
pub(crate) mod sessions;
#[cfg(test)]
mod tests;

/// The folder keeps the name of the third log layout, which added `studio`;
/// logs of earlier layouts are left behind, as local tool state. The header
/// line now carries the version.
const DIRECTORY: &str = "agent-activity-v3";
/// Entries kept per worktree. Older entries and their images are removed.
const KEEP: usize = 500;
/// Image bytes kept per worktree. The oldest images go first.
const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_AGENT_LABEL_CHARS: usize = 80;
/// Object IDs kept per entry, so one broad call cannot crowd the log.
const MAX_OBJECTS: usize = 64;
const MAX_ERROR_CHARS: usize = 600;

/// One MCP tool call.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    /// Increases by one per entry in this worktree's log.
    pub(crate) seq: u64,
    /// Local time in RFC 3339, to the second.
    pub(crate) at: String,
    pub(crate) session: Session,
    pub(crate) tool: String,
    pub(crate) summary: String,
    /// The tool's error, when the call failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
    /// The project-relative scene the objects belong to, when the call names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) scene: Option<PathBuf>,
    /// Stable IDs of objects the call changed, framed or read by ID.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) objects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) images: Vec<Image>,
    /// The models and pose a render or strip showed, so the Asset Studio
    /// can show them again from the image's camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) studio: Option<StudioSubject>,
    /// Images removed later to keep the log under its size limit.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) pruned_images: usize,
}

/// Which MCP server process, client and agent made a call.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Session {
    pub(crate) server_pid: u32,
    /// When the MCP server started, which tells apart servers that reuse a PID.
    pub(crate) server_started: String,
    /// The process that started the server, normally the coding agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) parent_pid: Option<u32>,
    /// The `clientInfo` the client sent with `initialize`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) client: Option<Client>,
    /// The folder the client works in, such as its project, which names the
    /// session in the Agents panel when calls carry no agent label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) client_directory: Option<PathBuf>,
    /// The `agent` argument of the call, which a subagent uses to name itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) agent: Option<String>,
}

impl Session {
    /// Identifies one agent session: its client process when known, so the
    /// session survives the MCP supervisor restarting its worker after a
    /// rebuild, or else the server process.
    pub(crate) fn key(&self) -> String {
        match self.parent_pid {
            Some(client) => format!("client-{client}"),
            None => format!("{}@{}", self.server_pid, self.server_started),
        }
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Client {
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) version: Option<String>,
}

/// A copy of one image a call produced, saved beside the log.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Image {
    /// The view or shot name the tool gave the image.
    pub(crate) name: String,
    /// File name inside the log's image folder.
    pub(crate) file: String,
    pub(crate) bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) camera: Option<Camera>,
}

/// Skinned or rigid models on one skeleton and the clip pose they showed,
/// as `steelgum_render` and `steelgum_animation_strip` name them.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StudioSubject {
    /// The first asset's skin is the skeleton the others bind to.
    pub(crate) assets: Vec<StudioAsset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) clip: Option<StudioClip>,
    /// Seconds into the clip.
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub(crate) time: f32,
    /// The clip played on the spot, without root motion.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) in_place: bool,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StudioAsset {
    pub(crate) path: PathBuf,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) hide_joints: Vec<String>,
}

/// A `.clip.json` file, or an animation in a GLB (the first asset's when no asset is named).
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StudioClip {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) file: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) animation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) asset: Option<PathBuf>,
}

fn is_zero_time(time: &f32) -> bool {
    *time == 0.
}

/// A world-space camera pose. Exactly one of the two projections is set.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Camera {
    pub(crate) eye: [f32; 3],
    pub(crate) target: [f32; 3],
    pub(crate) up: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) vertical_fov_degrees: Option<f32>,
    /// Visible height in metres of an orthographic view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) orthographic_height: Option<f32>,
}

impl Camera {
    fn validate(&self) -> Result<()> {
        let finite = self
            .eye
            .iter()
            .chain(&self.target)
            .chain(&self.up)
            .chain(&self.vertical_fov_degrees)
            .chain(&self.orthographic_height)
            .all(|value| value.is_finite());
        ensure!(finite, "camera values must be finite");
        ensure!(
            self.vertical_fov_degrees.is_some() != self.orthographic_height.is_some(),
            "a camera needs exactly one of vertical_fov_degrees and orthographic_height"
        );
        Ok(())
    }
}

/// A worktree's whole log as one document: the header line's fields and
/// the entries on the lines after it.
#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ActivityLog {
    kind: String,
    version: u32,
    entries: Vec<Entry>,
}

impl EngineKind for ActivityLog {
    const ID: KindId = KindId::new("steelgum.agent-activity");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Agent activity log";
    const DESCRIPTION: &'static str = "What agents did through Steelgum's MCP tools in one worktree: a header line, then one JSON entry per tool call.";
    const LOCATION: Location =
        Location::UserState("Steelgum's state folder, agent-activity-v3/<worktree>.jsonl");
    const SCOPE: Scope = Scope::PerUser;
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        // Version 2 adds only the header line the registry's fields become.
        vec![Migration {
            from: 1,
            upgrade: |_, _| Ok(()),
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let previous = index.checked_sub(1).map(|previous| &self.entries[previous]);
            if let Err(error) = validate(entry, previous) {
                problems.push(Problem {
                    pointer: format!("/entries/{index}"),
                    message: format!("{error:#}"),
                });
            }
        }
        problems
    }

    /// Per-user state names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

impl ActivityLog {
    fn new(entries: Vec<Entry>) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            entries,
        }
    }

    /// The header line, then one line per entry.
    fn encode(&self) -> serde_json::Result<Vec<u8>> {
        let mut text = serde_json::to_vec(&json!({"kind": self.kind, "version": self.version}))?;
        text.push(b'\n');
        for entry in &self.entries {
            serde_json::to_writer(&mut text, entry)?;
            text.push(b'\n');
        }
        Ok(text)
    }
}

/// What a tool call reports, before it gets a place in the log.
#[derive(Debug, Default)]
pub(crate) struct NewEntry {
    pub(crate) tool: String,
    pub(crate) summary: String,
    pub(crate) error: Option<String>,
    pub(crate) scene: Option<PathBuf>,
    pub(crate) objects: Vec<String>,
    pub(crate) images: Vec<NewImage>,
    pub(crate) studio: Option<StudioSubject>,
}

/// An image a tool saved, to copy into the log.
#[derive(Debug)]
pub(crate) struct NewImage {
    pub(crate) name: String,
    pub(crate) source: PathBuf,
    pub(crate) camera: Option<Camera>,
}

/// A worktree's log, newest entry last.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Log {
    pub(crate) entries: Vec<Entry>,
    images: PathBuf,
}

impl Log {
    pub(crate) fn image_path(&self, image: &Image) -> PathBuf {
        self.images.join(&image.file)
    }
}

#[derive(Clone, Copy)]
struct Limits {
    keep: usize,
    image_bytes: u64,
}

const LIMITS: Limits = Limits {
    keep: KEEP,
    image_bytes: MAX_IMAGE_BYTES,
};

/// Append one entry to a worktree's log, copying its images beside it.
///
/// Returns the images that could not be copied; the entry is logged without them.
pub(crate) fn record(
    state: &Path,
    worktree: &Path,
    session: &Session,
    entry: NewEntry,
) -> Result<Vec<String>> {
    record_with(state, worktree, session, entry, LIMITS)
}

fn record_with(
    state: &Path,
    worktree: &Path,
    session: &Session,
    new: NewEntry,
    limits: Limits,
) -> Result<Vec<String>> {
    let path = log_path(state, worktree)?;
    let image_directory = images_directory(&path);
    fs::create_dir_all(&image_directory)
        .with_context(|| format!("Could not create {}", image_directory.display()))?;
    let _lock = lock(&path)?;
    let mut entries = read_entries(&path)?;
    let seq = entries.last().map_or(1, |entry| entry.seq + 1);
    let (images, image_errors) = images::copy(&image_directory, seq, new.images);
    let mut seen = std::collections::HashSet::new();
    let objects: Vec<_> = new
        .objects
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .take(MAX_OBJECTS)
        .collect();
    let entry = Entry {
        seq,
        at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        session: session.clone(),
        tool: new.tool,
        summary: new.summary,
        error: new.error.map(|error| truncate(&error, MAX_ERROR_CHARS)),
        scene: new.scene,
        objects,
        images,
        studio: new.studio,
        pruned_images: 0,
    };
    entries.push(entry);
    let start = entries.len().saturating_sub(limits.keep);
    entries.drain(..start);
    images::cap(&mut entries, limits.image_bytes);
    let log = ActivityLog::new(entries);
    steelgum::file_edit::replace_local_state(&path, &log.encode()?)
        .with_context(|| format!("Could not save {}", path.display()))?;
    images::remove_unreferenced(&image_directory, &log.entries)?;
    Ok(image_errors)
}

/// Hold the log's lock. Readers take it too, because reading an older log
/// writes it back upgraded.
fn lock(path: &Path) -> Result<fs::File> {
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)
            .with_context(|| format!("Could not create {}", directory.display()))?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .context("Could not open the agent activity lock")?;
    lock.lock()
        .context("Could not lock the agent activity log")?;
    Ok(lock)
}

/// Read a worktree's log. A missing log is empty.
pub(crate) fn read_log(state: &Path, worktree: &Path) -> Result<Log> {
    let path = log_path(state, worktree)?;
    let _lock = lock(&path)?;
    Ok(Log {
        entries: read_entries(&path)?,
        images: images_directory(&path),
    })
}

/// The entries of a log, upgrading an older log and writing it back.
fn read_entries(path: &Path) -> Result<Vec<Entry>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {}", path.display()));
        }
    };
    ensure!(
        text.len() as u64 <= MAX_LOG_BYTES,
        "{} exceeds the agent activity size limit",
        path.display()
    );
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let value: Value = serde_json::from_str(line)
            .with_context(|| format!("{} line {}", path.display(), index + 1))?;
        lines.push(value);
    }
    // Version 1 has no header line; entries never have a `kind` field.
    let mut document = match lines.first() {
        Some(Value::Object(header)) if header.contains_key("kind") => header.clone(),
        _ => Map::new(),
    };
    let entries = lines.split_off(usize::from(!document.is_empty()));
    document.insert("entries".into(), Value::Array(entries));
    let kind = crate::local_kinds::kind::<ActivityLog>()?;
    let log = per_user::load(kind, path, Value::Object(document), ActivityLog::encode)?;
    Ok(log.document.entries)
}

fn validate(entry: &Entry, previous: Option<&Entry>) -> Result<()> {
    if let Some(previous) = previous {
        ensure!(
            entry.seq > previous.seq,
            "entry {} follows entry {}; sequence numbers must increase",
            entry.seq,
            previous.seq
        );
    }
    if let Some(agent) = &entry.session.agent {
        validate_agent_label(agent)?;
    }
    for image in &entry.images {
        ensure!(
            images::valid_file_name(&image.file),
            "image file {:?} is not a log image name",
            image.file
        );
        if let Some(camera) = &image.camera {
            camera
                .validate()
                .with_context(|| format!("image {:?}", image.name))?;
        }
    }
    Ok(())
}

/// The schema of the `agent` argument every tool accepts.
pub(crate) fn agent_schema() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": MAX_AGENT_LABEL_CHARS,
        "description": "Optional name for the agent making this call, such as \"groundsector-1a/roof-check\". Subagents that share one Steelgum MCP server should each pass their own, so the person watching Steelgum's Agents panel can tell them apart. It does not change what the tool does."
    })
}

/// Remove and check the `agent` argument before the tool reads its arguments.
pub(crate) fn take_agent(arguments: &mut Map<String, Value>) -> Result<Option<String>> {
    match arguments.remove(AGENT_ARGUMENT) {
        None => Ok(None),
        Some(Value::String(label)) => {
            validate_agent_label(&label)?;
            Ok(Some(label))
        }
        Some(_) => anyhow::bail!("agent must be a string"),
    }
}

/// The tool argument a subagent uses to name itself in the activity log.
pub(crate) const AGENT_ARGUMENT: &str = "agent";

/// Check an agent label from a tool call or the log.
pub(crate) fn validate_agent_label(label: &str) -> Result<()> {
    let length = label.chars().count();
    if length == 0 || length > MAX_AGENT_LABEL_CHARS {
        bail!("agent must be 1 to {MAX_AGENT_LABEL_CHARS} characters");
    }
    ensure!(
        !label.chars().any(char::is_control),
        "agent must not contain control characters"
    );
    Ok(())
}

/// The log file for a worktree, which the editor watches for changes.
pub(crate) fn log_path(state: &Path, worktree: &Path) -> Result<PathBuf> {
    ensure!(
        worktree.is_absolute(),
        "Agent activity needs an absolute worktree path"
    );
    let key = format!(
        "{:x}",
        Sha256::digest(worktree.as_os_str().as_encoded_bytes())
    );
    Ok(state.join(DIRECTORY).join(format!("{key}.jsonl")))
}

fn images_directory(log: &Path) -> PathBuf {
    log.with_extension("images")
}

fn truncate(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}
