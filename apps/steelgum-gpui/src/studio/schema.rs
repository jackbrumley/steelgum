//! The MCP definition of `steelgum_render`.

use serde_json::{Value, json};

use super::TOOL;
use super::posed_request::{DEFAULT_GAP, MAX_ASSETS, locomotion_schema};
use super::request::{DEFAULT_SIZE, MAX_PITCH, MAX_SWATCHES, MAX_VIEWS};

pub(crate) fn definition() -> Value {
    let point = json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    let model = json!({"type": "string", "minLength": 1, "pattern": "\\.(glb|gltf)$"});
    json!({
        "name": TOOL,
        "description": "Render still PNGs of one thing in isolation, on a plain background with studio lighting: no scene, HUD or motion. The subject is a model asset by path (a .glb or .gltf file, or a Steelgum preview model .json such as a posed body export), scene objects and groups by stable ID, drawn with their preview models or as boxes with their surface materials, or surface material swatches. Each view is an orbit camera or an orthographic side view. Returns each image inline and the subject's world bounds; render a fitted view first, then use the bounds to aim close-ups with focus and distance. Views use world axes, as steelgum_play does: orbit yaw 0 and ortho front look from -Z toward +Z, the front of a subject facing -Z; yaw 90 and ortho left look from -X. glTF models face +Z, so their front is at yaw 180 and ortho back. Images over 1 MiB are returned only by png_path. Skinned assets on one skeleton (assets) are posed together: each binds to the skeleton by joint name, and pose picks a clip and time (a .clip.json file, a GLB animation, or a gait or posture baked from a locomotion profile through a rig map), a fit to a posed preview model, or the rest pose, plus optional joint overrides. Clip attachments are drawn too. A view with focus_joint frames that joint and the geometry it and the joints below it move. clearance measures each asset against the first (the body) by default. Posed assets are drawn with their material colours, not textures. Runs offscreen without a window; the first render takes a few seconds while shaders compile.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["views"],
            "properties": {
                "path": {"type": "string", "minLength": 1, "description": "Project-relative .glb, .gltf or preview model .json. Use this or objects and groups. With pose, clearance or a focus_joint view it is posed like a one-item assets list."},
                "assets": {
                    "type": "array", "minItems": 1, "maxItems": MAX_ASSETS,
                    "description": "Skinned assets on one skeleton, posed together and bound by joint name. List inner layers first.",
                    "items": {
                        "type": "object", "additionalProperties": false, "required": ["path"],
                        "properties": {
                            "path": {"description": "Project-relative .glb or .gltf.", "allOf": [model]},
                            "hide_joints": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Leave out triangles lying wholly on these joints, as a game hides a surface another asset covers."}
                        }
                    }
                },
                "skeleton": {"description": "Project-relative GLB whose skin defines the skeleton. Defaults to the first asset with a skin.", "allOf": [model]},
                "pose": {
                    "type": "object", "additionalProperties": false,
                    "description": "The pose for assets. Omit for the rest pose.",
                    "properties": {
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
                        "time": {"type": "number", "minimum": 0, "description": "Seconds into the clip. Default 0; past the end holds the last keys."},
                        "in_place": {"type": "boolean", "description": "Drop the clip's root motion so the skeleton stays at the origin."},
                        "fit_preview": {"type": "string", "minLength": 1, "description": "Instead of a clip: a preview model .json of the skeleton's asset posed elsewhere, whose first parts are that asset's primitives in order. The pose is fitted to it and its other parts are drawn as they are."},
                        "joints": {
                            "type": "object",
                            "description": "Local overrides by joint name, relative to the parent joint, applied last.",
                            "additionalProperties": {
                                "type": "object", "additionalProperties": false,
                                "properties": {
                                    "rotation": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4, "description": "Quaternion [x, y, z, w]."},
                                    "euler_degrees": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "Degrees about X, then Y, then Z, each about the axes the previous rotation left (intrinsic XYZ)."},
                                    "translation": {"description": "Metres from the parent joint.", "allOf": [point]},
                                    "relative": {"type": "boolean", "description": "Apply after the sampled rotation and add to the sampled translation, instead of replacing them."}
                                }
                            }
                        }
                    }
                },
                "clearance": {
                    "type": "object", "additionalProperties": false,
                    "description": "Measure posed assets' vertices against another asset's surface: the smallest distance (negative passes through), where it occurs, and the joints with vertices through or nearer than gap. Against a closed (watertight) shell the sign is a true inside test. An open shell, such as most garments, has no inside: within 3 gaps (at least 5 mm) the nearest face's side gives the sign, and farther vertices are measured unsigned and counted as unsigned, with inner_open true.",
                    "properties": {
                        "gap": {"type": "number", "minimum": 0, "maximum": 0.25, "description": format!("Metres. Default {DEFAULT_GAP}.")},
                        "pairs": {
                            "description": "Which assets to measure. \"first\" (the default) measures every asset against the first, such as each garment against the body. \"all\" measures every asset against each one before it. Or list {outer, inner} pairs by asset path.",
                            "oneOf": [
                                {"type": "string", "enum": ["first", "all"]},
                                {"type": "array", "minItems": 1, "items": {
                                    "type": "object", "additionalProperties": false, "required": ["outer", "inner"],
                                    "properties": {"outer": {"type": "string", "minLength": 1}, "inner": {"type": "string", "minLength": 1}}
                                }}
                            ]
                        }
                    }
                },
                "scene": {"type": "string", "minLength": 1, "description": "Project-relative scene for objects and groups. Defaults to the starting scene."},
                "objects": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Stable object IDs to render, with their preview models when steelgum.json binds one."},
                "groups": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Group IDs whose objects to render."},
                "materials": {"type": "array", "items": {"type": "string", "minLength": 1}, "maxItems": MAX_SWATCHES, "description": "Surface material IDs from steelgum_materials, shown as 1 m swatch cubes reading left to right from the front. Use this alone, without path, scene, objects or groups."},
                "views": {
                    "type": "array", "minItems": 1, "maxItems": MAX_VIEWS,
                    "items": {
                        "type": "object", "additionalProperties": false,
                        "required": ["name"],
                        "properties": {
                            "name": {"type": "string", "pattern": "^[a-z0-9-]{1,64}$", "description": "Image file stem."},
                            "orbit": {
                                "type": "object", "additionalProperties": false,
                                "required": ["yaw_degrees"],
                                "description": "A perspective camera circling the focus.",
                                "properties": {
                                    "yaw_degrees": {"type": "number", "description": "0 looks from -Z toward +Z, 90 from -X."},
                                    "pitch_degrees": {"type": "number", "minimum": -MAX_PITCH, "maximum": MAX_PITCH, "description": "Positive looks down from above. Default 0."},
                                    "distance": {"type": "number", "minimum": 0.05, "maximum": 200, "description": "Metres from the focus. Omit to fit the whole subject."}
                                }
                            },
                            "ortho": {"type": "string", "enum": ["front", "back", "left", "right", "top", "below"], "description": "An orthographic view of that side of the subject."},
                            "frame": {"type": "number", "minimum": 0.01, "maximum": 200, "description": "Visible height of an ortho view in metres. Omit to fit the subject."},
                            "focus": {"description": "World [x, y, z] this view looks at, replacing the call's focus.", "allOf": [point]},
                            "focus_joint": {"type": "string", "minLength": 1, "description": "A skeleton joint to frame: look at the geometry it and the joints below it move, fitted when orbit distance or ortho frame is omitted. Use orbit distance as the framing distance."}
                        }
                    }
                },
                "focus": {"description": "World [x, y, z] the views look at. Defaults to the centre of the subject's bounds.", "allOf": [point]},
                "size": {"type": "array", "items": {"type": "integer", "minimum": 64, "maximum": 1280}, "minItems": 2, "maxItems": 2, "description": format!("[width, height] in pixels. Default {DEFAULT_SIZE:?}.")},
                "background": {"type": "array", "items": {"type": "integer", "minimum": 0, "maximum": 255}, "minItems": 3, "maxItems": 3, "description": "Background sRGB colour. Default a neutral grey."},
                "show_bounds": {"type": "boolean", "description": "Draw the subject's bounding box, and X (red), Y (green) and Z (blue) axes from its minimum corner."}
            }
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::definition;
    use crate::studio::request::RenderArgs;

    /// A single model and each posed asset are both named by `path`.
    #[test]
    fn models_are_named_by_path() {
        let schema = &definition()["inputSchema"]["properties"];
        assert!(schema["path"].is_object());
        assert!(schema.get("asset").is_none());
        assert_eq!(schema["assets"]["items"]["required"], json!(["path"]));
        let views = json!([{"name": "front", "ortho": "front"}]);
        let parsed: RenderArgs =
            serde_json::from_value(json!({"path": "a.glb", "views": views})).unwrap();
        assert_eq!(parsed.path.as_deref(), Some(std::path::Path::new("a.glb")));
        let old = serde_json::from_value::<RenderArgs>(json!({"asset": "a.glb", "views": views}));
        assert!(
            old.unwrap_err()
                .to_string()
                .contains("unknown field `asset`")
        );
    }
}
