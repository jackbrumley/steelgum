//! The playtest route migration from version 1 to 2: the header, and every
//! scene and object the route names stored as a UUID.
//!
//! Each UUID derives from the project UUID and the path or label it
//! replaces, as the scene migration derives the records' own
//! (`docs/data-formats.md`, "Deterministic IDs for existing records"). An
//! object belongs to the scene its field places it in: a transition's exit
//! to `from`, its arrival to `to`, and an expectation's object to the
//! expectation's `scene`. The expected trigger and door, and an
//! expectation's object without a scene, could be in any scene the route
//! reaches, as version 1 searched them: the step takes the start scene when
//! it defines the label, and otherwise the one scene that does. A label no
//! scene defines, or several scenes do, is refused, naming them.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::identity::files;
use crate::kinds::MigrationContext;
use crate::scene_migration::derived_object;

pub(super) fn upgrade_from_v1(
    value: &mut Value,
    context: &MigrationContext<'_>,
) -> Result<(), String> {
    let project = context.project()?;
    let route = value
        .as_object_mut()
        .ok_or("the route is not a JSON object")?;
    let start = match route.get("scene") {
        Some(scene) => PathBuf::from(text(scene, "/scene")?),
        None => super::route::default_start(context.document)
            .map_err(|error| steelgum_platform::error_chain::ErrorChain(&error).to_string())?,
    };
    let labels = context.labels()?;
    let scene = |path: &str| json!(files::derive(project, Path::new(path)));
    let object = |scene: &Path, label: &str| json!(derived_object(project, scene, label));
    // An object the route may meet in any scene it reaches.
    let anywhere = |label: &str, pointer: &str| -> Result<Value, String> {
        if labels.defines(&start, label) {
            return Ok(object(&start, label));
        }
        match labels.scenes_defining(label).as_slice() {
            [scene] => Ok(object(scene, label)),
            [] => Err(format!("{pointer} names {label:?}, which no scene defines")),
            several => {
                let names: Vec<String> = several
                    .iter()
                    .map(|scene| scene.display().to_string())
                    .collect();
                Err(format!(
                    "{pointer} names {label:?}, which {} define; give the route the scene to look in",
                    names.join(" and ")
                ))
            }
        }
    };
    if let Some(field) = route.get_mut("scene") {
        *field = scene(&text(field, "/scene")?);
    }
    for field in ["expected_trigger", "expected_door"] {
        match route
            .get(field)
            .map(|label| text(label, &format!("/{field}")))
        {
            Some(Ok(label)) if label.is_empty() => {
                route.remove(field);
            }
            Some(Ok(label)) => {
                let found = anywhere(&label, &format!("/{field}"))?;
                route.insert(field.into(), found);
            }
            Some(Err(message)) => return Err(message),
            None => {}
        }
    }
    if let Some(transitions) = route.get_mut("expected_transitions") {
        let transitions = transitions
            .as_array_mut()
            .ok_or("/expected_transitions is not an array")?;
        for (at, transition) in transitions.iter_mut().enumerate() {
            let base = format!("/expected_transitions/{at}");
            let transition = entry(transition, &base)?;
            let from = text(field(transition, "from", &base)?, &format!("{base}/from"))?;
            let to = text(field(transition, "to", &base)?, &format!("{base}/to"))?;
            for (name, place) in [("exit", &from), ("arrival", &to)] {
                if let Some(label) = transition.get_mut(name) {
                    *label = object(Path::new(place), &text(label, &format!("{base}/{name}"))?);
                }
            }
            transition.insert("from".into(), scene(&from));
            transition.insert("to".into(), scene(&to));
        }
    }
    for (base, expectation) in expectations(route)? {
        let place = match expectation.get("scene") {
            Some(path) => Some(PathBuf::from(text(path, &format!("{base}/scene"))?)),
            None => None,
        };
        if let Some(label) = expectation.get_mut("object") {
            let pointer = format!("{base}/object");
            let name = text(label, &pointer)?;
            *label = match &place {
                Some(place) => object(place, &name),
                None => anywhere(&name, &pointer)?,
            };
        }
        if let Some(path) = expectation.get_mut("scene") {
            *path = scene(&text(path, &format!("{base}/scene"))?);
        }
    }
    Ok(())
}

/// An expectation object with its JSON Pointer.
type Located<'a> = (String, &'a mut Map<String, Value>);

/// Every expectation object with its pointer: each step's, then the route's.
fn expectations(route: &mut Map<String, Value>) -> Result<Vec<Located<'_>>, String> {
    let mut found = Vec::new();
    let (steps, expect) = split(route);
    if let Some(steps) = steps {
        let steps = steps.as_array_mut().ok_or("/steps is not an array")?;
        for (step, entry) in steps.iter_mut().enumerate() {
            let Some(expect) = entry.get_mut("expect") else {
                continue;
            };
            collect(expect, &format!("/steps/{step}/expect"), &mut found)?;
        }
    }
    if let Some(expect) = expect {
        collect(expect, "/expect", &mut found)?;
    }
    Ok(found)
}

/// The route's `steps` and `expect`, borrowed together.
fn split(route: &mut Map<String, Value>) -> (Option<&mut Value>, Option<&mut Value>) {
    let mut steps = None;
    let mut expect = None;
    for (key, value) in route.iter_mut() {
        match key.as_str() {
            "steps" => steps = Some(value),
            "expect" => expect = Some(value),
            _ => {}
        }
    }
    (steps, expect)
}

fn collect<'a>(
    expect: &'a mut Value,
    base: &str,
    found: &mut Vec<Located<'a>>,
) -> Result<(), String> {
    let entries = expect
        .as_array_mut()
        .ok_or_else(|| format!("{base} is not an array"))?;
    for (at, expectation) in entries.iter_mut().enumerate() {
        let pointer = format!("{base}/{at}");
        found.push((pointer.clone(), entry(expectation, &pointer)?));
    }
    Ok(())
}

fn entry<'a>(value: &'a mut Value, pointer: &str) -> Result<&'a mut Map<String, Value>, String> {
    value
        .as_object_mut()
        .ok_or_else(|| format!("{pointer} is not an object"))
}

fn field<'a>(entry: &'a Map<String, Value>, name: &str, base: &str) -> Result<&'a Value, String> {
    entry
        .get(name)
        .ok_or_else(|| format!("{base}/{name} is missing"))
}

fn text(value: &Value, pointer: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{pointer} is not a string"))
}
