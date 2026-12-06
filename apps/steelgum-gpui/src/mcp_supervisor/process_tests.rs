//! The process host with a shell script for a worker, which records the
//! arguments each worker starts with.

use std::path::Path;

use super::*;

const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732"}"#;

/// A worker that records its arguments and runs until its input closes.
fn script_worker(folder: &Path) -> Result<PathBuf> {
    let script = folder.join("worker.sh");
    steelgum_platform::test_support::write_executable(
        &script,
        "#!/bin/sh\necho \"$@\" >> \"$0.arguments\"\nexec cat > /dev/null\n",
    )?;
    Ok(script)
}

fn host(binary: PathBuf, configured_project: Option<PathBuf>) -> (ProcessHost, Receiver<Event>) {
    let (events, incoming) = mpsc::channel();
    let host = ProcessHost {
        own_binary: binary,
        engine: Engine::Own,
        configured_project,
        project: Project::Configured,
        client_pid: None,
        events,
        output: io::stdout(),
        worker: None,
        next_generation: 1,
        watch: None,
    };
    (host, incoming)
}

/// The argument lines the script recorded, once `count` workers have started.
fn recorded(script: &Path, count: usize) -> Result<Vec<String>> {
    let log = script.with_extension("sh.arguments");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let lines: Vec<String> = std::fs::read_to_string(&log)
            .map(|text| text.lines().map(str::to_owned).collect())
            .unwrap_or_default();
        if lines.len() >= count || Instant::now() > deadline {
            return Ok(lines);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_switched_project_lasts_through_worker_restarts() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let script = script_worker(folder.path())?;
    let worktree = folder.path().join("game-worktree");
    std::fs::create_dir_all(&worktree)?;
    std::fs::write(worktree.join("steelgum.json"), MANIFEST)?;
    let root = worktree.canonicalize()?;
    let (mut host, _incoming) = host(script.clone(), Some(PathBuf::from("../game")));

    // Each worker appends its line itself, so wait for one before starting
    // the next: otherwise two shells race and the lines can swap.
    host.start_worker(Change::default())?;
    recorded(&script, 1)?;
    assert_eq!(host.report()["project"]["switched"], false);
    host.start_worker(Change {
        engine: None,
        project: Some(Project::Folder(worktree.join("."))),
    })?;
    recorded(&script, 2)?;
    // A rebuild or a crash restarts the worker with no change.
    host.start_worker(Change::default())?;
    let expected = format!("--mcp --project {}", root.display());
    assert_eq!(
        recorded(&script, 3)?,
        [
            "--mcp --project ../game",
            expected.as_str(),
            expected.as_str()
        ]
    );
    let report = host.report();
    assert_eq!(report["project"]["root"], json!(root));
    assert_eq!(report["project"]["switched"], true);
    assert_eq!(report["configured_project"], "../game");

    // Returning to the configured project.
    host.start_worker(Change {
        engine: None,
        project: Some(Project::Configured),
    })?;
    assert_eq!(recorded(&script, 4)?[3], "--mcp --project ../game");
    if let Some(worker) = host.worker.take() {
        worker.stop();
    }
    Ok(())
}

#[test]
fn a_folder_that_is_not_a_project_keeps_the_running_worker() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let script = script_worker(folder.path())?;
    let (mut host, _incoming) = host(script.clone(), None);
    host.start_worker(Change::default())?;
    assert_eq!(recorded(&script, 1)?, ["--mcp"]);
    let running = host.worker.as_ref().map(|worker| worker.generation);
    let empty = folder.path().join("empty");
    std::fs::create_dir_all(&empty)?;
    let failure = host
        .start_worker(Change {
            engine: None,
            project: Some(Project::Folder(empty.clone())),
        })
        .unwrap_err();
    let text = ErrorChain(failure.as_ref()).to_string();
    assert!(
        text.contains("Could not switch the MCP session's project")
            && text.contains("has no steelgum.json"),
        "{text}"
    );
    assert_eq!(
        host.worker.as_ref().map(|worker| worker.generation),
        running
    );
    assert_eq!(host.project, Project::Configured);
    if let Some(worker) = host.worker.take() {
        worker.stop();
    }
    Ok(())
}
