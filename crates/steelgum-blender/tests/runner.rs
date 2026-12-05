//! The runner's process handling, with a fake Blender that speaks the job
//! and result contract (`tests/support/fake_blender.rs`).

use std::path::{Path, PathBuf};

use serde_json::json;
use steelgum::dependencies::{Context, DependencyId, Environment, Overrides, RustPin};
use steelgum::job::JobControl;
use steelgum_blender::{OutputAction, Request, RunError, plan, run};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FAKE: &str = env!("CARGO_BIN_EXE_fake-blender");

struct Project {
    folder: tempfile::TempDir,
    runs: tempfile::TempDir,
    dependencies: Context,
}

/// Look for Blender only at `path`, as if the person set it in Settings → Setup.
fn blender_at(path: &str) -> Context {
    Context {
        environment: Environment::current(),
        overrides: Overrides::from([(DependencyId::Blender, PathBuf::from(path))]),
        rust: RustPin::steelgum(),
    }
}

impl Project {
    /// A project with one recipe, `recipes/test.json`, labelled with the fake's mode.
    fn new(mode: &str, timeout_seconds: u32) -> Result<Self, Box<dyn std::error::Error>> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        std::fs::create_dir_all(root.join("recipes"))?;
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::write(
            root.join("steelgum.json"),
            json!({"version": 1, "name": "Recipes", "scene": "scenes/room.json",
                   "data_documents": [{"id": "test", "label": "Test", "path": "recipes/test.json", "kind": "steelgum.recipe"}]})
                .to_string(),
        )?;
        let recipe = json!({
            "kind": "steelgum.recipe", "version": 1, "label": mode, "timeout_seconds": timeout_seconds,
            "step": {
                "type": "procedural_texture",
                "surface": {"kind": "plane"},
                "material": {"kind": "rubber", "color": [0.1, 0.1, 0.1], "roughness": 0.8, "grain": 0.4},
                "size": 32, "seed": 1,
                "maps": [{"map": "base_color", "output": "assets/rubber/base_color.png"},
                         {"map": "normal", "output": "assets/rubber/normal.png"}]
            }
        });
        std::fs::write(root.join("recipes/test.json"), recipe.to_string())?;
        Ok(Self {
            folder,
            runs: tempfile::tempdir()?,
            dependencies: blender_at(FAKE),
        })
    }

    fn root(&self) -> &Path {
        self.folder.path()
    }

    fn request(&self, overwrite: bool) -> Request<'_> {
        Request {
            root: self.root(),
            recipe: Path::new("recipes/test.json"),
            overwrite,
            dependencies: &self.dependencies,
            runs: self.runs.path(),
        }
    }

    fn output(&self) -> PathBuf {
        self.root().join("assets/rubber/base_color.png")
    }
}

#[test]
fn a_run_publishes_checked_outputs_and_keeps_its_log_and_previews() -> TestResult {
    let project = Project::new("fake: succeed", 60)?;
    let report = run(&project.request(false), &JobControl::default())?;
    assert_eq!(report.plan.step, "procedural_texture");
    assert_eq!(report.blender.version, "5.3.0");
    assert_eq!(report.written.len(), 2);
    assert_eq!(report.written[0].action, OutputAction::Create);
    assert_eq!(
        serde_json::to_value(&report.written[0].facts)?,
        json!({"kind": "image", "size": [32, 32]})
    );
    assert!(project.output().is_file());
    assert!(report.run_folder.join("blender.log").is_file());
    let log = std::fs::read_to_string(report.run_folder.join("blender.log"))?;
    assert!(log.contains("fake blender running"), "{log}");
    assert_eq!(report.captures[0].label, "a preview");
    assert!(report.captures[0].png_path.is_file());
    assert_eq!(report.captures.len(), 3, "the preview and both maps");
    assert_eq!(report.notes, ["fake run"]);

    let again = run(&project.request(false), &JobControl::default()).unwrap_err();
    assert!(matches!(again, RunError::OutputExists { .. }), "{again}");
    let replaced = run(&project.request(true), &JobControl::default())?;
    assert_eq!(replaced.written[0].action, OutputAction::Replace);
    Ok(())
}

