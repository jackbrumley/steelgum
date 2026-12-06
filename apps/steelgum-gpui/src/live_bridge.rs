//! Local request/reply transport between a running editor and a stdio agent.

mod activity;
mod authoring_tools;
pub(crate) mod cli;
pub(crate) mod client;
mod editor_tools;
mod mcp;
pub(crate) mod project_root;
mod project_tools;
pub(crate) mod window_project;

pub(crate) use authoring_tools::scene_ops_reply;
pub(crate) use mcp::ACCESS_OFF;
pub(crate) use project_tools::reference_tools;

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use gpui::Task;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use steelgum_platform::error_chain::ErrorChain;
use tempfile::TempDir;

/// Large enough for a batch of a few hundred scene operations.
pub(super) const MAX_REQUEST_BYTES: u64 = 512 * 1024;
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const EDITOR_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// The live request set an open window understands, reported by its status.
/// Version 2 replaced single-object edits with scene batches. Version 3 added
/// editor commands and window captures. Version 4 wraps each query in a
/// [`Request`] that names the project the sender expects.
pub(crate) const WINDOW_PROTOCOL: u64 = 4;

const ENDPOINT: &str = "live-editor.json";
const SESSION_PREFIX: &str = "live-editor-";
const REQUEST_PREFIX: &str = "request-";
const REQUEST: &str = "request.json";
const PROCESSING: &str = "processing.json";
const RESPONSE: &str = "response.json";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Revision {
    Before,
    After,
}

/// One live request: a query and the project folder its sender acts on.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub(crate) query: Query,
    /// The canonical project root the sender acts on, such as the MCP
    /// session's project. The window refuses, in the same step that handles
    /// the query, a query that would act on another project. `None`, from
    /// the `steelgum --live` command line, accepts whichever project is open.
    pub(crate) expected_project: Option<PathBuf>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Query {
    Status,
    ListObjects,
    /// Apply a batch of scene operations through the open window, so the
    /// change enters its Undo history. `ops` holds `steelgum::scene_ops::SceneOp`s.
    EditScene {
        worktree: PathBuf,
        scene: PathBuf,
        expected_sha256: String,
        ops: Value,
    },
    Capture {
        object_id: Option<String>,
        revision: Option<Revision>,
    },
    /// List the editor command registry with each command's enabled state.
    ListCommands,
    /// Run one editor command by its stable ID and report the window state.
    RunCommand {
        id: String,
        #[serde(default)]
        arguments: Map<String, Value>,
    },
    /// Capture the whole editor window, or one panel of it, as drawn on screen.
    CaptureWindow {
        panel: Option<EditorPanel>,
    },
}

/// A region of the editor window that a window capture can crop to.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EditorPanel {
    /// The top bar with the project menu, history and Play controls.
    Toolbar,
    /// The tool menu on the left.
    Navigation,
    /// The centre: the scene with its toolbars, the play session or the
    /// welcome page, with the Properties pane that floats over it.
    Workspace,
    /// The 3D or 2D scene viewport alone, without its toolbars or the
    /// Properties pane over it.
    Scene,
    /// The Properties pane on the right.
    Properties,
    /// The Asset Studio's live view, inspector and transport, in the centre
    /// while the Asset Studio is open.
    AssetStudio,
}

impl EditorPanel {
    pub(crate) const ALL: [Self; 6] = [
        Self::Toolbar,
        Self::Navigation,
        Self::Workspace,
        Self::Scene,
        Self::Properties,
        Self::AssetStudio,
    ];

    /// The panel's position in [`Self::ALL`], which lists the panels in
    /// declaration order.
    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Toolbar => "toolbar",
            Self::Navigation => "navigation",
            Self::Workspace => "workspace",
            Self::Scene => "scene",
            Self::Properties => "properties",
            Self::AssetStudio => "asset_studio",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|panel| panel.name() == name)
    }
}

