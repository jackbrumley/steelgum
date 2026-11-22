//! The MCP definition of `steelgum_render`.

use serde_json::{Value, json};

use super::TOOL;
use super::request::{DEFAULT_SIZE, MAX_PITCH, MAX_SWATCHES, MAX_VIEWS};

pub(crate) fn definition() -> Value {
    let point = json!({"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3});
    json!({
        "name": TOOL,
        "description": "Render still PNGs of one thing in isolation, on a plain background with studio lighting: no scene, HUD or motion. The subject is a model asset (a .glb or .gltf file, or a Steelgum preview model .json such as a posed body export), scene objects and groups by stable ID, drawn with their preview models or as boxes with their surface materials, or surface material swatches. Each view is an orbit camera or an orthographic side view. Returns each image inline and the subject's world bounds; render a fitted view first, then use the bounds to aim close-ups with focus and distance. Views use world axes, as steelgum_play does: orbit yaw 0 and ortho front look from -Z toward +Z, the front of a subject facing -Z; yaw 90 and ortho left look from -X. Images over 1 MiB are returned only by png_path. Runs offscreen without a window; the first render takes a few seconds while shaders compile.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["views"],
            "properties": {
                "asset": {"type": "string", "minLength": 1, "description": "Project-relative .glb, .gltf or preview model .json. Use this or objects and groups."},
                "scene": {"type": "string", "minLength": 1, "description": "Project-relative scene for objects and groups. Defaults to the starting scene."},
                "objects": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Stable object IDs to render, with their preview models when steelgum.json binds one."},
                "groups": {"type": "array", "items": {"type": "string", "minLength": 1}, "description": "Group IDs whose objects to render."},
                "materials": {"type": "array", "items": {"type": "string", "minLength": 1}, "maxItems": MAX_SWATCHES, "description": "Surface material IDs from steelgum_materials, shown as 1 m swatch cubes reading left to right from the front. Use this alone, without asset, scene, objects or groups."},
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
                            "focus": {"description": "World [x, y, z] this view looks at, replacing the call's focus.", "allOf": [point]}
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
