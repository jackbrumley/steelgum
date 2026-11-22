//! The shot schema for `steelgum_play`, which the game's capture mode reads.
//!
//! Built from separate `json!` values: one nested literal is deep enough to
//! hit the macro's recursion limit.

use serde_json::{Value, json};

pub(super) fn shot() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["name", "position"],
        "properties": {
            "name": {"type": "string", "pattern": "^[a-z0-9-]+$", "description": "Screenshot file stem."},
            "position": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "Player feet as world [x, z]."},
            "yaw_degrees": {"type": "number", "description": "0 faces -Z, 90 faces -X."},
            "pitch_degrees": {"type": "number", "minimum": -88, "maximum": 88},
            "aim": {"type": "boolean", "description": "Raise the weapon to the sights."},
            "weapon": {"type": "string", "minLength": 1, "description": "Game catalogue weapon to equip for this shot, such as m4a1."},
            "stance": {"type": "string", "enum": ["stand", "crouch", "prone"], "description": "The player's stance for this shot. Default stand."},
            "orbit": orbit(),
            "wait_frames": {"type": "integer", "minimum": 1, "description": "Frames before the screenshot. Default 45; the first shot waits at least 240 while assets load. With input, these frames follow the script."},
            "input": input()
        }
    })
}

fn orbit() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["yaw_degrees", "distance"],
        "description": "Show the player's body from a camera circling them instead of their own view. Yaw 0 looks at their front, 90 at their left side; with aim, the body shoulders the weapon.",
        "properties": {
            "yaw_degrees": {"type": "number"},
            "pitch_degrees": {"type": "number", "minimum": -80, "maximum": 80},
            "distance": {"type": "number", "minimum": 0.5, "maximum": 20},
            "height": {"type": "number", "minimum": 0, "maximum": 3, "description": "The point the camera circles, in metres above the player's feet."}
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
