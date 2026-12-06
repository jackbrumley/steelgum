//! The MCP definition of `steelgum_animation_strip`.

use serde_json::{Value, json};

use super::super::posed_request::{MAX_ASSETS, locomotion_schema};
use super::super::request::MAX_PITCH;
use super::TOOL;
use super::request::{
    FRAME_SIZE, MAX_FPS, MAX_FRAME_VIEWS, MAX_IMAGES, MAX_STRIP_TIMES, MAX_STRIP_VIEWS,
    MAX_THRESHOLD, MAX_TRAILS, MAX_TURNTABLE, STRIP_SIZE,
};

pub(crate) fn definition() -> Value {
    let model = json!({"type": "string", "minLength": 1, "pattern": "\\.(glb|gltf)$"});
    let point = json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    let joints = json!({"type": "array", "items": {"type": "string", "minLength": 1}, "maxItems": MAX_TRAILS});
    let seconds = json!({"type": "number", "minimum": 0});
    json!({
        "name": TOOL,
        "description": format!("View an animation clip on skinned assets at several times and from several views, and measure it. Draws any clip (a .clip.json file, a GLB animation, or a gait or posture baked from a steelgum.locomotion-profile onto the skeleton through a steelgum.rig-map) on assets bound to one skeleton by joint name, as steelgum_render poses them, in one offscreen render. mode strip returns one labelled PNG grid inline: a row per view named on the left, a column per time labelled in seconds. mode frames writes one PNG per view and time and returns their paths only. Overlays: ground (default on), a checked floor at the lowest point of the skinned meshes in the rest pose; skeleton, bones and joints drawn through the body; trails, the paths of chosen joints over the whole clip; contacts, a green ring under a joint while it is within the threshold height of the ground. The result also returns numbers: per drawn frame the time, the root position with root motion and each contact joint's state, and per contact joint the total horizontal slide in metres while in contact and the contact intervals, measured over the whole clip at 60 samples per second with root motion applied. A planted foot should show a slide near 0. travel root_motion moves the body and keeps the camera still; in_place plays it on the spot; treadmill plays it on the spot with the ground and trails scrolling back by the root's travel. Views use steelgum_render's cameras: orbit, ortho sides and focus_joint, which follows that joint in each frame. At most {MAX_STRIP_TIMES} times and {MAX_STRIP_VIEWS} views in a strip, {MAX_IMAGES} images in all. Posed assets are drawn with their material colours, not textures."),
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["assets", "clip", "times", "views"],
            "properties": {
                "assets": {
                    "type": "array", "minItems": 1, "maxItems": MAX_ASSETS,
                    "description": "Skinned assets on one skeleton, bound by joint name.",
                    "items": {
                        "type": "object", "additionalProperties": false, "required": ["path"],
                        "properties": {
                            "path": {"description": "Project-relative .glb or .gltf.", "allOf": [model]},
                            "hide_joints": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Leave out triangles lying wholly on these joints."}
                        }
                    }
                },
                "skeleton": {"description": "Project-relative GLB whose skin defines the skeleton. Defaults to the first asset with a skin.", "allOf": [model]},
                "clip": {
                    "type": "object", "additionalProperties": false,
                    "description": "One of: a Steelgum animation clip file, an animation stored in a GLB, or a locomotion bake.",
                    "properties": {
                        "file": {"type": "string", "minLength": 1, "description": "Project-relative .clip.json."},
                        "animation": {"type": "string", "minLength": 1, "description": "Animation name in asset, or in the skeleton's GLB."},
                        "asset": {"description": "GLB holding the animation.", "allOf": [model]},
                        "locomotion": locomotion_schema()
                    }
                },
                "times": {
                    "description": "The clip times to draw: a list of seconds, {count} spread evenly over the clip with both ends included, or {fps, from, to} with from and to defaulting to the clip's start and end.",
                    "oneOf": [
                        {"type": "array", "minItems": 1, "items": seconds},
                        {"type": "object", "additionalProperties": false, "required": ["count"],
                         "properties": {"count": {"type": "integer", "minimum": 1}}},
                        {"type": "object", "additionalProperties": false, "required": ["fps"],
                         "properties": {"fps": {"type": "number", "exclusiveMinimum": 0, "maximum": MAX_FPS}, "from": seconds, "to": seconds}}
                    ]
                },
                "views": {
                    "type": "array", "minItems": 1, "maxItems": MAX_FRAME_VIEWS,
                    "description": format!("Cameras, as in steelgum_render. A strip takes at most {MAX_STRIP_VIEWS}. Without focus or focus_joint, every frame uses one camera fitted to the whole motion."),
                    "items": {
                        "type": "object", "additionalProperties": false, "required": ["name"],
                        "properties": {
                            "name": {"type": "string", "pattern": "^[a-z0-9-]{1,64}$", "description": "Row label and image file stem."},
                            "orbit": {
                                "type": "object", "additionalProperties": false, "required": ["yaw_degrees"],
                                "properties": {
                                    "yaw_degrees": {"type": "number", "description": "0 looks from -Z toward +Z, 90 from -X."},
                                    "pitch_degrees": {"type": "number", "minimum": -MAX_PITCH, "maximum": MAX_PITCH},
                                    "distance": {"type": "number", "minimum": 0.05, "maximum": 200}
                                }
                            },
                            "ortho": {"type": "string", "enum": ["front", "back", "left", "right", "top", "below"]},
                            "frame": {"type": "number", "minimum": 0.01, "maximum": 200, "description": "Visible height of an ortho view in metres."},
                            "focus": {"description": "World [x, y, z] this view looks at.", "allOf": [point]},
                            "focus_joint": {"type": "string", "minLength": 1, "description": "A joint to frame in every frame, with the geometry it and the joints below it move."}
                        }
                    }
                },
                "travel": {"type": "string", "enum": ["root_motion", "in_place", "treadmill"], "description": "Default root_motion."},
                "mode": {"type": "string", "enum": ["strip", "frames"], "description": "Default strip."},
                "overlays": {
                    "type": "object", "additionalProperties": false,
                    "properties": {
                        "ground": {"type": "boolean", "description": "Default true."},
                        "skeleton": {"type": "boolean"},
                        "trails": {"description": "Joints whose paths over the whole clip are drawn.", "allOf": [joints]},
                        "contacts": {
                            "type": "object", "additionalProperties": false, "required": ["joints"],
                            "properties": {
                                "joints": {"description": "Joints to test against the ground, such as feet.", "minItems": 1, "allOf": [joints]},
                                "threshold": {"type": "number", "minimum": 0, "maximum": MAX_THRESHOLD, "description": "Metres above the ground that count as contact. Default: each joint's rest height above the ground plus 3 cm."}
                            }
                        }
                    }
                },
                "turntable_degrees_per_second": {"type": "number", "minimum": -MAX_TURNTABLE, "maximum": MAX_TURNTABLE, "description": "Turn every orbit view by this many degrees per second of clip time."},
                "size": {"type": "array", "items": {"type": "integer", "minimum": 64, "maximum": 1280}, "minItems": 2, "maxItems": 2, "description": format!("[width, height] of each frame in pixels. Default {STRIP_SIZE:?} in a strip, {FRAME_SIZE:?} for frames.")},
                "background": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3}
            }
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The schema's enums and limits match what the request parser accepts.
    #[test]
    fn the_schema_lists_what_the_request_accepts() {
        let tool = definition();
        assert_eq!(tool["name"], TOOL);
        let properties = &tool["inputSchema"]["properties"];
        for travel in properties["travel"]["enum"].as_array().unwrap() {
            serde_json::from_value::<super::super::request::Travel>(travel.clone()).unwrap();
        }
        for mode in properties["mode"]["enum"].as_array().unwrap() {
            serde_json::from_value::<super::super::request::Mode>(mode.clone()).unwrap();
        }
        assert_eq!(
            tool["inputSchema"]["required"],
            json!(["assets", "clip", "times", "views"])
        );
        assert_eq!(
            properties["times"]["oneOf"].as_array().map(Vec::len),
            Some(3)
        );
    }
}
