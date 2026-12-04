//! The `steelgum_animation_strip` arguments, their checks, and the clip
//! times they ask for, without a renderer.

use std::collections::HashSet;
use std::path::PathBuf;

use anyhow::{Result, bail, ensure};
use serde::Deserialize;

use super::super::posed_request::{
    ClipSource, MAX_ASSETS, SkinnedAsset, model_path, validate_clip,
};
use super::super::request::{SIZE_RANGE, View, validate_view};

/// Images one call may render, views times frames.
pub(crate) const MAX_IMAGES: usize = 600;
/// Columns in one strip image.
pub(crate) const MAX_STRIP_TIMES: usize = 24;
pub(crate) const MAX_STRIP_VIEWS: usize = 6;
pub(crate) const MAX_FRAME_VIEWS: usize = 8;
pub(crate) const MAX_FPS: f32 = 120.;
pub(crate) const MAX_TURNTABLE: f32 = 720.;
pub(crate) const MAX_TRAILS: usize = 16;
pub(crate) const MAX_THRESHOLD: f32 = 2.;
pub(crate) const STRIP_SIZE: [u32; 2] = [256, 256];
pub(crate) const FRAME_SIZE: [u32; 2] = [512, 512];

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StripArgs {
    /// Skinned assets on one skeleton, bound by joint name.
    pub(crate) assets: Vec<SkinnedAsset>,
    /// The GLB whose skin defines the skeleton; defaults to the first skinned asset.
    pub(crate) skeleton: Option<PathBuf>,
    pub(crate) clip: ClipSource,
    pub(crate) times: Times,
    pub(crate) views: Vec<View>,
    #[serde(default)]
    pub(crate) travel: Travel,
    #[serde(default)]
    pub(crate) mode: Mode,
    #[serde(default)]
    pub(crate) overlays: Overlays,
    /// Degrees per second of clip time added to every orbit view's yaw.
    pub(crate) turntable_degrees_per_second: Option<f32>,
    pub(crate) size: Option<[u32; 2]>,
    pub(crate) background: Option<[u8; 3]>,
}

/// Which clip times to draw.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum Times {
    /// Seconds, in the order given.
    List(Vec<f32>),
    Spread(Spread),
}

/// `{count}` spread evenly over the clip, both ends included, or `{fps, from, to}`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Spread {
    count: Option<usize>,
    fps: Option<f32>,
    from: Option<f32>,
    to: Option<f32>,
}

