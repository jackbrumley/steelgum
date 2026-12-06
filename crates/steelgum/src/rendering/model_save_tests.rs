//! Writing preview model files: [`super::save::save_preview_model`] and the document
//! edit it shares with `steelgum_edit_document`.

use std::path::Path;

use serde_json::{Value, json};

use super::save::{PreviewModelSave, save_preview_model};
use super::{MeshPart, PreviewModel, StaticModel};
use crate::documents::{self, DocumentError, IdentityAction};
use crate::json_patch::PatchOp;
use crate::kinds::{EngineKind, KindContext, NamedFiles};
use steelgum_platform::error_chain::ErrorChain;

const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Test",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": null
}
"#;

const PREVIEW: &str = "assets/door.preview.json";

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("steelgum.json"), MANIFEST).unwrap();
    folder
}

/// One triangle, lifted by `height`, so two calls give different geometry.
fn triangle(height: f32) -> Vec<MeshPart> {
    vec![MeshPart::vertex_coloured(
        vec![[0., height, 0.], [1., height, 0.], [0., height + 0.1, 0.]],
        vec![[0., 0., 1.]; 3],
        vec![[0.8, 0.2, 0.2, 1.]; 3],
        vec![0, 1, 2],
        0.5,
        0.,
    )]
}

fn stored(root: &Path) -> Value {
    let text = std::fs::read(root.join(PREVIEW)).unwrap();
    crate::json_text::parse_value(&text).unwrap()
}

fn sha(root: &Path) -> String {
    documents::read(root, PREVIEW).unwrap().sha256
}

/// The receipt of a save that wrote the file.
fn written(save: PreviewModelSave) -> crate::documents::DocumentReceipt {
    match save {
        PreviewModelSave::Written { receipt, uuid } => {
            assert_eq!(
                serde_json::from_str::<Value>(&receipt.after).unwrap()["uuid"],
                uuid.to_string()
            );
            *receipt
        }
        PreviewModelSave::Unchanged { .. } => panic!("expected a write: {save:?}"),
    }
}