#[derive(Deserialize, Serialize)]
struct Endpoint {
    directory: PathBuf,
}

#[derive(Deserialize, Serialize)]
struct Response {
    result: Result<Value, String>,
}

pub(crate) struct Bridge {
    // Drop the polling task before removing its private request directory.
    _task: Task<()>,
    _directory: TempDir,
}

pub(crate) struct Session {
    directory: TempDir,
}

impl Session {
    pub(crate) fn start(state: &Path) -> Result<Self> {
        fs::create_dir_all(state)?;
        let state = state.canonicalize()?;
        let temporary = std::env::temp_dir().canonicalize()?;
        let directory = private_directory(&temporary, SESSION_PREFIX)?;
        write_json(
            &state.join(ENDPOINT),
            &Endpoint {
                directory: directory.path().to_owned(),
            },
        )?;
        Ok(Self { directory })
    }

    pub(crate) fn path(&self) -> &Path {
        self.directory.path()
    }

    pub(crate) fn attach(self, task: Task<()>) -> Bridge {
        Bridge {
            _task: task,
            _directory: self.directory,
        }
    }
}

pub(crate) struct Incoming {
    directory: PathBuf,
    pub(crate) request: Request,
}

impl Incoming {
    pub(crate) fn respond(self, result: Result<Value, String>) -> Result<()> {
        write_response(&self.directory, result)
    }
}

/// Answer the request in `directory`.
fn write_response(directory: &Path, result: Result<Value, String>) -> Result<()> {
    let path = directory.join(RESPONSE);
    let mut response = Response { result };
    let mut bytes = serde_json::to_vec(&response)?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        response.result = Err("The live editor response exceeds the size limit.".to_owned());
        bytes = serde_json::to_vec(&response)?;
    }
    // A request can disappear when the invoking client times out or exits.
    match write_bytes(&path, &bytes) {
        Err(error)
            if error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) =>
        {
            Ok(())
        }
        result => result,
    }
}

pub(crate) fn take_requests(session: &Path) -> Result<Vec<Incoming>> {
    let mut requests = Vec::new();
    for entry in fs::read_dir(session)? {
        let entry = entry?;
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(REQUEST_PREFIX)
            || !entry.file_type()?.is_dir()
        {
            continue;
        }
        let directory = entry.path();
        let ready = directory.join(REQUEST);
        let processing = directory.join(PROCESSING);
        match fs::rename(ready, &processing) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        }
        match read_json(&processing, MAX_REQUEST_BYTES) {
            Ok(request) => requests.push(Incoming { directory, request }),
            Err(error) => write_response(
                &directory,
                Err(format!(
                    "Invalid live editor request: {}",
                    ErrorChain(error.as_ref())
                )),
            )?,
        }
        if requests.len() == 16 {
            break;
        }
    }
    Ok(requests)
}

fn private_directory(parent: &Path, prefix: &str) -> std::io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(parent)
}

fn read_json<T: DeserializeOwned>(path: &Path, limit: u64) -> Result<T> {
    let file = File::open(path)?;
    ensure!(
        file.metadata()?.is_file(),
        "Expected a regular request file."
    );
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Live editor message exceeds the size limit."
    );
    Ok(serde_json::from_slice(&bytes)?)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    write_bytes(path, &serde_json::to_vec(value)?)
}

fn write_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    steelgum::file_edit::replace_local_state(path, bytes)
        .with_context(|| format!("Could not write {}", path.display()))
}

/// The tool definitions the MCP worker lists, for the capability coverage test.
#[cfg(test)]
pub(crate) fn tool_definitions() -> Vec<Value> {
    match mcp::tools() {
        Value::Array(tools) => tools,
        _ => unreachable!("tool definitions form an array"),
    }
}

/// Serve MCP over stdio. Project tools use `project`, or the current folder.
pub(crate) fn run_mcp(project: Option<PathBuf>) -> Result<()> {
    mcp::run(project)
}
