use super::*;

/// A two-post frame with a beam across the top, standing on a floor, and a
/// crate beside it that belongs to no structure.
fn shack(structure: &str) -> String {
    format!(
        r#"{{
  "version": 4,
  "groups": [
    {{"id": "shack", "name": "Shack", "members": ["post-a", "post-b", "beam"], "structure": {structure}}}
  ],
  "objects": [
    {{"id": "floor", "center": [0, -0.5, 0], "size": [20, 1, 20], "color": [9, 9, 9], "solid": true}},
    {{"id": "post-a", "center": [-1, 1, 0], "size": [0.2, 2, 0.2], "color": [9, 9, 9], "solid": true}},
    {{"id": "post-b", "center": [1, 1, 0], "size": [0.2, 2, 0.2], "color": [9, 9, 9], "solid": true}},
    {{"id": "beam", "center": [0, 2.1, 0], "size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": true}},
    {{"id": "crate", "center": [4, 0.5, 0], "size": [1, 1, 1], "color": [9, 9, 9], "solid": true}}
  ]
}}"#
    )
}

/// A version 4 scene raised to the current version, then loaded.
fn load(legacy: &str) -> Result<Scene, SceneError> {
    Scene::from_json(&crate::scene_fixture::upgrade(legacy, "room.json"))
}

fn error(structure: &str) -> String {
    steelgum_platform::error_chain::ErrorChain(&load(&shack(structure)).unwrap_err()).to_string()
}

#[test]
fn infers_glue_between_touching_pieces_and_anchors() {
    let scene = load(&shack(
        r#"{"density": 600, "glue": 5000, "densities": {"beam": 800}, "bonds": [{"between": ["floor", "post-a"], "glue": 9000}]}"#,
    ))
    .unwrap();
    let [layout] = scene.structures().try_into().unwrap();
    assert_eq!(layout.group, "shack");
    let pieces: Vec<_> = layout
        .pieces
        .iter()
        .map(|piece| (piece.object.id.as_str(), piece.density))
        .collect();
    assert_eq!(pieces, [("post-a", 600.), ("post-b", 600.), ("beam", 800.)]);
    let bonds: Vec<_> = layout
        .bonds
        .iter()
        .map(|bond| (bond.piece.as_str(), bond.other.clone(), bond.glue))
        .collect();
    assert_eq!(
        bonds,
        [
            ("post-a", BondEnd::Piece("beam".into()), 5000.),
            ("post-a", BondEnd::Anchor("floor".into()), 9000.),
            ("post-b", BondEnd::Piece("beam".into()), 5000.),
            ("post-b", BondEnd::Anchor("floor".into()), 5000.),
        ]
    );
    let top = &layout.bonds[0];
    assert_eq!(top.point, [-1., 2., 0.]);
    assert!((top.span - 0.2).abs() < 1e-6);
}

#[test]
fn edges_and_gaps_do_not_glue() {
    let object = |center: [f32; 3]| SceneObject {
        id: "box".into(),
        uuid: crate::identity::Uuid::mint(),
        name: None,
        center,
        size: [1.; 3],
        color: [0; 3],
        blocks: crate::CollisionLayers::ALL,
        rotation: None,
        behavior: None,
        properties: BTreeMap::new(),
        material: None,
        mover: None,
        interactable: None,
        light: None,
    };
    let origin = object([0.; 3]);
    assert!(contact(&origin, &object([1., 0., 0.])).is_some());
    assert!(contact(&origin, &object([1.004, 0., 0.])).is_some());
    assert!(contact(&origin, &object([1.01, 0., 0.])).is_none());
    // Boxes that meet only along an edge share no face.
    assert!(contact(&origin, &object([1., 1., 0.])).is_none());
}

