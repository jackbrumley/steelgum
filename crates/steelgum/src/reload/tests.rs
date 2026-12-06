use super::*;

const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
  "object_properties":[{"id":"cover","label":"Cover","kind":"choice","choices":["shield"]}]}"#;

const ROOM: &str = r#"{"version":5,"objects":[
  {"id":"wall","center":[0,1,0],"size":[4,2,0.2],"color":[9,9,9],"solid":true,"material":"paint"}
]}"#;

// The material UUID the scene migration derives from the label `paint`.
const MATERIALS: &str = r#"{"kind":"steelgum.surface-materials","version":2,"materials":[
  {"id":"paint","uuid":"79cf1ecc-9df0-54a6-9178-7516345ac41d","name":"Paint","roughness":0.5,"uv":{"projection":"world_box","tile_size":1}}
]}"#;

struct Project {
    folder: tempfile::TempDir,
}

impl Project {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let project = Self { folder };
        project.write("steelgum.json", MANIFEST);
        project.write_scene(ROOM);
        project.write("materials.json", MATERIALS);
        project
    }

    /// Write a version 5 scene, raised to the current version, as the room.
    fn write_scene(&self, legacy: &str) {
        self.write(
            "scenes/room.json",
            &crate::scene_fixture::upgrade(legacy, "scenes/room.json"),
        );
    }

    fn root(&self) -> &Path {
        self.folder.path()
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.root().join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }

    fn watcher(&self) -> ProjectWatcher {
        let mut watcher = ProjectWatcher::new(self.root());
        watcher.watch_scene(Path::new("scenes/room.json"));
        watcher
    }
}

fn rejection(reloads: Vec<Reload>) -> (PathBuf, String) {
    match reloads.as_slice() {
        [Reload::Rejected { path, reason }] => (path.clone(), reason.clone()),
        other => panic!("expected one rejection, got {other:?}"),
    }
}

#[test]
fn reports_each_valid_scene_change_once() {
    let project = Project::new();
    let mut watcher = project.watcher();
    assert!(
        watcher.poll().is_empty(),
        "the starting content is the baseline"
    );

    project.write_scene(&ROOM.replace("[0,1,0]", "[2,1,0]"));
    let reloads = watcher.poll();
    let [Reload::Scene { path, scene }] = reloads.as_slice() else {
        panic!("expected a scene reload, got {reloads:?}");
    };
    assert_eq!(path, Path::new("scenes/room.json"));
    assert_eq!(scene.object("wall").unwrap().center, [2., 1., 0.]);
    assert!(watcher.poll().is_empty());

    // Saving the same bytes again is not a change.
    project.write_scene(&ROOM.replace("[0,1,0]", "[2,1,0]"));
    assert!(watcher.poll().is_empty());

    watcher.unwatch_scene(Path::new("scenes/room.json"));
    project.write_scene(ROOM);
    assert!(watcher.poll().is_empty());
}

#[test]
fn rejects_a_scene_the_game_could_not_use_and_recovers() {
    let project = Project::new();
    let mut watcher = project.watcher();

    project.write("scenes/room.json", "{\"version\":5,\"objects\":[");
    let (path, _) = rejection(watcher.poll());
    assert_eq!(path, Path::new("scenes/room.json"));
    assert!(watcher.poll().is_empty(), "a rejection is reported once");

    project.write_scene(&ROOM.replace("\"paint\"", "\"marble\""));
    let (_, reason) = rejection(watcher.poll());
    assert!(reason.contains("\"wall\" uses material"), "{reason}");

    let typed = ROOM.replace(
        "\"material\":\"paint\"",
        "\"properties\":{\"cover\":\"glass\"}",
    );
    project.write_scene(&typed);
    let (_, reason) = rejection(watcher.poll());
    assert!(reason.contains("glass"), "{reason}");

    project.write_scene(ROOM);
    assert!(matches!(watcher.poll().as_slice(), [Reload::Scene { .. }]));
}

#[test]
fn reloads_registered_documents_through_their_kind() {
    let project = Project::new();
    let mut watcher = project.watcher();

    project.write("materials.json", &MATERIALS.replace("0.5", "0.75"));
    let reloads = watcher.poll();
    let [Reload::Document { path, kind, value }] = reloads.as_slice() else {
        panic!("expected a document reload, got {reloads:?}");
    };
    assert_eq!(path, Path::new("materials.json"));
    assert_eq!(kind, "steelgum.surface-materials");
    assert_eq!(value["materials"][0]["roughness"], 0.75);

    project.write("materials.json", &MATERIALS.replace("0.5", "7"));
    let (_, reason) = rejection(watcher.poll());
    assert!(
        reason.contains("/materials/0/roughness: 7 is above the maximum 1"),
        "{reason}"
    );

    std::fs::remove_file(project.root().join("materials.json")).unwrap();
    let (_, reason) = rejection(watcher.poll());
    assert!(reason.contains("removed"), "{reason}");
    project.write("materials.json", MATERIALS);
    assert!(matches!(
        watcher.poll().as_slice(),
        [Reload::Document { .. }]
    ));
}

#[test]
fn reports_a_broken_manifest_once_and_keeps_following() {
    let project = Project::new();
    let mut watcher = project.watcher();
    project.write("steelgum.json", "{");
    let (path, _) = rejection(watcher.poll());
    assert_eq!(path, Path::new("steelgum.json"));
    assert!(watcher.poll().is_empty());

    project.write("steelgum.json", MANIFEST);
    project.write("materials.json", &MATERIALS.replace("0.5", "0.25"));
    assert!(matches!(
        watcher.poll().as_slice(),
        [Reload::Document { .. }]
    ));
}

#[test]
fn lists_changed_paths_including_the_manifest_without_loading_them() {
    let project = Project::new();
    let mut watcher = project.watcher();
    assert!(watcher.changes().is_empty());

    // A broken scene is still a change; the caller loads and reports it.
    project.write("scenes/room.json", "{");
    project.write(
        "steelgum.json",
        &MANIFEST.replace("\"Test\"", "\"Renamed\""),
    );
    assert_eq!(
        watcher.changes(),
        [
            PathBuf::from("scenes/room.json"),
            PathBuf::from("steelgum.json")
        ]
    );
    assert!(watcher.changes().is_empty());
}

#[test]
fn follows_a_project_whose_manifest_appears_later() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::write(
        root.join("room.json"),
        crate::scene_fixture::upgrade(ROOM, "room.json"),
    )
    .unwrap();
    let mut watcher = ProjectWatcher::new(root);
    watcher.watch_scene(Path::new("room.json"));
    assert!(watcher.changes().is_empty());

    std::fs::write(root.join("steelgum.json"), MANIFEST).unwrap();
    assert_eq!(watcher.changes(), [PathBuf::from("steelgum.json")]);
    std::fs::write(root.join("materials.json"), MATERIALS).unwrap();
    assert_eq!(watcher.changes(), [PathBuf::from("materials.json")]);
}

#[test]
fn reports_a_missing_manifest_on_the_first_poll() {
    let folder = tempfile::tempdir().unwrap();
    let mut watcher = ProjectWatcher::new(folder.path());
    let (path, reason) = rejection(watcher.poll());
    assert_eq!(path, Path::new("steelgum.json"));
    assert!(reason.contains("missing"), "{reason}");
    assert!(watcher.poll().is_empty());
}
