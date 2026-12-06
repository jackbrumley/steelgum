//! Animation strips: any clip on any skinned assets, drawn at chosen times
//! from several views, with ground, skeleton, joint trail and contact
//! overlays, and the root and contact measurements behind them.
//!
//! `steelgum_animation_strip` and `steelgum --animation-strip` call
//! [`strip`], and the Asset Studio poses live through its plan. It checks the request and measures
//! the motion in this process, then starts Steelgum again with
//! `--animation-strip-job JOB.json` to render every frame in one offscreen
//! renderer. Both processes build the same plan from the request.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};

mod font;
mod layout;
pub(crate) mod overlay;
pub(in crate::studio) mod plan;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod render;
pub(crate) mod request;
mod schema;

use plan::Plan;
use request::{Mode, StripArgs};
pub(crate) use schema::definition;

pub(crate) const TOOL: &str = "steelgum_animation_strip";
pub(crate) const CLI_FLAG: &str = "--animation-strip";
/// The hidden command line flag that renders one strip.
pub(crate) const JOB_FLAG: &str = "--animation-strip-job";
const JOB_FILE: &str = "animation-strip-job.json";
const USAGE: &str = "Usage: steelgum --animation-strip [--project PATH] REQUEST.json OUT_DIR";
/// The renderer's start-up allowance, plus time for each image.
const BASE_TIMEOUT: Duration = Duration::from_secs(90);
const PER_IMAGE: Duration = Duration::from_millis(1500);

/// What the render process needs: the project, where to write and the
/// request itself. The exchange kind `steelgum.animation-strip-job`.
#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Job {
    kind: String,
    version: u32,
    root: PathBuf,
    directory: PathBuf,
    /// The `steelgum_animation_strip` arguments, checked again by the
    /// render process.
    request: Value,
}

impl EngineKind for Job {
    const ID: KindId = KindId::new("steelgum.animation-strip-job");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Animation strip job";
    const DESCRIPTION: &'static str = "An animation strip the editor hands to its own render process: the project, the output folder and the request.";
    const LOCATION: Location = Location::Exchange(
        "animation-strip-job.json in the output folder, written by the editor for steelgum --animation-strip-job",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

/// The MCP tool: render into a fresh capture directory.
pub(crate) fn call(root: &Path, state: &Path, arguments: Value) -> Result<Value> {
    let directory = crate::editor::capture_directory(state, root)?;
    strip(root, &directory, arguments)
}

/// Check, measure and render a strip into `directory`, returning the report
/// with the image paths.
pub(crate) fn strip(root: &Path, directory: &Path, arguments: Value) -> Result<Value> {
    let args = parse(arguments.clone())?;
    let plan = Plan::resolve(root, &args)?;
    let mut report = plan.report()?;
    std::fs::create_dir_all(directory)
        .with_context(|| format!("Could not create {}", directory.display()))?;
    let job = Job {
        kind: Job::ID.as_str().to_owned(),
        version: Job::VERSION,
        root: root.to_owned(),
        directory: directory.to_owned(),
        request: arguments,
    };
    let job_path = directory.join(JOB_FILE);
    std::fs::write(&job_path, serde_json::to_vec_pretty(&job)?)?;
    let images = plan.times.len() * args.views.len();
    let log = super::run_child(
        JOB_FLAG,
        &job_path,
        BASE_TIMEOUT + PER_IMAGE * images as u32,
    )?;
    let views: Vec<String> = args.views.iter().map(|view| view.name.clone()).collect();
    match args.mode {
        Mode::Strip => {
            let strip = layout::join(directory, &views, &plan.times, args.size())?;
            report["png_path"] = strip["png_path"].clone();
            report["strip"] = strip;
        }
        Mode::Frames => {
            let mut frames = Vec::with_capacity(images);
            for view in &views {
                for (index, time) in plan.times.iter().enumerate() {
                    let path = layout::frame_path(directory, view, index);
                    anyhow::ensure!(
                        path.is_file(),
                        "The renderer did not save {}",
                        path.display()
                    );
                    frames.push(json!({"view": view, "time": time, "png_path": path}));
                }
            }
            report["images"] = json!(frames);
        }
    }
    report["directory"] = json!(directory);
    report["log"] = json!(crate::editor::tail(&log, 20));
    Ok(report)
}

fn parse(arguments: Value) -> Result<StripArgs> {
    let args: StripArgs = serde_json::from_value(arguments)?;
    request::validate(&args)?;
    Ok(args)
}

/// `steelgum --animation-strip [--project PATH] REQUEST.json OUT_DIR`, printing the report.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let mut project = None;
    let mut paths = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--project") => project = Some(PathBuf::from(arguments.next().context(USAGE)?)),
            Some("--help" | "-h") => {
                println!("{USAGE}");
                println!("REQUEST.json holds the steelgum_animation_strip arguments.");
                println!("Paths in it are relative to the project, by default the current folder.");
                return Ok(());
            }
            _ => paths.push(PathBuf::from(argument)),
        }
    }
    let [request, out] = paths.as_slice() else {
        bail!(USAGE);
    };
    let root = match project {
        Some(project) => project,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    let root = root
        .canonicalize()
        .with_context(|| format!("Could not open project {}", root.display()))?;
    let arguments: Value = serde_json::from_slice(
        &std::fs::read(request).with_context(|| format!("Could not read {}", request.display()))?,
    )
    .with_context(|| format!("{} is not JSON", request.display()))?;
    std::fs::create_dir_all(out).with_context(|| format!("Could not create {}", out.display()))?;
    let out = out.canonicalize()?;
    println!(
        "{}",
        serde_json::to_string_pretty(&strip(&root, &out, arguments)?)?
    );
    Ok(())
}

