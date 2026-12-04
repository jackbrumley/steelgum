//! Commands for the Asset Studio. Its buttons, the F key and agents all run them.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
mod arguments;

use arguments::{index, names, number, optional_number, required, vector};

use super::table::{project_open, text};
use super::{Argument, Command, Shortcut};
use crate::editor::ReviewWindow;
use crate::editor::asset_studio::{DEFAULT_GAP, Display, ModelFilter, Overlay, dress};
use crate::studio::live::ClipChoice;

/// The studio is open with a subject, so view and playback commands have something to act on.
fn has_subject(view: &ReviewWindow) -> Option<&'static str> {
    studio_open(view).or_else(|| {
        view.studio
            .ready()
            .is_none()
            .then_some("The Asset Studio has no subject loaded")
    })
}

/// A clip is chosen, so playback has something to play.
fn has_clip(view: &ReviewWindow) -> Option<&'static str> {
    has_subject(view).or_else(|| {
        view.studio.clip.is_none().then_some(
            "No clip is chosen: this asset is in its rest pose. Choose a .clip.json or \
             another GLB's animation under Clips first",
        )
    })
}

fn studio_open(view: &ReviewWindow) -> Option<&'static str> {
    project_open(view)
        .or_else(|| (!view.asset_studio_visible()).then_some("The Asset Studio is not open"))
}

fn has_look(view: &ReviewWindow) -> Option<&'static str> {
    studio_open(view).or_else(|| {
        view.studio
            .look
            .is_none()
            .then_some("The Asset Studio has no asset chosen")
    })
}

/// The studio must have listed the project's models before a choice can be checked.
fn listed(view: &mut ReviewWindow, cx: &mut gpui::Context<ReviewWindow>) -> Result<()> {
    view.open_asset_studio(cx);
    view.studio_catalog()?;
    Ok(())
}

const ASSET: Argument = Argument {
    name: "asset",
    required: true,
    description: "A project-relative .glb or .gltf model.",
};

const FRAME_KEY: &[Shortcut] = &[Shortcut::new("f", false, false, "F")];

