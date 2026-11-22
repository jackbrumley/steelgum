use std::path::Path;

use super::*;
use crate::scene_edit::{SceneEdit, SceneEditError, apply_scene_edit};

const VERSION_ONE: &str = r#"{
  "version": 1,
  "objects": [
    {"id": "plate", "center": [0, 1, 0], "size": [1, 1, 0.1], "color": [200, 40, 40], "solid": true},
    {"id": "stand", "center": [0, 0.25, 0], "size": [0.2, 0.5, 0.2], "color": [90, 90, 90], "solid": true},
    {"id": "pad", "center": [3, 0, 0], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false, "behavior": {"kind": "open_door_on_enter", "target": "plate", "lift": 1}}
  ]
}
"#;

struct Fixture {
    _directory: tempfile::TempDir,
    root: std::path::PathBuf,
    text: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_owned();
        std::fs::write(root.join("room.json"), VERSION_ONE).unwrap();
        Self {
            _directory: directory,
            root,
            text: VERSION_ONE.to_owned(),
        }
    }

    fn apply(&mut self, edit: SceneEdit) -> String {
        let receipt = apply_scene_edit(&self.root, Path::new("room.json"), &self.text, edit)
            .expect("valid group edit");
        self.text = receipt.after;
        receipt.object_id
    }

    fn group(&mut self, edit: GroupEdit) -> String {
        self.apply(SceneEdit::Group(edit))
    }

    fn scene(&self) -> Scene {
        Scene::from_json(&self.text).unwrap()
    }
}

#[test]
fn version_one_scenes_load_and_gain_version_two_with_their_first_group() {
    let original = Scene::from_json(VERSION_ONE).expect("version 1 still loads");
    assert!(original.groups().is_empty());

    let mut scene = Fixture::new();
    let group = scene.group(GroupEdit::Create {
        members: vec!["plate".into()],
    });
    assert_eq!(group, "group-1");
    assert!(scene.text.contains("\"version\": 2"));
    // Objects keep their exact authored text.
    for line in VERSION_ONE.lines().filter(|line| line.contains("\"id\"")) {
        assert!(scene.text.contains(line), "lost {line}");
    }
    let loaded = scene.scene();
    assert_eq!(loaded.group_of("plate").unwrap().name, "plate group");
    assert_eq!(
        std::fs::read_to_string(scene.root.join("room.json")).unwrap(),
        scene.text
    );
}

#[test]
fn rejects_groups_in_version_one_and_unknown_versions() {
    let grouped = VERSION_ONE.replace(
        "\"objects\"",
        "\"groups\": [{\"id\": \"target\", \"name\": \"Target\", \"members\": [\"plate\"]}],\n  \"objects\"",
    );
    assert!(matches!(
        Scene::from_json(&grouped),
        Err(SceneError::GroupsNeedVersion)
    ));
    assert!(Scene::from_json(&grouped.replace("\"version\": 1", "\"version\": 2")).is_ok());
    assert!(matches!(
        Scene::from_json(&VERSION_ONE.replace("\"version\": 1", "\"version\": 5")),
        Err(SceneError::UnsupportedVersion(5))
    ));
}

#[test]
fn rejects_invalid_groups() {
    let with = |groups: &str| {
        Scene::from_json(
            &VERSION_ONE
                .replace("\"version\": 1", "\"version\": 2")
                .replace(
                    "\"objects\"",
                    &format!("\"groups\": [{groups}],\n  \"objects\""),
                ),
        )
    };
    for groups in [
        r#"{"id":"plate","name":"Clash","members":["stand"]}"#,
        r#"{"id":"target","name":"Empty","members":[]}"#,
        r#"{"id":"target","name":"Ghost","members":["ghost"]}"#,
        r#"{"id":"target","name":" ","members":["plate"]}"#,
        r#"{"id":"a","name":"A","members":["plate"]},{"id":"b","name":"B","members":["plate"]}"#,
        r#"{"id":"a","name":"A","members":["plate"]},{"id":"a","name":"B","members":["stand"]}"#,
    ] {
        assert!(
            matches!(with(groups), Err(SceneError::InvalidGroup(_))),
            "{groups}"
        );
    }
}