#[test]
fn rejects_invalid_structures_with_the_reason() {
    for (structure, fragment) in [
        (r#"{"density": 0, "glue": 1}"#, "density must be"),
        (r#"{"density": 1, "glue": -2}"#, "glue must be"),
        (
            r#"{"density": 1, "glue": 1, "densities": {"crate": 5}}"#,
            "densities names \"crate\"",
        ),
        (
            r#"{"density": 1, "glue": 1, "bonds": [{"between": ["post-a", "post-b"], "glue": 3}]}"#,
            "faces touching",
        ),
        (
            r#"{"density": 1, "glue": 1, "bonds": [{"between": ["floor", "crate"], "glue": 3}]}"#,
            "at least one of its pieces",
        ),
        (
            r#"{"density": 1, "glue": 1, "bonds": [{"between": ["beam", "post-a"], "glue": 3}, {"between": ["post-a", "beam"], "glue": 4}]}"#,
            "listed twice",
        ),
        (r#"{"density": 1, "glue": 1, "colour": 1}"#, "unknown field"),
    ] {
        let error = error(structure);
        assert!(error.contains(fragment), "{structure}: {error}");
    }
}

#[test]
fn pieces_must_block_movement_and_structures_cannot_nest() {
    let source = shack(r#"{"density": 1, "glue": 1}"#);
    let pass_through = source.replace(
        r#""size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": true"#,
        r#""size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": false"#,
    );
    let error = load(&pass_through).unwrap_err().to_string();
    assert!(
        error.contains("piece \"beam\" must block movement"),
        "{error}"
    );

    let nested = source.replace(
        r#"["post-a", "post-b", "beam"], "structure": {"density": 1, "glue": 1}}"#,
        r#"["posts", "beam"], "structure": {"density": 1, "glue": 1}},
    {"id": "posts", "name": "Posts", "members": ["post-a", "post-b"], "structure": {"density": 1, "glue": 1}}"#,
    );
    let error = load(&nested).unwrap_err().to_string();
    assert!(error.contains("structures cannot nest"), "{error}");
}

#[test]
fn pieces_of_another_structure_are_not_anchors() {
    let source = shack(r#"{"density": 1, "glue": 1}"#)
        .replace(
            r#""members": ["post-a", "post-b", "beam"]"#,
            r#""members": ["post-a", "post-b"]"#,
        )
        .replace(
            r#"    {"id": "shack""#,
            r#"    {"id": "lintel", "name": "Lintel", "members": ["beam"], "structure": {"density": 1, "glue": 1}},
    {"id": "shack""#,
        );
    let scene = load(&source).unwrap();
    for layout in scene.structures() {
        assert!(
            layout
                .bonds
                .iter()
                .all(|bond| matches!(&bond.other, BondEnd::Anchor(id) if id == "floor")),
            "{:?}",
            layout.bonds
        );
    }
}

#[test]
fn rotated_pieces_are_rejected_and_rotated_objects_do_not_anchor() {
    let source = shack(r#"{"density": 1, "glue": 1}"#);
    let turned_beam = source.replace(
        r#""size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": true"#,
        r#""size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": true, "rotation": [0, 10, 0]"#,
    );
    let error = load(&turned_beam).unwrap_err().to_string();
    assert!(error.contains("piece \"beam\" is rotated"), "{error}");

    let turned_floor = source.replace(
        r#""size": [20, 1, 20], "color": [9, 9, 9], "solid": true"#,
        r#""size": [20, 1, 20], "color": [9, 9, 9], "solid": true, "rotation": [0, 45, 0]"#,
    );
    let scene = load(&turned_floor).unwrap();
    let [layout] = scene.structures().try_into().unwrap();
    assert!(
        layout
            .bonds
            .iter()
            .all(|bond| matches!(bond.other, BondEnd::Piece(_))),
        "{:?}",
        layout.bonds
    );
}

#[test]
fn round_trips_the_authored_block() {
    let source = shack(
        r#"{"density": 600, "glue": 5000, "bonds": [{"between": ["beam", "post-b"], "glue": 7000}]}"#,
    );
    let scene = load(&source).unwrap();
    let reloaded = Scene::from_json(&scene.to_json().unwrap()).unwrap();
    assert_eq!(reloaded.groups(), scene.groups());
}

#[test]
fn deleting_a_piece_drops_its_glue_settings_and_duplicating_keeps_the_structure() {
    use crate::scene_edit::{GroupEdit, SceneEdit, apply_scene_edit};
    let directory = tempfile::tempdir().unwrap();
    let path = std::path::Path::new("room.json");
    let mut text = crate::scene_fixture::upgrade(
        &shack(
            r#"{"density": 600, "glue": 5000, "densities": {"beam": 800}, "bonds": [{"between": ["beam", "post-b"], "glue": 7000}, {"between": ["floor", "post-a"], "glue": 9000}]}"#,
        ),
        path,
    );
    std::fs::write(directory.path().join(path), &text).unwrap();
    let mut apply = |edit| {
        text = apply_scene_edit(directory.path(), path, &text, edit)
            .unwrap()
            .after;
        Scene::from_json(&text).unwrap()
    };

    let scene = apply(SceneEdit::Group(GroupEdit::Duplicate {
        group: "shack".into(),
    }));
    let copy = scene.groups().last().unwrap().structure.clone().unwrap();
    let label = |uuid: &crate::identity::Uuid| scene.label_of(*uuid).unwrap().to_owned();
    assert_eq!(
        copy.densities.keys().map(label).collect::<Vec<_>>(),
        ["beam-copy-1"]
    );
    let kept: Vec<_> = copy
        .bonds
        .iter()
        .map(|bond| bond.between.each_ref().map(label))
        .collect();
    assert_eq!(
        kept,
        [["beam-copy-1".to_owned(), "post-b-copy-1".to_owned()]]
    );
    assert_eq!(scene.structures().len(), 2);

    let scene = apply(SceneEdit::Delete { id: "beam".into() });
    let structure = scene.group("shack").unwrap().structure.clone().unwrap();
    assert!(structure.densities.is_empty());
    assert_eq!(structure.bonds.len(), 1);
    let scene = apply(SceneEdit::Delete { id: "floor".into() });
    assert!(
        scene
            .group("shack")
            .unwrap()
            .structure
            .as_ref()
            .unwrap()
            .bonds
            .is_empty()
    );
}
