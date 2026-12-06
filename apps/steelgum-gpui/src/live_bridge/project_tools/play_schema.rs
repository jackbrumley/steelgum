//! The `steelgum_play` tool definition and the shot schema the game's
//! capture mode reads.
//!
//! Built from separate `json!` values: one nested literal is deep enough to
//! hit the macro's recursion limit.

use serde_json::{Value, json};
use steelgum::capture::{MAX_FOCUS, MAX_SHOTS, MAX_STRIP_FRAMES};

pub(super) fn definition(name: &str) -> Value {
    json!({
        "name": name,
        "description": "Build the game and show each shot in the running game: the player at a position, facing a direction, optionally aiming, posed mid-stride or playing a script of input actions. Returns a screenshot of each shot inline, with the real lighting, models and HUD. Games that declare offscreen capture open no window. Each screenshot also returns the game's declared state values, frame times (mean, p95 and max ms), the time of the frame that drew it, and warnings such as a blank frame. With visibility or focus, it also returns a visibility report of the scene objects it shows. Call with describe: true to read the game declaration: its extra shot fields, orbit targets, motions and the state keys it publishes, with JSON Schemas. Builds can take minutes.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "properties": {
                "scene": {"type": "string", "minLength": 1, "description": "Project-relative scene. Defaults to the starting scene."},
                "release": {"type": "boolean"},
                "worktree": {"type": "string", "minLength": 1, "description": "Absolute path of another Git worktree of this project to build and run instead of the server's checkout, such as one made with `git worktree add` at a commit."},
                "describe": {"type": "boolean", "description": "Build the game and return its game declaration instead of taking shots."},
                "shots": {
                    "type": "array", "maxItems": MAX_SHOTS,
                    "items": shot()
                }
            }
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

fn shot() -> Value {
    json!({
        "type": "object",
        "description": "Also accepts the shot fields the game declares, such as view.",
        "required": ["name", "position"],
        "properties": {
            "name": {"type": "string", "pattern": "^[a-z0-9-]+$", "description": "Screenshot file stem."},
            "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Player feet as world [x, z]."},
            "yaw_degrees": {"type": "number", "description": "0 faces -Z, 90 faces -X."},
            "pitch_degrees": {"type": "number", "minimum": -88, "maximum": 88},
            "aim": {"type": "boolean", "description": "Raise the weapon to the sights."},
            "weapon": {"type": "string", "minLength": 1, "description": "Game catalogue weapon to equip for this shot, such as m4a1."},
            "stance": {"type": "string", "minLength": 1, "description": "A stance ID from the player's character profile, such as crouch, to place the player in for this shot. Default the profile's start stance. A stance that is not in the profile, or does not fit where the player stands, fails the capture with the reason."},
            "orbit": orbit(),
            "rig": {"type": "string", "minLength": 1, "description": "A camera rig from the project's camera profile to show the shot through. See describe's rigs."},
            "rig_orbit": rig_orbit(),
            "pose": pose(),
            "wait_frames": {"type": "integer", "minimum": 1, "description": "Frames before the screenshot. Default 45; the first shot waits at least 240 while assets load. With input, these frames follow the script."},
            "input": input(),
            "visibility": {"type": "boolean", "description": "Also draw an ID pass and return, for each screenshot of this shot, which scene objects it shows by stable object ID: visible pixels, screen box, the share of the projected area that is visible, the object covering it, and a state (visible, partly_hidden, hidden, off_screen, behind_camera). Costs one extra render on the screenshot frames only."},
            "focus": {"type": "array", "maxItems": MAX_FOCUS, "uniqueItems": true, "items": {"type": "string", "minLength": 1}, "description": "Stable object IDs this shot is about. Implies visibility; each screenshot warns when one of them is hidden, outside the frame, behind the camera or not drawn, such as \"door-3 is hidden behind wall-2 (0 of 5,210 projected pixels visible)\"."}
        }
    })
}

fn orbit() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["yaw_degrees", "distance"],
        "description": "Show the player's body from a camera circling them instead of their own view. Yaw 0 looks at their front, 90 at their left side; with aim, the body shoulders the weapon. The camera circles one of height, focus or target; by default a point just below the eyes.",
        "properties": {
            "yaw_degrees": {"type": "number"},
            "pitch_degrees": {"type": "number", "minimum": -80, "maximum": 80},
            "distance": {"type": "number", "minimum": 0.3, "maximum": 20},
            "height": {"type": "number", "minimum": 0, "maximum": 3, "description": "The point the camera circles, in metres above the player's feet."},
            "focus": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "The point the camera circles, relative to the player's feet and facing: [right, up, forward] metres."},
            "target": {"type": "string", "description": "A named point the game reports, such as feet, hands, head or weapon. See describe."}
        }
    })
}

fn rig_orbit() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["yaw_degrees", "pitch_degrees", "distance", "center_offset"],
        "description": "Show an orbit rig named by rig from this yaw, pitch and distance, in the rig's own terms, kept within its limits.",
        "properties": {
            "yaw_degrees": {"type": "number"},
            "pitch_degrees": {"type": "number"},
            "distance": {"type": "number", "exclusiveMinimum": 0},
            "center_offset": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "Moves the rig's centre [right, up, back] metres in the player's facing frame, such as [0, 0.9, 0] for 0.9 m higher."}
        }
    })
}

fn pose() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["motion"],
        "description": "Hold a motion's animation at a fixed phase while the player stands still. With strip, take that many frames through one cycle from phase, returned as one image.",
        "properties": {
            "motion": {"type": "string", "description": "A motion the game declares, such as walk or crouch_walk. See describe."},
            "phase": {"type": "number", "minimum": 0, "exclusiveMaximum": 1, "description": "Fraction of one cycle. Default 0."},
            "strip": {"type": "integer", "minimum": 2, "maximum": MAX_STRIP_FRAMES, "description": "Frames through one cycle, joined four to a row."}
        }
    })
}

fn input() -> Value {
    let step = json!({
        "type": "object", "additionalProperties": false,
        "required": ["frames"],
        "properties": {
            "actions": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Input action IDs from the project's input section, such as move-forward, aim or fire. Empty waits."},
            "frames": {"type": "integer", "minimum": 1, "description": "Frames to hold the actions, at about 60 a second."},
            "turn_degrees": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Turn over the step as [yaw, pitch] degrees: left and up are positive."},
            "shot": {"type": "string", "pattern": "^[a-z0-9-]+$", "description": "Also save a screenshot with this name when the step ends."}
        }
    });
    json!({
        "type": "array", "maxItems": 16,
        "description": "Scripted play after the player is placed: each step holds input actions by pressing their current bindings, as a player would. The first shot's script starts after the 240-frame warm-up.",
        "items": step
    })
}
