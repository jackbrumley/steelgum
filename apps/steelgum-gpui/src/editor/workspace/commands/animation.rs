//! Commands for the Animation panel. The panel's buttons and agents both run them.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use super::table::{project_open, text};
use super::{Argument, Arguments, Command};
use crate::editor::ReviewWindow;
use crate::editor::animation_viewer::{ClipChoice, Display, Overlay};

/// The panel is open on an asset and clip, so playback commands have frames to act on.
fn has_frames(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view).or_else(|| {
        view.animation
            .rendered
            .is_none()
            .then_some("The Animation panel has no asset and clip loaded")
    })
}

fn viewer_open(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view).or_else(|| {
        view.animation
            .catalog
            .is_none()
            .then_some("The Animation panel is not open")
    })
}

fn required<'a>(arguments: &'a Arguments, name: &str) -> Result<&'a str> {
    text(arguments, name)?.with_context(|| format!("{name} is required."))
}

fn number(arguments: &Arguments, name: &str) -> Result<f32> {
    arguments
        .get(name)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .with_context(|| format!("{name} must be a number."))
}

/// A list of joint names, as an array of strings or one comma-separated string.
fn names(arguments: &Arguments, name: &str) -> Result<Option<Vec<String>>> {
    let Some(value) = arguments.get(name) else {
        return Ok(None);
    };
    let list: Vec<String> = match value {
        Value::String(text) => text
            .split(',')
            .map(str::trim)
            .filter(|joint| !joint.is_empty())
            .map(str::to_owned)
            .collect(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .filter(|joint| !joint.is_empty())
                    .map(str::to_owned)
                    .with_context(|| format!("{name} must list joint names."))
            })
            .collect::<Result<_>>()?,
        _ => bail!("{name} must be a list of joint names."),
    };
    Ok(Some(list))
}

/// The panel must have listed the project's models before a choice can be checked.
fn listed(view: &mut ReviewWindow, cx: &mut gpui::Context<ReviewWindow>) -> Result<()> {
    view.open_animation(cx);
    if view.animation.catalog.is_none() {
        bail!(
            "The Animation panel is listing the project's models. Run this command again shortly."
        );
    }
    Ok(())
}

const ASSET: Argument = Argument {
    name: "asset",
    required: true,
    description: "A project-relative .glb or .gltf model.",
};

