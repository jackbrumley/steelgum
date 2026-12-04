//! Local request/reply transport between a running editor and a stdio agent.

mod activity;
mod authoring_tools;
mod editor_tools;
mod mcp;
mod project_tools;

pub(crate) use authoring_tools::scene_ops_reply;
pub(crate) use mcp::ACCESS_OFF;
pub(crate) use project_tools::reference_tools;

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail, ensure};
use gpui::Task;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use steelgum::error_chain::ErrorChain;
use tempfile::TempDir;

/// Large enough for a batch of a few hundred scene operations.
pub(super) const MAX_REQUEST_BYTES: u64 = 512 * 1024;
const MAX_RESPONSE_BYTES: u64 = 8 * 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const EDITOR_POLL_INTERVAL: Duration = Duration::from_millis(250);

/// The live request set an open window understands, reported by its status.
/// Version 2 replaced single-object edits with scene batches. Version 3 added
/// editor commands and window captures.
pub(crate) const WINDOW_PROTOCOL: u64 = 3;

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
    pub(crate) query: Query,
}

impl Incoming {
    pub(crate) fn respond(self, result: Result<Value, String>) -> Result<()> {
        let path = self.directory.join(RESPONSE);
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
            Ok(query) => requests.push(Incoming { directory, query }),
            Err(error) => {
                Incoming {
                    directory,
                    query: Query::Status,
                }
                .respond(Err(format!(
                    "Invalid live editor request: {}",
                    ErrorChain(error.as_ref())
                )))?;
            }
        }
        if requests.len() == 16 {
            break;
        }
    }
    Ok(requests)
}

const NOT_RUNNING: &str = "Open a Steelgum window before using the live tools.";

fn query_live(query: Query) -> Result<Value> {
    let state = crate::user_dirs::state().context("No Steelgum state directory is available")?;
    query_at(&state, query)
}

pub(crate) fn query_at(state: &Path, query: Query) -> Result<Value> {
    query_window_at(state, query)?.context(NOT_RUNNING)
}

/// Ask the newest open window, or return `None` when no Steelgum window is running.
pub(crate) fn query_window_at(state: &Path, query: Query) -> Result<Option<Value>> {
    let Some(directory) = open_window(state)? else {
        return Ok(None);
    };
    let timeout = if matches!(query, Query::Capture { .. } | Query::CaptureWindow { .. }) {
        Duration::from_secs(20)
    } else {
        Duration::from_secs(5)
    };
    let request = private_directory(&directory, REQUEST_PREFIX).context(NOT_RUNNING)?;
    write_json(&request.path().join(REQUEST), &query)?;
    let started = Instant::now();
    loop {
        let path = request.path().join(RESPONSE);
        match read_json::<Response>(&path, MAX_RESPONSE_BYTES) {
            Ok(response) => return response.result.map(Some).map_err(anyhow::Error::msg),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
        ensure!(
            directory.is_dir(),
            "The Steelgum window closed before responding."
        );
        ensure!(
            started.elapsed() < timeout,
            "The Steelgum window did not respond in time."
        );
        thread::sleep(POLL_INTERVAL);
    }
}

/// Locate the newest window's request folder. A closed window leaves a stale endpoint.
fn open_window(state: &Path) -> Result<Option<PathBuf>> {
    let missing = |error: &anyhow::Error| {
        error
            .downcast_ref::<std::io::Error>()
            .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
    };
    let Ok(state) = state.canonicalize() else {
        return Ok(None);
    };
    let endpoint: Endpoint = match read_json(&state.join(ENDPOINT), MAX_REQUEST_BYTES) {
        Ok(endpoint) => endpoint,
        Err(error) if missing(&error) => return Ok(None),
        Err(error) => return Err(error.context("Could not read the Steelgum window address")),
    };
    let Ok(directory) = endpoint.directory.canonicalize() else {
        return Ok(None);
    };
    let temporary = std::env::temp_dir().canonicalize()?;
    ensure!(
        directory.parent() == Some(temporary.as_path())
            && directory
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(SESSION_PREFIX)),
        "Invalid Steelgum live editor address."
    );
    Ok(Some(directory))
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

/// `steelgum --live`: run one live query against the open window and print it.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    if let Some(query) = parse_cli(arguments)? {
        println!("{}", serde_json::to_string_pretty(&query_live(query)?)?);
    }
    Ok(())
}