/// The render process: `steelgum --animation-strip-job JOB.json`.
pub(crate) fn run_job(arguments: &[OsString]) -> Result<()> {
    let [path] = arguments else {
        bail!("Usage: steelgum {JOB_FLAG} JOB.json");
    };
    let job: Job = super::read_exchange(Path::new(path), "an animation strip job")?;
    let args = parse(job.request)?;
    let plan = Plan::resolve(&job.root, &args)?;
    render_job(&job.root, &job.directory, &plan, &args)
}

#[cfg(any(target_os = "linux", windows))]
fn render_job(root: &Path, directory: &Path, plan: &Plan, args: &StripArgs) -> Result<()> {
    render::render(root, directory, plan, args)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn render_job(_: &Path, _: &Path, _: &Plan, _: &StripArgs) -> Result<()> {
    bail!("Animation strips need the Bevy renderer, which this platform's build does not include")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL_FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/steelgum-model/fixtures"
    );

    pub(super) fn project() -> Result<tempfile::TempDir> {
        let folder = tempfile::tempdir()?;
        for name in [
            "column.glb",
            "sleeve.glb",
            "column.clip.json",
            "plant.clip.json",
        ] {
            std::fs::copy(
                Path::new(MODEL_FIXTURES).join(name),
                folder.path().join(name),
            )?;
        }
        Ok(folder)
    }

    fn plan(root: &Path, value: Value) -> Result<(StripArgs, Plan)> {
        let args = parse(value)?;
        let plan = Plan::resolve(root, &args)?;
        Ok((args, plan))
    }

    #[test]
    fn measures_the_plant_fixture_slide_and_contacts() -> Result<()> {
        let folder = project()?;
        let (_, plan) = plan(
            folder.path(),
            json!({
                "assets": [{"path": "column.glb"}],
                "clip": {"file": "plant.clip.json"},
                "times": {"count": 5},
                "views": [{"name": "side", "ortho": "left"}],
                "overlays": {"contacts": {"joints": ["hips", "head"]}, "trails": ["head"]},
            }),
        )?;
        assert_eq!(plan.times, [0., 0.25, 0.5, 0.75, 1.]);
        let report = plan.report()?;
        assert_eq!(report["ground_height"], 0.);
        assert_eq!(report["clip"]["name"], "Plant");
        let hips = &report["contacts"][0];
        assert_eq!(hips["joint"], "hips");
        assert_eq!(hips["slide"], 0.3);
        assert_eq!(
            hips["intervals"],
            json!([{"start": 0., "end": 0.5, "slide": 0.3}])
        );
        assert_eq!(report["contacts"][1]["intervals"], json!([]));
        let frames = report["frames"].as_array().unwrap();
        let states: Vec<bool> = frames
            .iter()
            .map(|frame| frame["contacts"]["hips"].as_bool().unwrap())
            .collect();
        assert_eq!(states, [true, true, true, false, false]);
        assert_eq!(frames[2]["root"], json!([0., 0., 0.3]));
        assert_eq!(frames[4]["root"], json!([0., 0., 0.6]));
        Ok(())
    }

    #[test]
    fn draws_each_time_with_overlays_and_a_camera_per_view() -> Result<()> {
        let folder = project()?;
        let (args, plan) = plan(
            folder.path(),
            json!({
                "assets": [{"path": "column.glb"}, {"path": "sleeve.glb"}],
                "clip": {"animation": "Bend"},
                "times": [0, 1],
                "views": [
                    {"name": "front", "orbit": {"yaw_degrees": 0}},
                    {"name": "head", "orbit": {"yaw_degrees": 0}, "focus_joint": "head"},
                ],
                "travel": "treadmill",
                "turntable_degrees_per_second": 90,
                "overlays": {"skeleton": true, "trails": ["head"], "contacts": {"joints": ["hips"]}},
            }),
        )?;
        let draws = plan.draws(&args, 1.)?.collect::<Result<Vec<_>>>()?;
        assert_eq!(draws.len(), 2);
        // Three joints give two bones; one trail; one touching contact.
        let first = &draws[0];
        assert!(first.overlay.lines.len() >= 3);
        assert_eq!(first.overlay.rings.len(), 1);
        assert_eq!(first.cameras.len(), 2);
        // The turntable turns the orbit view a quarter turn over the second.
        let eye = |draw: &plan::Draw| glam::Vec3::from_array(draw.cameras[0].1.eye);
        let target = glam::Vec3::from_array(first.cameras[0].1.target);
        let (before, after) = (eye(&draws[0]) - target, eye(&draws[1]) - target);
        assert!(before.normalize().dot(after.normalize()).abs() < 1e-3);
        // The column, the sleeve and the ground.
        assert!(first.parts.len() >= 3);
        Ok(())
    }

    #[test]
    fn reports_unknown_joints_and_clips() {
        let folder = project().unwrap();
        let error = |value: Value| plan(folder.path(), value).err().unwrap().to_string();
        let call = |overlays: Value, clip: Value| {
            json!({
                "assets": [{"path": "column.glb"}], "clip": clip, "times": [0],
                "views": [{"name": "a", "ortho": "front"}], "overlays": overlays,
            })
        };
        let bend = json!({"animation": "Bend"});
        assert!(error(call(json!({"trails": ["foot_l"]}), bend.clone())).contains("foot_l"));
        assert!(error(call(json!({}), json!({"animation": "Walk"}))).contains("Walk"));
        let many = json!({
            "assets": [{"path": "column.glb"}], "clip": bend, "times": {"fps": 60},
            "views": [{"name": "a", "ortho": "front"}],
        });
        assert!(error(many).contains("at most"));
    }
}
