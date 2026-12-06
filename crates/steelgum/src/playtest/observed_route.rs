//! Save the room transitions a run observed as a new route that expects them.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::identity::Uuid;

use super::{PlaytestError, ROUTE_DIRECTORY, RunResult, ensure, fingerprint, read_file};
use crate::Behavior;
use crate::playtest::report::SceneTransition;
use crate::project::resolve_project_path;
use crate::scene_links::LinkedScenes;

#[derive(Clone, Debug)]
pub struct ObservedRoute {
    source: PathBuf,
    route_sha256: String,
    start: PathBuf,
    transitions: Vec<SceneTransition>,
}

impl RunResult {
    /// Whether the run reported room transitions that can become a new route.
    pub fn has_observed_route(&self) -> bool {
        !self.report.transitions.is_empty()
            && self
                .report
                .assertions
                .iter()
                .any(|assertion| assertion.id == "transitions")
    }
}

impl ObservedRoute {
    pub fn from_run(run: &RunResult) -> Result<Self, PlaytestError> {
        let route_sha256 = run.route_sha256.clone().ok_or_else(|| {
            PlaytestError::Invalid(
                "Run the source route again before saving its observations".into(),
            )
        })?;
        ensure(run.has_observed_route(), || {
            "The playtest did not report room transitions".to_owned()
        })?;
        Ok(Self {
            source: run.route.clone(),
            route_sha256,
            start: run.scene.clone(),
            transitions: run.report.transitions.clone(),
        })
    }

    /// Check that every observed exit still leads where it did, and return
    /// the route's start scene and transitions by UUID.
    fn validate_links(&self, root: &Path) -> Result<(Uuid, Vec<Value>), PlaytestError> {
        let rooms = LinkedScenes::load(root, &self.start)?;
        let start = rooms
            .get(&self.start)
            .map(|file| file.scene.uuid())
            .ok_or_else(|| {
                PlaytestError::Invalid(format!("{} no longer loads", self.start.display()))
            })?;
        let mut expected_all = Vec::new();
        let mut room = self.start.as_path();
        for transition in &self.transitions {
            ensure(transition.from == room, || {
                "The observed transitions do not start at the reported scene".to_owned()
            })?;
            let exit = rooms
                .get(room)
                .and_then(|file| file.scene.object(&transition.exit));
            // The exit stores UUIDs; the observation names the scene by
            // path and the arrival by label.
            let destination = rooms.get(&transition.to).map(|file| &file.scene);
            let expected = destination
                .and_then(|scene| Some((scene.uuid(), scene.uuid_of(&transition.arrival)?)));
            ensure(
                matches!(
                    exit.and_then(|object| object.behavior.as_ref()),
                    Some(Behavior::EnterScene { scene, arrival })
                        if expected == Some((*scene, *arrival))
                ),
                || {
                    format!(
                        "Rerun the source route. Exit {} in {} no longer matches the observation",
                        transition.exit,
                        room.display()
                    )
                },
            )?;
            if let (Some(exit), Some((to, arrival))) = (exit, expected) {
                let from = rooms
                    .get(room)
                    .map(|file| file.scene.uuid())
                    .ok_or_else(|| {
                        PlaytestError::Invalid(format!("{} no longer loads", room.display()))
                    })?;
                let exit = exit.uuid;
                expected_all
                    .push(json!({"from": from, "exit": exit, "to": to, "arrival": arrival}));
            }
            room = &transition.to;
        }
        Ok((start, expected_all))
    }

    fn read_source(&self, root: &Path, directory: &Path) -> Result<Vec<u8>, PlaytestError> {
        ensure(
            self.source.parent() == Some(Path::new(ROUTE_DIRECTORY))
                && self
                    .source
                    .extension()
                    .is_some_and(|extension| extension == "json"),
            || "The source must be a JSON route in the playtests folder".to_owned(),
        )?;
        let source = resolve_project_path(root, &self.source)?;
        ensure(
            source.parent() == Some(directory)
                && source.file_name() == self.source.file_name()
                && source.is_file(),
            || "The original route changed location".to_owned(),
        )?;
        let bytes = read_file(&source)?;
        ensure(fingerprint(&bytes) == self.route_sha256, || {
            "The original route changed. Run it again before saving observations".to_owned()
        })?;
        Ok(bytes)
    }

