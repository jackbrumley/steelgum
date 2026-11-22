use super::*;

#[cfg(target_os = "linux")]
#[test]
fn retains_a_failing_report_and_captures_only_the_tested_revision() -> Result<()> {
    use super::super::Program;
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let git = |args: &[&str]| -> Result<()> {
        ensure!(
            Command::new("git")
                .args(args)
                .current_dir(root)
                .status()?
                .success(),
            "Git fixture setup failed"
        );
        Ok(())
    };
    git(&["init", "-q"])?;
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
    ])?;
    std::fs::create_dir(root.join("playtests"))?;
    std::fs::write(
        root.join("playtests/route.json"),
        r#"{"scene":"test.json","expected_trigger":"plate","expected_door":"door"}"#,
    )?;
    let text = crate::demo()?.after().to_json()?;
    std::fs::write(root.join("test.json"), &text)?;
    let executable = root.join("runner");
    std::fs::write(&executable, "#!/bin/sh\ncat report.json\nexit 1\n")?;
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700))?;
    let fingerprint = format!("{:x}", Sha256::digest(text.as_bytes()));
    for (reported, expects_capture) in [(fingerprint.as_str(), true), ("outdated", false)] {
        std::fs::write(
            root.join("report.json"),
            serde_json::to_vec(&serde_json::json!({
                "scene_sha256": reported, "ticks": 5, "goal_reached": false, "events": []
            }))?,
        )?;
        let runner = Runner {
            program: Program::Installed(executable.clone()),
            worktree: root.to_owned(),
            scene: None,
        };
        let outcome = runner
            .execute_playtest("playtests/route.json".into(), false, &JobControl::default())?
            .context("The fixture stopped before reporting")?;
        assert!(!outcome.result.passed);
        assert_eq!(outcome.result.inspect, "plate");
        assert_eq!(outcome.reviewed.is_some(), expects_capture);
    }
    std::fs::write(
        root.join("playtests/route.json"),
        r#"{"scene":"test.json","training":{}}"#,
    )?;
    std::fs::write(
        root.join("report.json"),
        serde_json::to_vec(&serde_json::json!({
            "scene_sha256": fingerprint, "ticks": 5, "goal_reached": false, "events": [],
            "assertions": [{
                "id": "target", "label": "Hit the target", "passed": false,
                "detail": "Expected a hit", "scene": "test.json", "object": "plate"
            }]
        }))?,
    )?;
    let outcome = Runner {
        program: Program::Installed(executable),
        worktree: root.to_owned(),
        scene: None,
    }
    .execute_playtest("playtests/route.json".into(), false, &JobControl::default())?
    .context("The assertion route stopped before reporting")?;
    assert_eq!(outcome.result.inspect, "plate");
    assert!(outcome.reviewed.is_some());
    assert!(!outcome.result.passed);
    Ok(())
}

#[test]
fn discovers_sorted_route_files_and_ignores_subfolders() -> Result<()> {
    let project = tempfile::tempdir()?;
    let playtests = project.path().join("playtests");
    std::fs::create_dir_all(playtests.join("assets.json"))?;
    std::fs::write(playtests.join("second.json"), "{}")?;
    std::fs::write(playtests.join("first.json"), "{}")?;
    std::fs::write(playtests.join("readme.txt"), "")?;
    assert_eq!(
        routes(project.path())?,
        [
            PathBuf::from("playtests/first.json"),
            PathBuf::from("playtests/second.json")
        ]
    );
    Ok(())
}
