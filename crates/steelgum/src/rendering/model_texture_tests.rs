//! Texture images of preview model parts: named by file UUID in a project,
//! by path in a file written for one render job.

use std::path::Path;

use serde_json::{Value, json};

use super::{PreviewModel, StaticModel};
use crate::kinds::{FileRef, KindContext, NamedFiles};

const TEXTURE: &str = "01900000-0000-7000-8000-0000000000f1";

/// A one-triangle preview model whose base colour texture is `image`.
fn textured(image: Value) -> Value {
    json!({
        "kind": "steelgum.preview-model",
        "version": 2,
        "uuid": "01900000-0000-7000-8000-0000000000f0",
        "parts": [{
            "positions": [[0, 0, 0], [1, 0, 0], [0, 1, 0]],
            "normals": [[0, 0, 1], [0, 0, 1], [0, 0, 1]],
            "colors": [[1, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 1]],
            "indices": [0, 1, 2],
            "roughness": 0.5,
            "uvs": [[[0, 0], [1, 0], [0, 1]]],
            "material": {
                "base_color": [1, 1, 1, 1],
                "metallic": 0,
                "roughness": 0.5,
                "base_color_texture": {"image": image, "sampler": {"wrap": ["repeat", "repeat"]}}
            }
        }]
    })
}

fn context() -> KindContext<'static> {
    KindContext {
        root: Path::new("."),
        document: Path::new("models/lever.preview.json"),
        named_files: NamedFiles::Skip,
    }
}

fn kind() -> &'static crate::kinds::Kind {
    crate::kinds::engine_kind::<PreviewModel>().unwrap()
}

#[test]
fn a_project_preview_model_names_its_textures_by_file_uuid() {
    let model = textured(json!({"kind": "asset", "file": TEXTURE}));
    let named = kind().named_files(model, &context()).unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(
        named[0].pointer,
        "/parts/0/material/base_color_texture/image/file"
    );
    assert_eq!(
        named[0].file,
        FileRef::Uuid(crate::identity::Uuid::parse(TEXTURE).unwrap())
    );
}

#[test]
fn a_project_preview_model_refuses_a_texture_path() {
    for image in [
        json!({"kind": "file", "path": "textures/paint.png"}),
        json!({"kind": "gltf", "model": "models/lever.glb", "image": 0}),
    ] {
        let error = kind().load(textured(image), &context()).unwrap_err();
        let problem = &error.problems[0];
        assert_eq!(
            problem.pointer,
            "/parts/0/material/base_color_texture/image"
        );
        assert!(
            problem.message.contains("file UUID") && problem.message.contains("--adopt-files"),
            "{}",
            problem.message
        );
    }
}

#[test]
fn a_render_job_file_may_name_textures_by_path() {
    // Steelgum writes posed pieces for one render with absolute paths.
    let model = textured(json!({"kind": "file", "path": "/tmp/job/paint.png"}));
    let text = serde_json::to_vec(&model).unwrap();
    assert_eq!(StaticModel::parse(&text).unwrap().parts.len(), 1);
}
