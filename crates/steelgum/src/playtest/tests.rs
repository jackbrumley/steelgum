use super::*;

#[cfg(target_os = "linux")]
#[test]
fn retains_a_failing_report_and_reviews_only_the_tested_revision() -> Result<(), PlaytestError> {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    const DEMO: &str = include_str!("../../../../examples/door-game/scenes/room.json");

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let write = |path: &str, bytes: &[u8]| std::fs::write(root.join(path), bytes).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .unwrap();
        assert!(status.success(), "Git fixture setup failed");
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Steelgum test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "--allow-empty",
        "-qm",
        "Test",
    ]);
    std::fs::create_dir(root.join("playtests")).unwrap();
    write(
        "playtests/route.json",
        br#"{"scene":"test.json","expected_trigger":"plate","expected_door":"door"}"#,
    );
    write("test.json", DEMO.as_bytes());
    let executable = root.join("runner");
    write("runner", b"#!/bin/sh\ncat report.json\nexit $(cat code)\n");
    write("code", b"1");
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let runner = Executable::Built(executable);
    let route = Path::new("playtests/route.json");
    let scene_sha256 = fingerprint(DEMO.as_bytes());
    for (reported, expects_review) in [(scene_sha256.as_str(), true), ("outdated", false)] {
        let report = serde_json::json!({
            "scene_sha256": reported, "ticks": 5, "goal_reached": false, "events": []
        });
        write("report.json", &serde_json::to_vec(&report).unwrap());
        let outcome = run(root, &runner, route, false, false, &JobControl::default())?
            .expect("the fixture reports before it exits");
        assert!(!outcome.result.passed);
        assert_eq!(outcome.result.inspect, "plate");
        assert_eq!(outcome.reviewed.is_some(), expects_review);
        assert!(outcome.result.route_sha256.is_some());
    }
    write(
        "playtests/route.json",
        br#"{"scene":"test.json","training":{}}"#,
    );
    let report = serde_json::json!({
        "scene_sha256": scene_sha256, "ticks": 5, "goal_reached": false, "events": [],
        "assertions": [{
            "id": "target", "label": "Hit the target", "passed": false,
            "detail": "Expected a hit", "scene": "test.json", "object": "plate"
        }]
    });
    write("report.json", &serde_json::to_vec(&report).unwrap());
    let outcome = run(root, &runner, route, false, false, &JobControl::default())?
        .expect("the assertion route reports before it exits");
    assert_eq!(outcome.result.inspect, "plate");
    assert!(outcome.reviewed.is_some());
    assert!(!outcome.result.passed);

    // A report that disagrees with the exit code is not trusted.
    write("code", b"0");
    let error = run(root, &runner, route, false, false, &JobControl::default())
        .err()
        .expect("a failed report with a passing exit fails");
    assert!(
        error.to_string().contains("says the route failed"),
        "{error}"
    );

    write("code", b"2");
    let error = run(root, &runner, route, false, false, &JobControl::default())
        .err()
        .expect("a runner that could not run fails");
    assert!(error.to_string().contains("could not run"), "{error}");

    write("code", b"1");
    write("report.json", b"");
    let error = run(root, &runner, route, false, false, &JobControl::default())
        .err()
        .expect("a runner without a report fails");
    assert!(error.to_string().contains("produced no report"));
    Ok(())
}

#[test]
fn discovers_sorted_route_files_and_ignores_subfolders() -> Result<(), PlaytestError> {
    let project = tempfile::tempdir().unwrap();
    let playtests = project.path().join("playtests");
    std::fs::create_dir_all(playtests.join("assets.json")).unwrap();
    std::fs::write(playtests.join("second.json"), "{}").unwrap();
    std::fs::write(playtests.join("first.json"), "{}").unwrap();
    std::fs::write(playtests.join("readme.txt"), "").unwrap();
    assert_eq!(
        routes(project.path())?,
        [
            PathBuf::from("playtests/first.json"),
            PathBuf::from("playtests/second.json")
        ]
    );
    assert!(routes(&project.path().join("missing"))?.is_empty());
    Ok(())
}

#[test]
fn recorded_runs_serialize_in_the_agent_result_shape() {
    let result: RunResult = serde_json::from_value(serde_json::json!({
        "route": "playtests/test.json", "scene": "scene.json", "passed": false,
        "report": {"scene_sha256": "sha", "ticks": 5, "goal_reached": false, "events": []},
        "expected_event": false, "expected_trigger": "", "expected_door": "",
        "inspect": "plate", "inspect_scene": "scene.json"
    }))
    .unwrap();
    let recorded = RecordedRun {
        passed: false,
        result,
        log: "Running playtest".into(),
        history: HistorySave::Saved("runs/1.run".into()),
    };
    let value = serde_json::to_value(&recorded).unwrap();
    assert_eq!(value["passed"], false);
    assert_eq!(value["result"]["route"], "playtests/test.json");
    assert_eq!(value["history"]["saved"], "runs/1.run");
}
