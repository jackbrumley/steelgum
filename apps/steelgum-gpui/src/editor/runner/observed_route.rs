use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use steelgum::{Behavior, project::resolve_project_path, scene_links::LinkedScenes};

use super::{ROUTE_DIRECTORY, ReviewWindow, RunResult, report::SceneTransition};

pub(super) fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("Could not read {}", path.display()))
}

pub(super) fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Clone)]
pub(super) struct ObservedRoute {
    source: PathBuf,
    route_sha256: String,
    start: PathBuf,
    transitions: Vec<SceneTransition>,
}

impl ObservedRoute {
    pub(super) fn from_run(run: &RunResult) -> Result<Self> {
        let route_sha256 = run
            .route_sha256
            .clone()
            .context("Run the source route again before saving its observations")?;
        ensure!(
            run.has_observed_route(),
            "The playtest did not report room transitions"
        );
        Ok(Self {
            source: run.route.clone(),
            route_sha256,
            start: run.scene.clone(),
            transitions: run.report.transitions.clone(),
        })
    }

    fn validate_links(&self, root: &Path) -> Result<()> {
        let rooms = LinkedScenes::load(root, &self.start)?;
        let mut room = self.start.as_path();
        for transition in &self.transitions {
            ensure!(
                transition.from == room,
                "The observed transitions do not start at the reported scene"
            );
            let exit = rooms
                .get(room)
                .and_then(|file| file.scene.object(&transition.exit));
            ensure!(
                matches!(
                    exit.and_then(|object| object.behavior.as_ref()),
                    Some(Behavior::EnterScene { scene, arrival })
                        if *scene == transition.to && *arrival == transition.arrival
                ),
                "Rerun the source route. Exit {} in {} no longer matches the observation",
                transition.exit,
                room.display()
            );
            room = &transition.to;
        }
        Ok(())
    }

    fn read_source(&self, root: &Path, directory: &Path) -> Result<Vec<u8>> {
        ensure!(
            self.source.parent() == Some(Path::new(ROUTE_DIRECTORY))
                && self
                    .source
                    .extension()
                    .is_some_and(|extension| extension == "json"),
            "The source must be a JSON route in the playtests folder"
        );
        let source = resolve_project_path(root, &self.source)?;
        ensure!(
            source.parent() == Some(directory)
                && source.file_name() == self.source.file_name()
                && source.is_file(),
            "The original route changed location"
        );
        let bytes = read(&source)?;
        ensure!(
            fingerprint(&bytes) == self.route_sha256,
            "The original route changed. Run it again before saving observations"
        );
        Ok(bytes)
    }

    fn save(self, root: &Path) -> Result<PathBuf> {
        let directory = resolve_project_path(root, Path::new(ROUTE_DIRECTORY))?;
        let original = self.read_source(root, &directory)?;
        self.validate_links(root)?;

        let mut document: serde_json::Map<String, serde_json::Value> =
            serde_json::from_slice(&original).context("Could not read the original route JSON")?;
        document.insert("scene".into(), json!(self.start));
        let expected = self
            .transitions
            .iter()
            .map(|transition| {
                json!({
                    "from": transition.from,
                    "exit": transition.exit,
                    "to": transition.to,
                    "arrival": transition.arrival,
                })
            })
            .collect();
        document.insert(
            "expected_transitions".into(),
            serde_json::Value::Array(expected),
        );

        let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
        serde_json::to_writer_pretty(temporary.as_file_mut(), &document)?;
        temporary.write_all(b"\n")?;
        ensure!(
            resolve_project_path(root, Path::new(ROUTE_DIRECTORY))? == directory,
            "The playtests folder moved while saving"
        );
        self.read_source(root, &directory)?;

        let stem = self
            .source
            .file_stem()
            .context("The route has no filename")?;
        for index in 1..=1000 {
            let mut name = OsString::from(stem);
            name.push("-observed");
            if index > 1 {
                name.push(format!("-{index}"));
            }
            name.push(".json");
            match temporary.persist_noclobber(directory.join(&name)) {
                Ok(_) => return Ok(Path::new(ROUTE_DIRECTORY).join(name)),
                Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    temporary = error.file;
                }
                Err(error) => return Err(error.error).context("Could not save the observed route"),
            }
        }
        anyhow::bail!("There are already 1000 observed copies of this route")
    }
}