    /// Write a copy of the source route that starts at the observed scene and
    /// expects the observed transitions. Returns the new route's project path.
    pub fn save(self, root: &Path) -> Result<PathBuf, PlaytestError> {
        let directory = resolve_project_path(root, Path::new(ROUTE_DIRECTORY))?;
        let original = self.read_source(root, &directory)?;
        let (start, expected) = self.validate_links(root)?;

        let mut document: serde_json::Map<String, serde_json::Value> =
            crate::json_text::parse_value(&original)
                .and_then(serde_json::from_value)
                .map_err(PlaytestError::json(
                    "Could not read the original route JSON",
                ))?;
        document.insert("scene".into(), json!(start));
        document.insert(
            "expected_transitions".into(),
            serde_json::Value::Array(expected),
        );

        let failed = PlaytestError::io;
        let mut text = serde_json::to_vec_pretty(&document)
            .map_err(PlaytestError::json("Could not save the observed route"))?;
        text.push(b'\n');
        ensure(
            resolve_project_path(root, Path::new(ROUTE_DIRECTORY))? == directory,
            || "The playtests folder moved while saving".to_owned(),
        )?;
        self.read_source(root, &directory)?;

        let stem = self
            .source
            .file_stem()
            .ok_or_else(|| PlaytestError::Invalid("The route has no filename".into()))?;
        for index in 1..=1000 {
            let mut name = OsString::from(stem);
            name.push("-observed");
            if index > 1 {
                name.push(format!("-{index}"));
            }
            name.push(".json");
            if crate::file_edit::create_new(&directory.join(&name), text.as_slice())
                .map_err(failed("Could not save the observed route"))?
            {
                return Ok(Path::new(ROUTE_DIRECTORY).join(name));
            }
        }
        Err(PlaytestError::Invalid(
            "There are already 1000 observed copies of this route".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_route_with_observed_links_under_a_unique_name() -> Result<(), PlaytestError> {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let write = |path: &str, bytes: &[u8]| std::fs::write(root.join(path), bytes).unwrap();
        let scene = |path: &str, legacy: &[u8]| {
            let legacy = std::str::from_utf8(legacy).unwrap();
            write(path, crate::scene_fixture::upgrade(legacy, path).as_bytes());
        };
        std::fs::create_dir(root.join(ROUTE_DIRECTORY)).unwrap();
        std::fs::create_dir(root.join("scenes")).unwrap();
        scene(
            "scenes/start.json",
            br#"{
            "version":1,"objects":[{
                "id":"exit","center":[0,0,0],"size":[1,1,1],"color":[10,20,30],"solid":false,
                "behavior":{"kind":"enter_scene","scene":"scenes/room-copy.json","arrival":"arrival"}
            }]
        }"#,
        );
        scene(
            "scenes/room-copy.json",
            br#"{
            "version":1,"objects":[{
                "id":"arrival","center":[0,0,0],"size":[1,1,1],"color":[10,20,30],"solid":false
            }]
        }"#,
        );
        let source = PathBuf::from("playtests/route.json");
        let original = json!({
            "kind": "steelgum.playtest-route",
            "version": 2,
            "steps": [{"forward":1,"strafe":0,"ticks":8}],
            "expected_door": "door",
            "expected_trigger": "plate",
            "expected_transitions": [],
        });
        let original_bytes = serde_json::to_vec(&original).unwrap();
        write("playtests/route.json", &original_bytes);
        let route = || ObservedRoute {
            source: source.clone(),
            route_sha256: fingerprint(&original_bytes),
            start: "scenes/start.json".into(),
            transitions: vec![SceneTransition {
                tick: 3,
                from: "scenes/start.json".into(),
                exit: "exit".into(),
                to: "scenes/room-copy.json".into(),
                arrival: "arrival".into(),
            }],
        };
        let first = route().save(root)?;
        let second = route().save(root)?;
        assert_eq!(first, Path::new("playtests/route-observed.json"));
        assert_eq!(second, Path::new("playtests/route-observed-2.json"));
        assert_eq!(std::fs::read(root.join(&source)).unwrap(), original_bytes);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join(first)).unwrap()).unwrap();
        let scene = |path: &str| json!(crate::scene_fixture::scene(path));
        let object = |path: &str, label: &str| json!(crate::scene_fixture::object(path, label));
        assert_eq!(saved["scene"], scene("scenes/start.json"));
        assert_eq!(saved["kind"], original["kind"]);
        assert_eq!(saved["version"], original["version"]);
        assert_eq!(saved["steps"], original["steps"]);
        assert_eq!(saved["expected_door"], original["expected_door"]);
        assert_eq!(saved["expected_trigger"], original["expected_trigger"]);
        assert_eq!(
            saved["expected_transitions"],
            json!([{
                "from": scene("scenes/start.json"),
                "exit": object("scenes/start.json", "exit"),
                "to": scene("scenes/room-copy.json"),
                "arrival": object("scenes/room-copy.json", "arrival"),
            }])
        );
        write("playtests/route.json", b"{}");
        assert!(
            route()
                .save(root)
                .unwrap_err()
                .to_string()
                .contains("changed")
        );
        Ok(())
    }
}
