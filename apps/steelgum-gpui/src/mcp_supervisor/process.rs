//! Runs the relay against real stdio and worker processes.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result};
use serde_json::{Value, json};

use super::relay::{Host, Relay};
use super::server_tool::{Change, Engine, Project};
use super::watch::{Fingerprint, Watch};
use super::{CLIENT_PID_ENV, Options, WORKER_ENV, worktree_binary};
use crate::live_bridge::{ACCESS_OFF, MAX_REQUEST_BYTES};
use crate::settings::Settings;
use steelgum_platform::error_chain::ErrorChain;

/// How often the supervisor checks the watched binary.
const WATCH_INTERVAL: Duration = Duration::from_millis(500);
/// How long a stopped worker may take to finish before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// How long an exited worker's last output may take to arrive.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

enum Event {
    Client(Vec<u8>),
    ClientClosed,
    ClientTooLarge,
    Worker(u64, Vec<u8>),
    WorkerExited(u64, String),
}

pub(super) fn supervise(options: Options) -> Result<()> {
    let (events, incoming) = mpsc::channel();
    let own_binary = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .context("Could not find the Steelgum executable")?;
    let mut host = ProcessHost {
        own_binary,
        engine: options.engine.unwrap_or(Engine::Own),
        configured_project: options.project,
        project: Project::Configured,
        client_pid: client_pid(),
        events: events.clone(),
        output: io::stdout(),
        worker: None,
        next_generation: 1,
        watch: None,
        #[cfg(windows)]
        launch_directory: tempfile::Builder::new()
            .prefix("steelgum-mcp-")
            .tempdir()
            .context("Could not create a folder for MCP worker copies")?,
    };
    thread::spawn(move || read_client(&events));
    let mut relay = Relay::default();
    relay.start(&mut host)?;
    run(&mut relay, &mut host, &incoming)?;
    if let Some(worker) = host.worker.take() {
        let generation = worker.generation;
        worker.stop();
        // Let the worker finish, so a Windows copy can be removed.
        let deadline = Instant::now() + STOP_GRACE + OUTPUT_GRACE;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match incoming.recv_timeout(left) {
                Ok(Event::WorkerExited(exited, _)) if exited == generation => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    }
    Ok(())
}

fn run(relay: &mut Relay, host: &mut ProcessHost, incoming: &Receiver<Event>) -> Result<()> {
    // After the client closes its input, finish the requests it already sent.
    let mut closing = false;
    loop {
        match incoming.recv_timeout(WATCH_INTERVAL) {
            Ok(Event::Client(line)) => relay.client_line(host, line)?,
            Ok(Event::ClientClosed) => closing = true,
            Ok(Event::ClientTooLarge) => {
                let error = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {"code": -32600, "message": "MCP message exceeds the size limit"}
                });
                return host.to_client(&serde_json::to_vec(&error)?);
            }
            Ok(Event::Worker(generation, line)) => relay.worker_line(host, generation, line)?,
            Ok(Event::WorkerExited(generation, status)) => {
                relay.worker_exited(host, generation, &status)?;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if closing && relay.idle() {
            return Ok(());
        }
        if host.watch.as_mut().is_some_and(Watch::changed) {
            relay.binary_changed(host)?;
        }
    }
}

/// Read the agent's messages, one JSON-RPC message per line.
fn read_client(events: &Sender<Event>) {
    let mut input = io::stdin().lock();
    loop {
        let mut line = Vec::new();
        let read = (&mut input)
            .take(MAX_REQUEST_BYTES + 1)
            .read_until(b'\n', &mut line);
        let event = match read {
            Ok(0) => Event::ClientClosed,
            Ok(count) if count as u64 > MAX_REQUEST_BYTES => Event::ClientTooLarge,
            Ok(_) if line.trim_ascii().is_empty() => continue,
            Ok(_) => Event::Client(trim_line(line)),
            Err(error) => {
                steelgum_platform::log::error(format_args!(
                    "steelgum mcp: could not read from the MCP client: {}",
                    ErrorChain(&error)
                ));
                Event::ClientClosed
            }
        };
        let last = !matches!(event, Event::Client(_));
        if events.send(event).is_err() || last {
            return;
        }
    }
}

fn trim_line(mut line: Vec<u8>) -> Vec<u8> {
    while line
        .last()
        .is_some_and(|byte| matches!(byte, b'\n' | b'\r'))
    {
        line.pop();
    }
    line
}

struct ProcessHost {
    own_binary: PathBuf,
    engine: Engine,
    /// The `--project` the supervisor started with, passed on unresolved so
    /// the worker reports a problem with it on each project tool call.
    configured_project: Option<PathBuf>,
    /// The session's project folder. Every new worker serves it.
    project: Project,
    client_pid: Option<u32>,
    events: Sender<Event>,
    output: io::Stdout,
    worker: Option<RunningWorker>,
    next_generation: u64,
    watch: Option<Watch>,
    /// Windows locks a running executable, so workers run from copies here
    /// and Cargo can still replace the build.
    #[cfg(windows)]
    launch_directory: tempfile::TempDir,
}

struct RunningWorker {
    generation: u64,
    pid: u32,
    stdin: ChildStdin,
    stopping: Arc<AtomicBool>,
    binary: PathBuf,
    launched: PathBuf,
    built: Fingerprint,
    engine: Engine,
}

impl RunningWorker {
    /// Close the worker's input so it finishes and exits; its waiter kills
    /// it if it lingers. Its exit event is then ignored as a replaced worker.
    fn stop(self) {
        self.stopping.store(true, Ordering::Relaxed);
        drop(self.stdin);
    }
}

impl ProcessHost {
    /// `project` with a chosen folder resolved to its canonical root, and
    /// the `--project` folder a worker for it gets. A chosen folder must be a
    /// valid project, so a bad switch keeps the running worker.
    fn resolve_project(&self, project: Project) -> Result<(Project, Option<PathBuf>)> {
        match project {
            Project::Configured => Ok((Project::Configured, self.configured_project.clone())),
            Project::Folder(folder) => {
                let root = crate::live_bridge::project_root::resolve(&folder)
                    .context("Could not switch the MCP session's project")?;
                Ok((Project::Folder(root.clone()), Some(root)))
            }
        }
    }

    /// The session's project root, or why it has none.
    fn project_report(&self) -> Value {
        let folder = match &self.project {
            Project::Folder(folder) => Ok(folder.clone()),
            Project::Configured => self.configured_project.clone().map_or_else(
                || std::env::current_dir().context("Could not read the supervisor's folder"),
                Ok,
            ),
        };
        let switched = matches!(self.project, Project::Folder(_));
        match folder.and_then(|folder| crate::live_bridge::project_root::resolve(&folder)) {
            Ok(root) => json!({"root": root, "switched": switched}),
            Err(failure) => json!({
                "root": null,
                "switched": switched,
                "problem": ErrorChain(failure.as_ref()).to_string(),
            }),
        }
    }

    fn binary(&self, engine: &Engine) -> Result<PathBuf> {
        match engine {
            Engine::Own => Ok(self.own_binary.clone()),
            Engine::Worktree(worktree) => worktree_binary(worktree),
        }
    }

    /// The file the worker runs. On Windows this is a copy, as `cargo dev` does.
    fn launch_path(&self, binary: &Path, generation: u64) -> Result<PathBuf> {
        #[cfg(windows)]
        {
            let copy = self
                .launch_directory
                .path()
                .join(format!("steelgum-gpui-{generation}.exe"));
            std::fs::copy(binary, &copy).with_context(|| {
                format!("Could not copy {} to {}", binary.display(), copy.display())
            })?;
            Ok(copy)
        }
        #[cfg(not(windows))]
        {
            let _ = generation;
            Ok(binary.to_owned())
        }
    }
}

impl Host for ProcessHost {
    fn to_client(&mut self, message: &[u8]) -> Result<()> {
        let mut output = self.output.lock();
        output.write_all(message)?;
        output.write_all(b"\n")?;
        output.flush()?;
        Ok(())
    }

    fn to_worker(&mut self, message: &[u8]) -> Result<()> {
        let worker = self.worker.as_mut().context("No MCP worker is running")?;
        worker.stdin.write_all(message)?;
        worker.stdin.write_all(b"\n")?;
        worker.stdin.flush()?;
        Ok(())
    }

    fn start_worker(&mut self, change: Change) -> Result<u64> {
        let engine = change.engine.unwrap_or_else(|| self.engine.clone());
        let (project, project_folder) =
            self.resolve_project(change.project.unwrap_or_else(|| self.project.clone()))?;
        let binary = self.binary(&engine)?;
        let built = Fingerprint::read(&binary)
            .with_context(|| format!("Could not read {}", binary.display()))?;
        let generation = self.next_generation;
        self.next_generation += 1;
        let launched = self.launch_path(&binary, generation)?;
        let mut command = Command::new(&launched);
        command.arg("--mcp");
        if let Some(folder) = &project_folder {
            command.arg("--project").arg(folder);
        }
        command
            .env(WORKER_ENV, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(pid) = self.client_pid {
            command.env(CLIENT_PID_ENV, pid.to_string());
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("Could not start the MCP worker {}", launched.display()))?;
        let stdin = child.stdin.take().context("MCP worker input unavailable")?;
        let stdout = child
            .stdout
            .take()
            .context("MCP worker output unavailable")?;
        if let Some(previous) = self.worker.take() {
            previous.stop();
        }
        let stopping = Arc::new(AtomicBool::new(false));
        let (output_done, output_finished) = mpsc::channel();
        let events = self.events.clone();
        thread::spawn(move || read_worker(generation, stdout, &events, &output_done));
        let pid = child.id();
        let waiter = Waiter {
            generation,
            child,
            stopping: Arc::clone(&stopping),
            events: self.events.clone(),
            output_finished,
            copy: (launched != binary).then(|| launched.clone()),
        };
        thread::spawn(move || waiter.wait());
        self.watch = Some(Watch::new(binary.clone(), built.clone()));
        self.worker = Some(RunningWorker {
            generation,
            pid,
            stdin,
            stopping,
            binary,
            launched,
            built,
            engine: engine.clone(),
        });
        self.engine = engine;
        self.project = project;
        Ok(generation)
    }

    fn check_access(&self) -> Result<()> {
        let path = Settings::path()?;
        anyhow::ensure!(Settings::agent_access(&path)?.mcp_enabled, ACCESS_OFF);
        Ok(())
    }

    fn report(&self) -> Value {
        let worker = self.worker.as_ref().map(|worker| {
            let mut report = json!({
                "pid": worker.pid,
                "generation": worker.generation,
                "binary": worker.binary,
                "built_at": worker.built.modified_rfc3339(),
                "engine_worktree": engine_worktree(&worker.engine),
            });
            if worker.launched != worker.binary {
                report["running_copy"] = json!(worker.launched);
            }
            report
        });
        json!({
            "supervisor": {
                "pid": std::process::id(),
                "binary": self.own_binary,
                "commit": super::BUILD_COMMIT,
                "version": env!("CARGO_PKG_VERSION"),
            },
            "client_pid": self.client_pid,
            "engine_worktree": engine_worktree(&self.engine),
            "project": self.project_report(),
            "configured_project": self.configured_project,
            "watching": self.watch.as_ref().map(Watch::binary),
            "worker": worker,
        })
    }

    fn log(&mut self, message: &str) {
        steelgum_platform::log::warn(format_args!("steelgum mcp: {message}"));
    }
}

fn engine_worktree(engine: &Engine) -> Option<&Path> {
    match engine {
        Engine::Own => None,
        Engine::Worktree(path) => Some(path),
    }
}

fn read_worker(generation: u64, stdout: impl Read, events: &Sender<Event>, done: &Sender<()>) {
    for line in BufReader::new(stdout).split(b'\n') {
        let line = match line {
            Ok(line) => trim_line(line),
            Err(error) => {
                steelgum_platform::log::error(format_args!(
                    "steelgum mcp: could not read from MCP worker {generation}: {}",
                    ErrorChain(&error)
                ));
                break;
            }
        };
        if !line.trim_ascii().is_empty() && events.send(Event::Worker(generation, line)).is_err() {
            break;
        }
    }
    // The waiter reports the exit only after the last output. It may
    // already have given up waiting, which needs no report.
    let _ = done.send(());
}

/// Waits for one worker to exit and reports it after its last output.
struct Waiter {
    generation: u64,
    child: Child,
    stopping: Arc<AtomicBool>,
    events: Sender<Event>,
    output_finished: Receiver<()>,
    /// The Windows copy to remove once the worker exits.
    copy: Option<PathBuf>,
}

impl Waiter {
    fn wait(mut self) {
        let mut stop_requested = None;
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break status.to_string(),
                Ok(None) => {}
                Err(error) => break format!("could not wait for it: {}", ErrorChain(&error)),
            }
            if self.stopping.load(Ordering::Relaxed) {
                let since = *stop_requested.get_or_insert_with(Instant::now);
                if since.elapsed() > STOP_GRACE
                    && let Err(error) = self.child.kill()
                {
                    steelgum_platform::log::error(format_args!(
                        "steelgum mcp: could not stop MCP worker {}: {}",
                        self.generation,
                        ErrorChain(&error)
                    ));
                }
            }
            thread::sleep(Duration::from_millis(100));
        };
        // Output from grandchildren can hold the pipe open, so wait a little.
        // A timeout here only means the pipe is still open.
        let _ = self.output_finished.recv_timeout(OUTPUT_GRACE);
        if let Some(copy) = &self.copy
            && let Err(error) = std::fs::remove_file(copy)
        {
            steelgum_platform::log::warn(format_args!(
                "steelgum mcp: could not remove {}: {}",
                copy.display(),
                ErrorChain(&error)
            ));
        }
        // Sending fails only after the supervisor has stopped listening.
        let _ = self
            .events
            .send(Event::WorkerExited(self.generation, status));
    }
}

/// The process that started the supervisor: the coding agent.
fn client_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(windows)]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let own = Pid::from_u32(std::process::id());
        let mut system = System::new();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[own]),
            ProcessRefreshKind::new(),
        );
        let parent = system.process(own).and_then(|process| process.parent());
        if parent.is_none() {
            steelgum_platform::log::warn(
                "steelgum mcp: could not find the MCP client's process ID",
            );
        }
        parent.map(|pid| pid.as_u32())
    }
}

#[cfg(all(test, unix))]
#[path = "process_tests.rs"]
mod tests;