#[test]
fn assigns_moves_renames_and_ungroups() {
    let mut scene = Fixture::new();
    let group = scene.group(GroupEdit::Create {
        members: vec!["plate".into()],
    });
    scene.group(GroupEdit::Assign {
        members: vec!["stand".into()],
        group: Some(group.clone()),
    });
    let loaded = scene.scene();
    assert_eq!(loaded.group(&group).unwrap().members, ["plate", "stand"]);
    let (center, size) = loaded.group_bounds(&group).unwrap();
    assert_eq!(center, [0., 0.75, 0.]);
    assert_eq!(size, [1., 1.5, 0.2]);

    scene.group(GroupEdit::Move {
        group: group.clone(),
        offset: [2., 0., -1.],
    });
    let loaded = scene.scene();
    assert_eq!(loaded.object("plate").unwrap().center, [2., 1., -1.]);
    assert_eq!(loaded.object("stand").unwrap().center, [2., 0.25, -1.]);
    assert_eq!(loaded.object("pad").unwrap().center, [3., 0., 0.]);

    scene.apply(SceneEdit::Rename {
        id: group.clone(),
        name: "Target".into(),
    });
    assert_eq!(scene.scene().group(&group).unwrap().name, "Target");

    scene.group(GroupEdit::Assign {
        members: vec!["plate".into()],
        group: None,
    });
    assert_eq!(scene.scene().group(&group).unwrap().members, ["stand"]);
    scene.group(GroupEdit::Ungroup { group });
    let loaded = scene.scene();
    assert!(loaded.groups().is_empty());
    assert_eq!(loaded.objects().len(), 3);
}

#[test]
fn duplicates_a_group_beside_the_original_and_keeps_internal_door_targets() {
    let mut scene = Fixture::new();
    let group = scene.group(GroupEdit::Create {
        members: vec!["plate".into()],
    });
    for object in ["stand", "pad"] {
        scene.group(GroupEdit::Assign {
            members: vec![object.into()],
            group: Some(group.clone()),
        });
    }
    let copy = scene.group(GroupEdit::Duplicate { group });
    let loaded = scene.scene();
    let copied = loaded.group(&copy).unwrap();
    assert_eq!(copied.name, "plate group copy");
    assert_eq!(
        copied.members,
        ["plate-copy-1", "stand-copy-1", "pad-copy-1"]
    );
    // The original spans x -0.5..3.5, so the copy moves 4.25 to the right.
    assert_eq!(
        loaded.object("plate-copy-1").unwrap().center,
        [4.25, 1., 0.]
    );
    assert_eq!(
        loaded.object("pad-copy-1").unwrap().behavior,
        Some(Behavior::OpenDoorOnEnter {
            target: "plate-copy-1".into(),
            lift: 1.,
        })
    );
}

#[test]
fn deleting_or_duplicating_a_member_keeps_groups_valid() {
    let mut scene = Fixture::new();
    let group = scene.group(GroupEdit::Create {
        members: vec!["stand".into()],
    });
    let copy = scene.apply(SceneEdit::Duplicate { id: "stand".into() });
    assert_eq!(
        scene.scene().group(&group).unwrap().members,
        ["stand", &copy]
    );
    scene.apply(SceneEdit::Delete { id: "stand".into() });
    scene.apply(SceneEdit::Delete { id: copy });
    let loaded = scene.scene();
    assert!(loaded.group(&group).is_none());
    // A new box never reuses a group ID.
    let id = scene.group(GroupEdit::Create {
        members: vec!["plate".into()],
    });
    assert_eq!(id, "group-1");
    let added = scene.apply(SceneEdit::AddBox {
        target: [10., 0., 10.],
    });
    assert_eq!(added, "box-1");
}

#[test]
fn groups_several_objects_in_one_edit() {
    let mut scene = Fixture::new();
    let group = scene.group(GroupEdit::Create {
        members: vec!["plate".into(), "stand".into(), "plate".into()],
    });
    let loaded = scene.scene();
    assert_eq!(loaded.group(&group).unwrap().members, ["plate", "stand"]);

    let other = scene.group(GroupEdit::Create {
        members: vec!["pad".into()],
    });
    // Moving every member out of the first group removes it.
    scene.group(GroupEdit::Assign {
        members: vec!["plate".into(), "stand".into()],
        group: Some(other.clone()),
    });
    let loaded = scene.scene();
    assert!(loaded.group(&group).is_none());
    assert_eq!(
        loaded.group(&other).unwrap().members,
        ["pad", "plate", "stand"]
    );

    let receipt = apply_scene_edit(
        &scene.root,
        Path::new("room.json"),
        &scene.text,
        SceneEdit::Group(GroupEdit::Create {
            members: Vec::new(),
        }),
    );
    assert!(matches!(receipt, Err(SceneEditError::NoObjects)));
}