fn patch(value: Value) -> Vec<PatchOp> {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_new_file_gets_its_header_and_a_minted_uuid() {
    let folder = project();
    let root = folder.path();
    let receipt = written(save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap());
    assert!(receipt.created);
    let [minted] = receipt.identity.as_slice() else {
        panic!("one identity change: {:?}", receipt.identity);
    };
    assert_eq!(minted.action(), IdentityAction::Minted);
    assert_eq!(minted.kind(), crate::references::IdKind::PreviewModel);
    assert_eq!(minted.id(), PREVIEW);
    let value = stored(root);
    assert_eq!(value["kind"], PreviewModel::ID.as_str());
    assert_eq!(value["version"], PreviewModel::VERSION);
    assert_eq!(value["uuid"], minted.uuid().to_string());
    let text = std::fs::read_to_string(root.join(PREVIEW)).unwrap();
    let header = format!(
        r#"{{"kind":"{}","version":{},"uuid":"{}","parts":"#,
        PreviewModel::ID.as_str(),
        PreviewModel::VERSION,
        minted.uuid()
    );
    assert!(text.starts_with(&header), "{text}");
    assert_eq!(text.lines().count(), 1, "compact text: {text}");
    // Stored floats keep the decimal the f32 holds.
    assert!(text.contains("[0.8,0.2,0.2,1.0]"), "{text}");
    assert_eq!(
        StaticModel::read(&root.join(PREVIEW)).unwrap().parts.len(),
        1
    );
}

#[test]
fn a_replace_keeps_the_uuid_and_changes_the_parts() {
    let folder = project();
    let root = folder.path();
    save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    let before = stored(root);
    let receipt =
        written(save_preview_model(root, PREVIEW, &triangle(2.), Some(&sha(root))).unwrap());
    assert!(!receipt.created);
    assert!(receipt.identity.is_empty(), "{:?}", receipt.identity);
    let after = stored(root);
    assert_eq!(after["uuid"], before["uuid"]);
    assert_eq!(after["parts"][0]["positions"][0], json!([0.0, 2.0, 0.0]));
}

#[test]
fn saving_the_same_parts_again_writes_nothing() {
    let folder = project();
    let root = folder.path();
    let first = save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    let text = std::fs::read_to_string(root.join(PREVIEW)).unwrap();
    let again = save_preview_model(root, PREVIEW, &triangle(0.), Some(&sha(root))).unwrap();
    let PreviewModelSave::Unchanged { sha256, uuid } = &again else {
        panic!("expected no write: {again:?}");
    };
    assert_eq!(*uuid, first.uuid());
    assert_eq!(sha256, first.sha256());
    assert_eq!(std::fs::read_to_string(root.join(PREVIEW)).unwrap(), text);
}

#[test]
fn a_stale_save_of_unchanged_parts_is_still_refused() {
    let folder = project();
    let root = folder.path();
    save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    let old = sha(root);
    save_preview_model(root, PREVIEW, &triangle(1.), Some(&old)).unwrap();
    let stale = save_preview_model(root, PREVIEW, &triangle(1.), Some(&old)).unwrap_err();
    assert!(matches!(stale, DocumentError::Stale { .. }), "{stale:?}");
}

#[test]
fn a_stale_replace_or_a_second_create_is_refused() {
    let folder = project();
    let root = folder.path();
    save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    let old = sha(root);
    save_preview_model(root, PREVIEW, &triangle(1.), Some(&old)).unwrap();
    let stale = save_preview_model(root, PREVIEW, &triangle(2.), Some(&old)).unwrap_err();
    assert!(matches!(stale, DocumentError::Stale { .. }), "{stale:?}");
    let again = save_preview_model(root, PREVIEW, &triangle(2.), None).unwrap_err();
    assert!(matches!(again, DocumentError::Exists { .. }), "{again:?}");
    assert_eq!(
        stored(root)["parts"][0]["positions"][0],
        json!([0.0, 1.0, 0.0])
    );
}

#[test]
fn an_edit_that_changes_or_removes_the_file_uuid_is_refused() {
    let folder = project();
    let root = folder.path();
    save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    let other = "01900000-0000-7000-8000-0000000000f2";
    for operation in [
        json!([{"op": "replace", "path": "/uuid", "value": other}]),
        json!([{"op": "remove", "path": "/uuid"}]),
    ] {
        let error =
            documents::edit(root, PREVIEW, Some(&sha(root)), None, &patch(operation)).unwrap_err();
        let message = ErrorChain(&error).to_string();
        assert!(message.contains("A file's UUID never changes"), "{message}");
    }
}

#[test]
fn edit_document_creates_a_preview_model_with_a_minted_uuid() {
    let folder = project();
    let root = folder.path();
    let parts = serde_json::to_value(triangle(0.)).unwrap();
    let name = "assets/previews/crate.json";
    let receipt = documents::edit(
        root,
        name,
        None,
        None,
        &patch(json!([{"op": "add", "path": "/parts", "value": parts}])),
    )
    .unwrap();
    assert_eq!(receipt.kind.as_deref(), Some(PreviewModel::ID.as_str()));
    assert_eq!(receipt.identity[0].action(), IdentityAction::Minted);
    assert!(StaticModel::read(&root.join(name)).is_ok());
    // A new file never brings its own UUID.
    let brought = json!({"kind": PreviewModel::ID.as_str(), "version": PreviewModel::VERSION,
        "uuid": "01900000-0000-7000-8000-0000000000f3", "parts": parts});
    let error = documents::edit(
        root,
        "assets/previews/barrel.json",
        None,
        Some(&brought),
        &[],
    )
    .unwrap_err();
    assert!(
        ErrorChain(&error)
            .to_string()
            .contains("tool mints the file's UUID"),
        "{error}"
    );
}

#[test]
fn only_a_preview_model_path_is_saved() {
    let folder = project();
    let error =
        save_preview_model(folder.path(), "playtests/walk.json", &triangle(0.), None).unwrap_err();
    assert!(
        ErrorChain(&error)
            .to_string()
            .contains("not a preview model file"),
        "{error}"
    );
}

#[test]
fn the_example_and_a_saved_file_pass_the_full_kind_load() {
    let kind = crate::kinds::engine_kind::<PreviewModel>().unwrap();
    let folder = project();
    let root = folder.path();
    let context = KindContext {
        root,
        document: Path::new(PREVIEW),
        named_files: NamedFiles::Check,
    };
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../schemas/steelgum.preview-model/example.json");
    let text = std::fs::read(example).unwrap();
    kind.load(crate::json_text::parse_value(&text).unwrap(), &context)
        .unwrap();
    save_preview_model(root, PREVIEW, &triangle(0.), None).unwrap();
    kind.load(stored(root), &context).unwrap();
}