#[test]
fn a_dry_plan_lists_outputs_without_blender() -> TestResult {
    let project = Project::new("fake: succeed", 60)?;
    let planned = plan(project.root(), Path::new("recipes/test.json"), false)?;
    let value = serde_json::to_value(&planned)?;
    assert_eq!(value["outputs"][0]["path"], "assets/rubber/base_color.png");
    assert_eq!(value["outputs"][0]["pointer"], "/step/maps/0/output");
    assert_eq!(value["outputs"][0]["action"], "create");
    assert_eq!(
        value["outputs"][0]["format"],
        json!({"kind": "image", "size": [32, 32]})
    );
    assert!(!project.output().exists());
    Ok(())
}

#[test]
fn failures_write_nothing_and_say_why() -> TestResult {
    for (mode, expected) in [
        ("fake: fail", "the mesh has no faces"),
        ("fake: crash", "without a result"),
        ("fake: extra", "assets/surprise.glb"),
    ] {
        let project = Project::new(mode, 60)?;
        let error = run(&project.request(false), &JobControl::default()).unwrap_err();
        let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
        assert!(message.contains(expected), "{mode}: {message}");
        assert!(!project.output().exists(), "{mode} wrote an output");
    }
    Ok(())
}

#[test]
fn an_invalid_model_is_never_published() -> TestResult {
    let project = Project::new("fake: bad-model", 60)?;
    let recipe = json!({
        "kind": "steelgum.recipe", "version": 1, "label": "fake: bad-model", "timeout_seconds": 60,
        "step": {"type": "blockout", "output": "assets/box.glb",
                 "materials": [{"id": "grey", "base_color": [0.5, 0.5, 0.5], "metallic": 0, "roughness": 0.5}],
                 "parts": [{"id": "box", "shape": {"kind": "box", "size": [1, 1, 1]},
                            "translation": [0, 0, 0], "rotation_degrees": [0, 0, 0],
                            "material": "grey", "shading": "flat"}]}
    });
    std::fs::write(project.root().join("recipes/test.json"), recipe.to_string())?;
    let error = run(&project.request(false), &JobControl::default()).unwrap_err();
    assert!(matches!(error, RunError::InvalidOutput { .. }), "{error}");
    assert!(!project.root().join("assets/box.glb").exists());
    Ok(())
}

#[test]
fn a_run_stops_at_its_timeout_and_on_cancel() -> TestResult {
    let project = Project::new("fake: hang", 1)?;
    let started = std::time::Instant::now();
    let error = run(&project.request(false), &JobControl::default()).unwrap_err();
    assert!(
        matches!(error, RunError::TimedOut { seconds: 1, .. }),
        "{error}"
    );
    assert!(started.elapsed().as_secs() < 30);

    let control = JobControl::default();
    let canceller = control.clone();
    let stop = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        canceller.cancel();
    });
    let project = Project::new("fake: hang", 60)?;
    let error = run(&project.request(false), &control).unwrap_err();
    stop.join().map_err(|_| "the cancelling thread panicked")?;
    assert!(matches!(error, RunError::Cancelled), "{error}");
    assert!(!project.output().exists());
    Ok(())
}

#[test]
fn a_missing_blender_names_the_fix() -> TestResult {
    let project = Project::new("fake: succeed", 60)?;
    let missing = blender_at("/no/blender/here");
    let request = Request {
        dependencies: &missing,
        ..project.request(false)
    };
    let error = run(&request, &JobControl::default()).unwrap_err();
    assert!(matches!(error, RunError::Locate(_)), "{error:?}");
    let message = error.to_string();
    assert!(message.contains("Blender /no/blender/here"), "{message}");
    assert!(message.contains("run asset recipes"), "{message}");
    assert!(message.contains("blender.org"), "{message}");
    assert!(message.contains("Settings → Setup"), "{message}");
    Ok(())
}