#[test]
fn nests_groups_and_moves_them_as_one() {
    let mut scene = Fixture::new();
    let target = scene.group(GroupEdit::Create {
        members: vec!["plate".into(), "stand".into()],
    });
    let pad = scene.group(GroupEdit::Create {
        members: vec!["pad".into()],
    });
    let all = scene.group(GroupEdit::Create {
        members: vec![target.clone(), pad.clone()],
    });
    let loaded = scene.scene();
    assert_eq!(
        loaded.group(&all).unwrap().members,
        [target.clone(), pad.clone()]
    );
    assert_eq!(loaded.group_of(&target).unwrap().id, all);
    assert_eq!(loaded.group_objects(&all).len(), 3);
    assert!(loaded.is_within("plate", &all));

    scene.group(GroupEdit::Move {
        group: all.clone(),
        offset: [0., 0., -10.],
    });
    let loaded = scene.scene();
    assert_eq!(loaded.object("plate").unwrap().center, [0., 1., -10.]);
    assert_eq!(loaded.object("pad").unwrap().center, [3., 0., -10.]);

    // A group cannot move inside itself.
    let cycle = apply_scene_edit(
        &scene.root,
        Path::new("room.json"),
        &scene.text,
        SceneEdit::Group(GroupEdit::Assign {
            members: vec![all.clone()],
            group: Some(target.clone()),
        }),
    );
    assert!(matches!(cycle, Err(SceneEditError::GroupCycle(_))));

    // Grouping two members of a parent keeps the new group in that parent.
    let inner = scene.group(GroupEdit::Create {
        members: vec![target.clone(), pad.clone()],
    });
    assert_eq!(
        scene.scene().group(&all).unwrap().members,
        std::slice::from_ref(&inner)
    );

    // Ungrouping hands the members to the parent.
    scene.group(GroupEdit::Ungroup { group: inner });
    assert_eq!(
        scene.scene().group(&all).unwrap().members,
        [target.clone(), pad.clone()]
    );
}

#[test]
fn duplicates_nested_groups_and_removes_emptied_parents() {
    let mut scene = Fixture::new();
    let target = scene.group(GroupEdit::Create {
        members: vec!["plate".into(), "stand".into()],
    });
    let all = scene.group(GroupEdit::Create {
        members: vec![target.clone(), "pad".into()],
    });
    let copy = scene.group(GroupEdit::Duplicate { group: all.clone() });
    let loaded = scene.scene();
    let copied = loaded.group(&copy).unwrap();
    assert_eq!(copied.members.len(), 2);
    let inner = loaded.group(&copied.members[0]).unwrap();
    assert_eq!(inner.name, loaded.group(&target).unwrap().name);
    assert_eq!(inner.members, ["plate-copy-1", "stand-copy-1"]);
    assert_eq!(
        loaded.object("pad-copy-1").unwrap().behavior,
        Some(Behavior::OpenDoorOnEnter {
            target: "plate-copy-1".into(),
            lift: 1.,
        })
    );

    for object in ["pad", "plate", "stand"] {
        scene.apply(SceneEdit::Delete { id: object.into() });
    }
    let loaded = scene.scene();
    assert!(loaded.group(&target).is_none());
    assert!(loaded.group(&all).is_none());
    assert!(loaded.group(&copy).is_some());
}

#[test]
fn rejects_group_cycles_and_shared_members() {
    let base = VERSION_ONE.replace("\"version\": 1", "\"version\": 2");
    for groups in [
        r#"{"id":"a","name":"A","members":["b"]},{"id":"b","name":"B","members":["a"]}"#,
        r#"{"id":"a","name":"A","members":["a"]}"#,
        r#"{"id":"a","name":"A","members":["plate"]},{"id":"b","name":"B","members":["a"]},{"id":"c","name":"C","members":["a"]}"#,
    ] {
        let text = base.replace(
            "\"objects\"",
            &format!("\"groups\": [{groups}],\n  \"objects\""),
        );
        assert!(
            matches!(Scene::from_json(&text), Err(SceneError::InvalidGroup(_))),
            "{groups}"
        );
    }
}