pub(super) static COMMANDS: &[Command] = &[
    Command::new(
        "panel.animation",
        "Open Animation",
        project_open,
        |view, _, _, cx| {
            view.open_animation(cx);
            Ok(())
        },
    ),
    Command::new(
        "animation.refresh",
        "Animation: List Models and Clips Again",
        project_open,
        |view, _, _, cx| {
            view.open_animation(cx);
            view.refresh_animation_catalog(cx);
            Ok(())
        },
    ),
    Command::new(
        "animation.select_asset",
        "Animation: Choose Skinned Asset",
        project_open,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            view.animation_select_asset(Path::new(required(arguments, "asset")?), cx)
        },
    )
    .arguments(&[ASSET]),
    Command::new(
        "animation.toggle_extra_asset",
        "Animation: Add or Remove Asset on the Skeleton",
        viewer_open,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            view.animation_toggle_extra(Path::new(required(arguments, "asset")?), cx)
        },
    )
    .arguments(&[ASSET]),
    Command::new(
        "animation.select_clip",
        "Animation: Choose Clip",
        viewer_open,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            let clip = ClipChoice::parse(required(arguments, "clip")?)?;
            view.animation_select_clip(clip, cx)
        },
    )
    .arguments(&[Argument {
        name: "clip",
        required: true,
        description: "A project-relative .clip.json, or MODEL.glb#NAME for an animation in a model.",
    }]),
    Command::new(
        "animation.toggle_play",
        "Animation: Play or Pause",
        has_frames,
        |view, _, _, cx| {
            let playing = !view.animation.playing;
            view.set_animation_playing(playing, cx);
            Ok(())
        },
    ),
    Command::new("animation.play", "Animation: Play", has_frames, |view, _, _, cx| {
        view.set_animation_playing(true, cx);
        Ok(())
    }),
    Command::new("animation.pause", "Animation: Pause", has_frames, |view, _, _, cx| {
        view.set_animation_playing(false, cx);
        Ok(())
    }),
    Command::new(
        "animation.seek",
        "Animation: Go to Time",
        has_frames,
        |view, arguments, _, cx| view.animation_seek(number(arguments, "time")?, cx),
    )
    .arguments(&[Argument {
        name: "time",
        required: true,
        description: "Seconds into the clip.",
    }]),
    Command::new(
        "animation.step_forward",
        "Animation: Next Frame",
        has_frames,
        |view, _, _, cx| {
            view.animation_step(true, cx);
            Ok(())
        },
    ),
    Command::new(
        "animation.step_back",
        "Animation: Previous Frame",
        has_frames,
        |view, _, _, cx| {
            view.animation_step(false, cx);
            Ok(())
        },
    ),
    Command::new(
        "animation.set_speed",
        "Animation: Set Speed",
        viewer_open,
        |view, arguments, _, cx| view.animation_set_speed(number(arguments, "speed")?, cx),
    )
    .arguments(&[Argument {
        name: "speed",
        required: true,
        description: "Playback speed from 0.1 to 2, where 1 is real time.",
    }]),
    Command::new(
        "animation.toggle_loop",
        "Animation: Loop On or Off",
        viewer_open,
        |view, _, _, cx| {
            view.animation.looping = !view.animation.looping;
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "animation.display",
        "Animation: Set Display",
        viewer_open,
        |view, arguments, _, cx| {
            view.animation_set_display(Display::parse(required(arguments, "mode")?)?, cx);
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "mode",
        required: true,
        description: "turntable (the camera circles the body), treadmill (on the spot over a scrolling ground) or free (the body travels; set the camera with animation.orbit).",
    }]),
    Command::new(
        "animation.toggle_overlay",
        "Animation: Show or Hide Overlay",
        viewer_open,
        |view, arguments, _, cx| {
            view.animation_toggle_overlay(Overlay::parse(required(arguments, "overlay")?)?, cx);
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "overlay",
        required: true,
        description: "ground, skeleton, trails or contacts.",
    }]),
    Command::new(
        "animation.orbit",
        "Animation: Set Free Camera",
        viewer_open,
        |view, arguments, _, cx| {
            let pitch = match arguments.get("pitch_degrees") {
                Some(_) => number(arguments, "pitch_degrees")?,
                None => view.animation.pitch,
            };
            view.animation_orbit(number(arguments, "yaw_degrees")?, pitch, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "yaw_degrees",
            required: true,
            description: "0 looks from -Z toward +Z, 90 from -X.",
        },
        Argument {
            name: "pitch_degrees",
            required: false,
            description: "Degrees above the horizon, within ±89.",
        },
    ]),
    Command::new(
        "animation.set_joints",
        "Animation: Set Contact and Trail Joints",
        viewer_open,
        |view, arguments, _, cx| {
            let contacts = names(arguments, "contacts")?;
            let trails = names(arguments, "trails")?;
            if contacts.is_none() && trails.is_none() {
                bail!("Give contacts, trails or both.");
            }
            view.animation_set_joints(contacts, trails, cx);
            Ok(())
        },
    )
    .arguments(&[
        Argument {
            name: "contacts",
            required: false,
            description: "Joint names tested against the ground, as a list or comma-separated.",
        },
        Argument {
            name: "trails",
            required: false,
            description: "Joint names whose paths are drawn, as a list or comma-separated.",
        },
    ]),
];

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn arguments(value: Value) -> Arguments {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn reads_numbers_and_joint_lists() {
        let given = arguments(
            json!({"time": 0.5, "contacts": "foot_l, foot_r", "trails": ["hand_l"], "bad": 3}),
        );
        assert_eq!(number(&given, "time").unwrap(), 0.5);
        assert!(number(&given, "speed").is_err());
        assert_eq!(
            names(&given, "contacts").unwrap().unwrap(),
            ["foot_l", "foot_r"]
        );
        assert_eq!(names(&given, "trails").unwrap().unwrap(), ["hand_l"]);
        assert!(names(&given, "bad").is_err());
        assert!(names(&given, "missing").unwrap().is_none());
    }

    #[test]
    fn every_animation_command_is_registered_with_its_arguments() {
        let ids: Vec<&str> = COMMANDS.iter().map(|command| command.id).collect();
        for id in [
            "panel.animation",
            "animation.select_asset",
            "animation.select_clip",
            "animation.toggle_extra_asset",
            "animation.toggle_play",
            "animation.seek",
            "animation.step_forward",
            "animation.step_back",
            "animation.set_speed",
            "animation.toggle_loop",
            "animation.display",
            "animation.toggle_overlay",
            "animation.orbit",
            "animation.set_joints",
        ] {
            assert!(ids.contains(&id), "{id} is missing");
            assert!(
                super::super::find(id).is_ok(),
                "{id} is not in the registry"
            );
        }
        let seek = super::super::find("animation.seek").unwrap();
        assert!(!seek.takes_no_input());
        assert!(seek.check_arguments(&arguments(json!({"time": 1}))).is_ok());
        assert!(seek.check_arguments(&arguments(json!({}))).is_err());
        assert!(
            super::super::find("animation.toggle_play")
                .unwrap()
                .takes_no_input()
        );
    }
}