impl RunResult {
    pub(super) fn has_observed_route(&self) -> bool {
        !self.report.transitions.is_empty()
            && self
                .report
                .assertions
                .iter()
                .any(|assertion| assertion.id == "transitions")
    }
}

impl ReviewWindow {
    pub(super) fn save_observed_route(
        &mut self,
        route: Result<ObservedRoute, String>,
        cx: &mut Context<Self>,
    ) {
        if self.project_busy() || self.definitions.playtests.saving_observed {
            return;
        }
        let Some((root, _)) = self.project.source.as_ref() else {
            return;
        };
        let root = root.clone();
        let route = match route {
            Ok(route) => route,
            Err(error) => {
                self.definitions.playtests.observed_status = Some(Err(error));
                cx.notify();
                return;
            }
        };
        self.definitions.playtests.saving_observed = true;
        self.definitions.playtests.observed_status = None;
        cx.spawn(async move |entity, cx| {
            let worktree = root.clone();
            let saved = cx
                .background_executor()
                .spawn(async move { route.save(&worktree) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view
                    .project
                    .source
                    .as_ref()
                    .is_none_or(|(source, _)| *source != root)
                {
                    return;
                }
                let tests = &mut view.definitions.playtests;
                tests.saving_observed = false;
                tests.observed_status = Some(
                    saved
                        .as_ref()
                        .cloned()
                        .map_err(|error| format!("{error:#}")),
                );
                if let Ok(route) = saved {
                    if !tests.routes.contains(&route) {
                        tests.routes.push(route.clone());
                        tests.routes.sort();
                    }
                    view.open_playtest_history(route, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_route_with_observed_links_under_a_unique_name() -> Result<()> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        std::fs::create_dir(root.join(ROUTE_DIRECTORY))?;
        std::fs::create_dir(root.join("scenes"))?;
        std::fs::write(
            root.join("scenes/start.json"),
            r#"{
            "version":1,"objects":[{
                "id":"exit","center":[0,0,0],"size":[1,1,1],"color":[10,20,30],"solid":false,
                "behavior":{"kind":"enter_scene","scene":"scenes/room-copy.json","arrival":"arrival"}
            }]
        }"#,
        )?;
        std::fs::write(
            root.join("scenes/room-copy.json"),
            r#"{
            "version":1,"objects":[{
                "id":"arrival","center":[0,0,0],"size":[1,1,1],"color":[10,20,30],"solid":false
            }]
        }"#,
        )?;
        let source = PathBuf::from("playtests/route.json");
        let original = json!({
            "steps": [{"forward":1,"strafe":0,"ticks":8}],
            "expected_door": "door",
            "expected_trigger": "plate",
            "expected_transitions": [],
        });
        let original_bytes = serde_json::to_vec(&original)?;
        std::fs::write(root.join(&source), &original_bytes)?;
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
        assert_eq!(std::fs::read(root.join(&source))?, original_bytes);
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(first))?)?;
        assert_eq!(saved["scene"], "scenes/start.json");
        assert_eq!(saved["steps"], original["steps"]);
        assert_eq!(saved["expected_door"], original["expected_door"]);
        assert_eq!(saved["expected_trigger"], original["expected_trigger"]);
        assert_eq!(
            saved["expected_transitions"],
            json!([{
                "from": "scenes/start.json", "exit": "exit",
                "to": "scenes/room-copy.json", "arrival": "arrival",
            }])
        );
        std::fs::write(root.join(&source), b"{}")?;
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