/// Where the body stands in each frame.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Travel {
    /// The clip's root motion moves the body; the camera stays put.
    #[default]
    RootMotion,
    /// Root motion removed: the body plays on the spot.
    InPlace,
    /// On the spot, with the ground and trails scrolling back by the root's travel.
    Treadmill,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Mode {
    /// One PNG grid: a row per view, a column per time, each labelled.
    #[default]
    Strip,
    /// One PNG per view and time.
    Frames,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Overlays {
    /// A checked floor at the lowest point of the skinned meshes in the rest pose.
    #[serde(default = "yes")]
    pub(crate) ground: bool,
    /// Lines from each joint to its parent, and a dot at each joint.
    #[serde(default)]
    pub(crate) skeleton: bool,
    /// Joints whose paths over the whole clip are drawn.
    #[serde(default)]
    pub(crate) trails: Vec<String>,
    pub(crate) contacts: Option<ContactArgs>,
}

impl Default for Overlays {
    fn default() -> Self {
        Self {
            ground: true,
            skeleton: false,
            trails: Vec::new(),
            contacts: None,
        }
    }
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ContactArgs {
    pub(crate) joints: Vec<String>,
    /// Metres above the ground that count as contact. Defaults to each
    /// joint's rest height above the ground plus a small margin.
    pub(crate) threshold: Option<f32>,
}

impl StripArgs {
    pub(crate) fn size(&self) -> [u32; 2] {
        self.size.unwrap_or(match self.mode {
            Mode::Strip => STRIP_SIZE,
            Mode::Frames => FRAME_SIZE,
        })
    }
}

pub(crate) fn validate(args: &StripArgs) -> Result<()> {
    ensure!(
        (1..=MAX_ASSETS).contains(&args.assets.len()),
        "Name between 1 and {MAX_ASSETS} assets"
    );
    for asset in &args.assets {
        model_path(&asset.path)?;
        ensure!(
            asset.hide_joints.iter().all(|joint| !joint.is_empty()),
            "{}: hide_joints names cannot be empty",
            asset.path.display()
        );
    }
    if let Some(skeleton) = &args.skeleton {
        model_path(skeleton)?;
    }
    validate_clip(&args.clip)?;
    validate_times(&args.times)?;
    let most_views = match args.mode {
        Mode::Strip => MAX_STRIP_VIEWS,
        Mode::Frames => MAX_FRAME_VIEWS,
    };
    ensure!(
        (1..=most_views).contains(&args.views.len()),
        "Request between 1 and {most_views} views"
    );
    let mut names = HashSet::new();
    for view in &args.views {
        validate_view(view)?;
        ensure!(
            names.insert(view.name.as_str()),
            "View name {:?} is used twice",
            view.name
        );
    }
    if let Some(rate) = args.turntable_degrees_per_second {
        ensure!(
            rate.is_finite() && rate.abs() <= MAX_TURNTABLE,
            "turntable_degrees_per_second must be within ±{MAX_TURNTABLE}"
        );
    }
    if let Some(size) = args.size {
        ensure!(
            size.iter().all(|side| SIZE_RANGE.contains(side)),
            "size must be [width, height], each from {} to {} pixels",
            SIZE_RANGE.start(),
            SIZE_RANGE.end()
        );
    }
    let overlays = &args.overlays;
    ensure!(
        overlays.trails.len() <= MAX_TRAILS,
        "Trace at most {MAX_TRAILS} joints"
    );
    if let Some(contacts) = &overlays.contacts {
        ensure!(
            !contacts.joints.is_empty() && contacts.joints.len() <= MAX_TRAILS,
            "contacts needs between 1 and {MAX_TRAILS} joints"
        );
        if let Some(threshold) = contacts.threshold {
            ensure!(
                threshold.is_finite() && (0. ..=MAX_THRESHOLD).contains(&threshold),
                "contacts threshold must be 0–{MAX_THRESHOLD} m"
            );
        }
    }
    ensure!(
        overlays
            .trails
            .iter()
            .chain(overlays.contacts.iter().flat_map(|c| &c.joints))
            .all(|joint| !joint.is_empty()),
        "Joint names cannot be empty"
    );
    Ok(())
}

fn validate_times(times: &Times) -> Result<()> {
    match times {
        Times::List(list) => {
            ensure!(!list.is_empty(), "times needs at least one time");
            ensure!(
                list.iter().all(|time| time.is_finite() && *time >= 0.),
                "times must be finite seconds, 0 or more"
            );
        }
        Times::Spread(spread) => match (spread.count, spread.fps) {
            (Some(count), None) => {
                ensure!(
                    spread.from.is_none() && spread.to.is_none(),
                    "from and to apply only with fps"
                );
                ensure!(count >= 1, "times count must be at least 1");
            }
            (None, Some(fps)) => {
                ensure!(
                    fps.is_finite() && fps > 0. && fps <= MAX_FPS,
                    "times fps must be above 0 and at most {MAX_FPS}"
                );
                for bound in [spread.from, spread.to].into_iter().flatten() {
                    ensure!(
                        bound.is_finite() && bound >= 0.,
                        "times from and to must be finite seconds, 0 or more"
                    );
                }
                if let (Some(from), Some(to)) = (spread.from, spread.to) {
                    ensure!(from <= to, "times from must not be after to");
                }
            }
            _ => bail!("times needs a list of seconds, {{count}} or {{fps, from, to}}"),
        },
    }
    Ok(())
}

/// The seconds to draw for a clip of `duration` seconds.
pub(crate) fn sample_times(times: &Times, duration: f32) -> Result<Vec<f32>> {
    let times = match times {
        Times::List(list) => list.clone(),
        Times::Spread(Spread {
            count: Some(count), ..
        }) => match *count {
            1 => vec![0.],
            count => (0..count)
                .map(|step| duration * step as f32 / (count - 1) as f32)
                .collect(),
        },
        Times::Spread(Spread {
            fps: Some(fps),
            from,
            to,
            ..
        }) => {
            let from = from.unwrap_or(0.);
            let to = to.unwrap_or(duration);
            ensure!(
                from <= to,
                "times from ({from} s) is after the clip's {duration} s end"
            );
            steelgum_model::motion::steps(from, to, *fps)
        }
        Times::Spread(_) => bail!("times needs a list of seconds, {{count}} or {{fps, from, to}}"),
    };
    Ok(times)
}

/// Check the number of images once the clip's times are known.
pub(crate) fn check_image_count(args: &StripArgs, times: usize) -> Result<()> {
    if args.mode == Mode::Strip {
        ensure!(
            times <= MAX_STRIP_TIMES,
            "A strip shows at most {MAX_STRIP_TIMES} times; these times give {times}. Use fewer, or mode frames"
        );
    }
    let images = times * args.views.len();
    ensure!(
        images <= MAX_IMAGES,
        "These times and views give {images} images; the most is {MAX_IMAGES}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(value: Value) -> Result<StripArgs> {
        let args: StripArgs = serde_json::from_value(value)?;
        validate(&args)?;
        Ok(args)
    }

    fn base() -> Value {
        json!({
            "assets": [{"path": "column.glb"}],
            "clip": {"file": "plant.clip.json"},
            "times": {"count": 5},
            "views": [{"name": "side", "ortho": "left"}],
        })
    }

    fn with(key: &str, value: Value) -> Value {
        let mut call = base();
        call[key] = value;
        call
    }

    fn error(value: Value) -> String {
        parse(value).unwrap_err().to_string()
    }

    #[test]
    fn spreads_times_over_the_clip() -> Result<()> {
        let count = parse(base())?;
        assert_eq!(sample_times(&count.times, 2.)?, [0., 0.5, 1., 1.5, 2.]);
        let one = parse(with("times", json!({"count": 1})))?;
        assert_eq!(sample_times(&one.times, 2.)?, [0.]);
        let rate = parse(with("times", json!({"fps": 4, "from": 0.5})))?;
        assert_eq!(sample_times(&rate.times, 1.5)?, [0.5, 0.75, 1., 1.25, 1.5]);
        let list = parse(with("times", json!([0.3, 0.1])))?;
        assert_eq!(sample_times(&list.times, 1.)?, [0.3, 0.1]);
        let late = parse(with("times", json!({"fps": 10, "from": 3})))?;
        assert!(sample_times(&late.times, 1.).is_err());
        Ok(())
    }

    #[test]
    fn defaults_to_a_root_motion_strip_with_ground() -> Result<()> {
        let args = parse(base())?;
        assert_eq!(args.travel, Travel::RootMotion);
        assert_eq!(args.mode, Mode::Strip);
        assert!(args.overlays.ground && !args.overlays.skeleton);
        assert_eq!(args.size(), STRIP_SIZE);
        let frames = parse(with("mode", json!("frames")))?;
        assert_eq!(frames.size(), FRAME_SIZE);
        Ok(())
    }

    #[test]
    fn rejects_unclear_times_views_and_overlays() {
        assert!(error(with("times", json!([]))).contains("at least one"));
        assert!(error(with("times", json!([-1]))).contains("0 or more"));
        assert!(error(with("times", json!({"count": 3, "fps": 4}))).contains("times needs"));
        assert!(error(with("times", json!({"count": 3, "to": 1}))).contains("only with fps"));
        assert!(error(with("times", json!({"fps": 500}))).contains("at most"));
        assert!(error(with("times", json!({"fps": 5, "from": 2, "to": 1}))).contains("after"));
        assert!(error(with("views", json!([]))).contains("between 1 and"));
        assert!(error(with("views", json!([{"name": "a"}]))).contains("orbit or ortho"));
        assert!(error(with("travel", json!("sideways"))).contains("unknown variant"));
        assert!(error(with("turntable_degrees_per_second", json!(9000))).contains("within"));
        assert!(error(with("overlays", json!({"contacts": {"joints": []}}))).contains("between 1"));
        assert!(
            error(with(
                "overlays",
                json!({"contacts": {"joints": ["hips"], "threshold": 5}})
            ))
            .contains("threshold")
        );
        assert!(error(with("overlays", json!({"trails": [""]}))).contains("cannot be empty"));
        assert!(error(with("clip", json!({}))).contains("A clip needs"));
        assert!(error(with("assets", json!([{"path": "a.json"}]))).contains("glTF"));
    }

    #[test]
    fn limits_the_number_of_images() -> Result<()> {
        let strip = parse(base())?;
        assert!(check_image_count(&strip, MAX_STRIP_TIMES).is_ok());
        assert!(check_image_count(&strip, MAX_STRIP_TIMES + 1).is_err());
        let frames = parse(with("mode", json!("frames")))?;
        assert!(check_image_count(&frames, MAX_IMAGES).is_ok());
        assert!(check_image_count(&frames, MAX_IMAGES + 1).is_err());
        Ok(())
    }
}