pub(super) static COMMANDS: &[Command] = &[
    Command::new(
        "panel.asset_studio",
        "Open Asset Studio",
        project_open,
        |view, _, _, cx| {
            view.open_asset_studio(cx);
            Ok(())
        },
    ),
    Command::new(
        "studio.refresh",
        "Asset Studio: List Models and Clips Again",
        project_open,
        |view, _, _, cx| {
            view.open_asset_studio(cx);
            view.refresh_studio_catalog(cx);
            Ok(())
        },
    ),
    Command::new(
        "studio.filter",
        "Asset Studio: Filter Models",
        studio_open,
        |view, arguments, _, cx| {
            view.studio.filter = ModelFilter::parse(required(arguments, "kind")?)?;
            cx.notify();
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "kind",
        required: true,
        description: "all, skinned (models with a skin) or rigid (models without one).",
    }]),
    Command::new(
        "studio.search",
        "Asset Studio: Search Models",
        studio_open,
        |view, arguments, _, cx| {
            // Omitting the text clears the search, as the argument says.
            view.search = match text(arguments, "text")? {
                Some(search) => search.to_owned(),
                None => String::new(),
            };
            view.menu_open = true;
            cx.notify();
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "text",
        required: false,
        description: "Part of a model's path; omit it to clear the search. It is the tool menu's search.",
    }]),
    Command::new(
        "studio.select_asset",
        "Asset Studio: Show Model",
        project_open,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            view.studio_select_asset(Path::new(required(arguments, "asset")?), cx)
        },
    )
    .arguments(&[ASSET]),
    Command::new(
        "studio.toggle_layer",
        "Asset Studio: Wear or Take Off a Layer",
        has_look,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            view.studio_toggle_layer(Path::new(required(arguments, "asset")?), cx)
        },
    )
    .arguments(&[Argument {
        name: "asset",
        required: true,
        description: "A skinned .glb or .gltf model bound to the base skeleton by joint name.",
    }]),
    Command::new(
        "studio.hide_joints",
        "Asset Studio: Hide Triangles on Joints",
        has_look,
        |view, arguments, _, cx| {
            let joints = names(arguments, "joints")?.context("joints is required.")?;
            view.studio_hide_joints(Path::new(required(arguments, "asset")?), joints, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "asset",
            required: true,
            description: "The base or a worn layer.",
        },
        Argument {
            name: "joints",
            required: true,
            description: "Joint names whose triangles to leave out, as a list or comma-separated; empty shows them all.",
        },
    ]),
    Command::new(
        "studio.attach",
        "Asset Studio: Attach a Model to a Joint",
        has_look,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            let attachment = dress::attachment(
                required(arguments, "id")?.to_owned(),
                PathBuf::from(required(arguments, "asset")?),
                required(arguments, "joint")?.to_owned(),
                vector(arguments, "translation")?,
                vector(arguments, "rotation_degrees")?,
                optional_number(arguments, "scale")?,
            );
            view.studio_attach(attachment, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "id",
            required: true,
            description: "The attachment's ID in the look; attaching the same ID again moves it.",
        },
        Argument {
            name: "asset",
            required: true,
            description: "A project-relative .glb, .gltf or preview model .json, drawn rigidly.",
        },
        Argument {
            name: "joint",
            required: true,
            description: "The base skeleton's joint it follows, such as hand_r.",
        },
        Argument {
            name: "translation",
            required: false,
            description: "[x, y, z] metres along the joint's axes. Defaults to [0, 0, 0].",
        },
        Argument {
            name: "rotation_degrees",
            required: false,
            description: "[x, y, z] degrees, intrinsic XYZ. Defaults to [0, 0, 0].",
        },
        Argument {
            name: "scale",
            required: false,
            description: "Uniform scale from 0.001 to 1000. Defaults to 1.",
        },
    ]),
    Command::new(
        "studio.detach",
        "Asset Studio: Remove an Attachment",
        has_look,
        |view, arguments, _, cx| view.studio_detach(required(arguments, "id")?, cx),
    )
    .arguments(&[Argument {
        name: "id",
        required: true,
        description: "The attachment's ID in the look.",
    }]),
    Command::new(
        "studio.select_clip",
        "Asset Studio: Play a Clip",
        has_look,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            let clip = ClipChoice::parse(required(arguments, "clip")?)?;
            view.studio_select_clip(Some(clip), cx)
        },
    )
    .arguments(&[Argument {
        name: "clip",
        required: true,
        description: "A project-relative .clip.json, or MODEL.glb#NAME for an animation in a model.",
    }]),
    Command::new(
        "studio.clear_clip",
        "Asset Studio: Show the Rest Pose",
        has_look,
        |view, _, _, cx| view.studio_select_clip(None, cx),
    ),
    Command::new(
        "studio.toggle_play",
        "Asset Studio: Play or Pause",
        has_clip,
        |view, _, _, cx| {
            let playing = !view.studio.playing();
            view.set_studio_playing(playing, cx);
            Ok(())
        },
    ),
    Command::new("studio.play", "Asset Studio: Play", has_clip, |view, _, _, cx| {
        view.set_studio_playing(true, cx);
        Ok(())
    }),
    Command::new("studio.pause", "Asset Studio: Pause", has_subject, |view, _, _, cx| {
        view.set_studio_playing(false, cx);
        Ok(())
    }),
    Command::new(
        "studio.seek",
        "Asset Studio: Go to Time",
        has_subject,
        |view, arguments, _, cx| view.studio_seek(number(arguments, "time")?, cx),
    )
    .arguments(&[Argument {
        name: "time",
        required: true,
        description: "Seconds into the clip.",
    }]),
    Command::new(
        "studio.step_forward",
        "Asset Studio: Next Frame",
        has_subject,
        |view, _, _, cx| {
            view.studio_step(true, cx);
            Ok(())
        },
    ),
    Command::new(
        "studio.step_back",
        "Asset Studio: Previous Frame",
        has_subject,
        |view, _, _, cx| {
            view.studio_step(false, cx);
            Ok(())
        },
    ),
    Command::new(
        "studio.set_speed",
        "Asset Studio: Set Speed",
        studio_open,
        |view, arguments, _, cx| view.studio_set_speed(number(arguments, "speed")?, cx),
    )
    .arguments(&[Argument {
        name: "speed",
        required: true,
        description: "Playback speed from 0.1 to 2, where 1 is real time.",
    }]),
    Command::new(
        "studio.toggle_loop",
        "Asset Studio: Loop On or Off",
        studio_open,
        |view, _, _, cx| {
            view.studio.looping = !view.studio.looping;
            cx.notify();
            Ok(())
        },
    ),
    Command::new(
        "studio.display",
        "Asset Studio: Set Display",
        studio_open,
        |view, arguments, _, cx| {
            view.studio_set_display(Display::parse(required(arguments, "mode")?)?, cx);
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "mode",
        required: true,
        description: "turntable (the camera circles the subject while it plays), treadmill (on the spot over a scrolling ground) or free (the subject travels; the camera stays).",
    }]),
    Command::new(
        "studio.toggle_overlay",
        "Asset Studio: Show or Hide Overlay",
        studio_open,
        |view, arguments, _, cx| {
            view.studio_toggle_overlay(Overlay::parse(required(arguments, "overlay")?)?, cx);
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "overlay",
        required: true,
        description: "ground, skeleton, trails or contacts.",
    }]),
    Command::new(
        "studio.set_joints",
        "Asset Studio: Set Contact and Trail Joints",
        has_look,
        |view, arguments, _, cx| {
            let contacts = names(arguments, "contacts")?;
            let trails = names(arguments, "trails")?;
            if contacts.is_none() && trails.is_none() {
                bail!("Give contacts, trails or both.");
            }
            view.studio_set_joints(contacts, trails, cx);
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
    Command::new(
        "studio.orbit",
        "Asset Studio: Set Camera Orbit",
        has_subject,
        |view, arguments, _, _| {
            let camera = view.studio.viewport.camera();
            let pitch = match optional_number(arguments, "pitch_degrees")? {
                Some(pitch) => pitch,
                None => camera
                    .map(|camera| camera.pitch_degrees)
                    .context("The live view has no camera yet.")?,
            };
            view.orbit_studio_camera(
                number(arguments, "yaw_degrees")?,
                pitch,
                optional_number(arguments, "distance")?,
            )
        },
    )
    .arguments(&[
        Argument {
            name: "yaw_degrees",
            required: true,
            description: "0 looks at the subject's front from -Z, 90 at its left from -X.",
        },
        Argument {
            name: "pitch_degrees",
            required: false,
            description: "Degrees above the horizon, within ±90. Keeps the current pitch when omitted.",
        },
        Argument {
            name: "distance",
            required: false,
            description: "Metres from the target. Keeps the current distance when omitted.",
        },
    ]),
    Command::new(
        "studio.frame",
        "Asset Studio: Frame the Subject",
        has_subject,
        |view, _, _, cx| {
            view.frame_studio_subject()?;
            cx.notify();
            Ok(())
        },
    )
    .keys(FRAME_KEY),
    Command::new(
        "studio.select_joint",
        "Asset Studio: Mark a Joint",
        has_subject,
        |view, arguments, _, cx| {
            view.studio_select_joint(text(arguments, "joint")?.map(str::to_owned))?;
            cx.notify();
            Ok(())
        },
    )
    .arguments(&[Argument {
        name: "joint",
        required: false,
        description: "A joint of the base skeleton; omit it to clear the mark.",
    }]),
    Command::new(
        "studio.toggle_clearance",
        "Asset Studio: Show or Hide Clearance",
        has_subject,
        |view, arguments, _, cx| {
            let gap = match (view.studio.clearance, optional_number(arguments, "gap")?) {
                (_, Some(gap)) => Some(gap),
                (Some(_), None) => None,
                (None, None) => Some(DEFAULT_GAP),
            };
            view.studio_set_clearance(gap, cx)
        },
    )
    .arguments(&[Argument {
        name: "gap",
        required: false,
        description: "Metres, 0 to 0.25: layer vertices nearer the base than this turn amber, and those through it red. Giving a gap turns clearance on; without one the command toggles it with a 5 mm gap.",
    }]),
    Command::new(
        "studio.save_look",
        "Asset Studio: Save Look",
        has_look,
        |view, arguments, _, cx| view.studio_save_look(required(arguments, "name")?, cx),
    )
    .arguments(&[Argument {
        name: "name",
        required: true,
        description: "The look's file name, lowercase letters, digits, - and _. It is saved in the project's folder of looks, which is declared as looks/ when the project has none.",
    }]),
    Command::new(
        "studio.open_look",
        "Asset Studio: Open Look",
        project_open,
        |view, arguments, _, cx| {
            listed(view, cx)?;
            view.studio_open_look(Path::new(required(arguments, "path")?), cx)
        },
    )
    .arguments(&[Argument {
        name: "path",
        required: true,
        description: "A project-relative steelgum.asset-look file, such as looks/hero.json.",
    }]),
    Command::new(
        "studio.open_agent_entry",
        "Asset Studio: Open an Agent's Render",
        project_open,
        |view, arguments, _, cx| {
            let seq = index(arguments, "seq")?.context("seq is required.")?;
            let image = index(arguments, "image")?.map_or(0, |image| image as usize);
            view.open_agent_entry_in_studio(seq, image, cx)
        },
    )
    .arguments(&[
        Argument {
            name: "seq",
            required: true,
            description: "The agent activity entry of a steelgum_render or steelgum_animation_strip call of glTF models.",
        },
        Argument {
            name: "image",
            required: false,
            description: "Which of the call's images to take the camera from, from 0. Defaults to the first.",
        },
    ]),
];

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::editor::workspace::commands::Arguments;

    fn arguments(value: Value) -> Arguments {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn every_studio_command_is_registered_with_its_arguments() {
        let ids: Vec<&str> = COMMANDS.iter().map(|command| command.id).collect();
        for id in [
            "panel.asset_studio",
            "studio.refresh",
            "studio.filter",
            "studio.search",
            "studio.select_asset",
            "studio.toggle_layer",
            "studio.hide_joints",
            "studio.attach",
            "studio.detach",
            "studio.select_clip",
            "studio.clear_clip",
            "studio.toggle_play",
            "studio.play",
            "studio.pause",
            "studio.seek",
            "studio.step_forward",
            "studio.step_back",
            "studio.set_speed",
            "studio.toggle_loop",
            "studio.display",
            "studio.toggle_overlay",
            "studio.set_joints",
            "studio.orbit",
            "studio.frame",
            "studio.select_joint",
            "studio.toggle_clearance",
            "studio.save_look",
            "studio.open_look",
            "studio.open_agent_entry",
        ] {
            assert!(ids.contains(&id), "{id} is missing");
            assert!(
                super::super::find(id).is_ok(),
                "{id} is not in the registry"
            );
        }
        assert!(
            super::super::all().all(|command| !command.id.starts_with("animation.")),
            "the Animation panel's commands are gone"
        );
        let attach = super::super::find("studio.attach").unwrap();
        assert!(!attach.takes_no_input());
        let given = arguments(json!({"id": "lamp", "asset": "a/lamp.glb", "joint": "hand_r"}));
        assert!(attach.check_arguments(&given).is_ok());
        assert!(
            attach
                .check_arguments(&arguments(json!({"id": "lamp"})))
                .is_err()
        );
        assert!(super::super::find("studio.frame").unwrap().takes_no_input());
        let stroke = gpui::Keystroke::parse("f").unwrap();
        assert_eq!(
            super::super::for_shortcut(&stroke, false).map(|command| command.id),
            Some("studio.frame")
        );
    }
}
