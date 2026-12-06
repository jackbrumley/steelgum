//! Finding a record by its UUID, and the references a delete would leave.

use std::collections::BTreeSet;
use std::path::Path;

use super::*;

fn find_query(root: &Path, query: Query) -> Result<ReferenceReport, String> {
    find_references(root, &query).map_err(|error| ErrorChain(&error).to_string())
}

#[test]
fn a_uuid_finds_its_one_record_and_every_reference_to_it() {
    let folder = fixture();
    let root = folder.path();
    let door = crate::scene_fixture::object("scenes/room.json", "door");
    let report = find(root, &door.to_string());
    assert_eq!((report.id.as_str(), report.uuid), ("door", Some(door)));
    assert_eq!(
        places(&report.definitions),
        set(&[(
            "scenes/room.json",
            "/objects/4/id",
            RefKind::ObjectDefinition
        )]),
        "the shed's door is another record"
    );
    let kinds: BTreeSet<RefKind> = report.references.iter().map(|found| found.kind).collect();
    assert!(
        kinds.contains(&RefKind::TriggerTarget)
            && kinds.contains(&RefKind::GameplayBindingObject)
            && kinds.contains(&RefKind::PlaytestObject),
        "{kinds:?}"
    );
    // A label names both doors and reports no single UUID.
    assert_eq!(find(root, "door").uuid, None);
    let shed = crate::scene_fixture::object("scenes/shed.json", "door");
    let only_shed = find(root, &shed.to_string());
    assert_eq!(only_shed.definitions.len(), 1);
    assert!(
        only_shed.references.is_empty(),
        "{:?}",
        only_shed.references
    );

    let brick =
        crate::identity::Uuid::derive(crate::scene_fixture::project(), "material", None, "brick");
    let material = find(root, &brick.to_string());
    assert_eq!(material.id, "brick");
    assert_eq!(material.references[0].kind, RefKind::MaterialAssignment);
    let texture = find(root, "01a2421a-2bcd-7f3c-b60b-49c1773f6c72");
    assert_eq!(texture.id, "textures/brick.png");
    assert_eq!(texture.references[0].kind, RefKind::MaterialTexture);

    let query = |id: String, kind| Query {
        id,
        kind,
        ..Query::default()
    };
    let wrong = find_query(root, query(door.to_string(), Some(IdKind::Material))).unwrap_err();
    assert!(
        wrong.contains("is a scene object or group, not a surface material"),
        "{wrong}"
    );
    let elsewhere = find_query(
        root,
        Query {
            scene: Some("scenes/yard.json".into()),
            ..query(door.to_string(), None)
        },
    )
    .unwrap_err();
    assert!(
        elsewhere.contains("is in scenes/room.json, not in scenes/yard.json"),
        "{elsewhere}"
    );
    let unknown = crate::identity::Uuid::mint();
    let missing = find_query(root, query(unknown.to_string(), None)).unwrap_err();
    assert!(
        missing.contains("no record in the project has the UUID"),
        "{missing}"
    );
}

#[test]
fn a_delete_finds_references_that_store_the_records_uuid() {
    let folder = fixture();
    let root = folder.path();
    // The room's exit stores the yard arrival's UUID, not its label.
    let arrive = crate::scene_fixture::object("scenes/yard.json", "arrive");
    let yard = scene("scenes/yard.json");
    let mut emptied: serde_json::Value = serde_json::from_str(&yard).unwrap();
    emptied["objects"] = serde_json::json!([]);
    let dangling = dangling_references(
        root,
        Path::new("scenes/yard.json"),
        &emptied.to_string(),
        &[("arrive".to_owned(), arrive)],
    )
    .unwrap();
    assert_eq!(
        places(&dangling.references),
        set(&[(
            "scenes/room.json",
            "/objects/6/behavior/arrival",
            RefKind::ExitArrival
        )])
    );
}