/// The live query a `steelgum --live` command line names, or `None` after
/// printing its help.
pub(crate) fn parse_cli(arguments: &[OsString]) -> Result<Option<Query>> {
    let usage = usage();
    let usage = usage.as_str();
    let utf8 = |argument: &OsString| {
        argument
            .to_str()
            .map(str::to_owned)
            .with_context(|| format!("Expected UTF-8 text, not {}", argument.display()))
    };
    let query = match arguments {
        [argument] if argument == "--help" || argument == "-h" => {
            println!("{usage}");
            return Ok(None);
        }
        [argument] if argument == "status" => Query::Status,
        [argument] if argument == "list-objects" => Query::ListObjects,
        [argument] if argument == "capture" => Query::Capture {
            object_id: None,
            revision: None,
        },
        [argument, id] if argument == "capture" => Query::Capture {
            object_id: Some(
                id.to_str()
                    .context("Expected a UTF-8 object ID")?
                    .to_owned(),
            ),
            revision: None,
        },
        [argument, id, revision] if argument == "capture" => Query::Capture {
            object_id: Some(
                id.to_str()
                    .context("Expected a UTF-8 object ID")?
                    .to_owned(),
            ),
            revision: Some(match revision.to_str() {
                Some("before") => Revision::Before,
                Some("after") => Revision::After,
                _ => bail!("{usage}"),
            }),
        },
        [argument] if argument == "list-commands" => Query::ListCommands,
        [argument, id, rest @ ..] if argument == "run" && rest.len() <= 1 => Query::RunCommand {
            id: utf8(id)?,
            arguments: match rest.first() {
                Some(json) => serde_json::from_str(&utf8(json)?)
                    .context("Command arguments must be a JSON object")?,
                None => Map::new(),
            },
        },
        [argument, panel @ ..] if argument == "capture-window" && panel.len() <= 1 => {
            Query::CaptureWindow {
                panel: match panel.first() {
                    Some(name) => Some(EditorPanel::parse(&utf8(name)?).context(usage.to_owned())?),
                    None => None,
                },
            }
        }
        _ => bail!("{usage}"),
    };
    Ok(Some(query))
}

/// The `--live` help, naming every panel `capture-window` accepts.
fn usage() -> String {
    let panels: Vec<&str> = EditorPanel::ALL.iter().map(|panel| panel.name()).collect();
    format!(
        "Usage: steelgum --live status | list-objects | capture [OBJECT_ID [before|after]] | capture-window [{}] | list-commands | run COMMAND_ID [JSON_ARGUMENTS]",
        panels.join("|")
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn live_help_names_every_capture_panel() {
        let Err(refusal) = parse_cli(&["capture-window".into(), "animation".into()]) else {
            panic!("an unknown panel is refused");
        };
        let help = format!("{refusal:#}");
        for panel in EditorPanel::ALL {
            assert!(help.contains(panel.name()), "{help}");
        }
        assert!(matches!(
            parse_cli(&["capture-window".into(), "asset_studio".into()]),
            Ok(Some(Query::CaptureWindow {
                panel: Some(EditorPanel::AssetStudio)
            }))
        ));
    }

    #[test]
    fn client_reads_a_reply_from_the_active_session() -> Result<()> {
        let state = tempfile::tempdir()?;
        let editor = Session::start(state.path())?;
        thread::scope(|scope| -> Result<()> {
            let client = scope.spawn(|| query_at(state.path(), Query::Status));
            let started = Instant::now();
            loop {
                if let Some(request) = take_requests(editor.path())?.pop() {
                    assert!(matches!(request.query, Query::Status));
                    request.respond(Ok(json!({"project": "Groundsector"})))?;
                    break;
                }
                ensure!(
                    started.elapsed() < Duration::from_secs(2),
                    "Client never sent its request"
                );
                thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(client.join().unwrap()?, json!({"project": "Groundsector"}));
            Ok(())
        })
    }

    #[test]
    fn an_ended_session_is_reported_as_closed() -> Result<()> {
        let state = tempfile::tempdir()?;
        drop(Session::start(state.path())?);
        let error = query_at(state.path(), Query::Status).unwrap_err();
        assert!(error.to_string().contains("Open a Steelgum window"));
        Ok(())
    }
}
