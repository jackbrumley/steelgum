//! The steps that raise stored camera profiles to the current version.
//! Each writes the behaviour the older version had, explicitly.

use serde_json::{Map, Value, json};

/// Version 2 gave shoulder rigs fallback spots. A version 1 shoulder rig
/// only pulled in, which `pull_in` keeps.
pub(super) fn to_version_2(profile: &mut Value) -> Result<(), String> {
    for view in views(profile)? {
        if kind(view) == Some("shoulder") {
            view.insert("fallback".into(), json!({"kind": "pull_in"}));
        }
    }
    Ok(())
}

/// Version 3 added, each with the value that keeps version 2's behaviour:
///
/// - shoulder rigs: `converge_seconds` 0, which follows the aim's hit at
///   once, and `hide_subject_metres` 0, which never hides the subject;
/// - joint eyes: `when_missing` `error`, as a missing joint was before;
/// - orbit rigs: `framing_offset` 0, which frames the centre in the
///   middle, `distance_limits_metres` at the distance at both ends, which
///   keeps it fixed, and `pull_in` `none`, which never pulled in;
/// - overlay lenses: `eyepiece` `square`, the bare picture they drew.
pub(super) fn to_version_3(profile: &mut Value) -> Result<(), String> {
    for view in views(profile)? {
        match kind(view) {
            Some("shoulder") => {
                view.insert("converge_seconds".into(), json!(0.0));
                view.insert("hide_subject_metres".into(), json!(0.0));
            }
            Some("first_person") => {
                let eye = view
                    .get_mut("eye")
                    .and_then(Value::as_object_mut)
                    .ok_or("expected a first-person view to have an eye object")?;
                if kind(eye) == Some("joint") {
                    eye.insert("when_missing".into(), json!("error"));
                }
            }
            Some("orbit") => {
                let distance = view
                    .get("distance")
                    .cloned()
                    .ok_or("expected an orbit view to have a distance")?;
                view.insert("framing_offset".into(), json!(0.0));
                view.insert(
                    "distance_limits_metres".into(),
                    json!([distance.clone(), distance]),
                );
                view.insert("pull_in".into(), json!({"kind": "none"}));
            }
            _ => {}
        }
    }
    for display in displays(profile)? {
        if kind(display) == Some("overlay") {
            display.insert("eyepiece".into(), json!({"kind": "square"}));
        }
    }
    Ok(())
}

/// Version 4 gave shoulder rigs a `pivot` eye point. A version 3 shoulder
/// rig pivoted on the subject's eye height, which `{"kind": "subject"}`
/// keeps. It also added `midpoint` and `subject_point` eyes, which no
/// version 3 profile uses.
pub(super) fn to_version_4(profile: &mut Value) -> Result<(), String> {
    for view in views(profile)? {
        if kind(view) == Some("shoulder") {
            view.insert("pivot".into(), json!({"kind": "subject"}));
        }
    }
    Ok(())
}

/// The `display` object of every lens.
fn displays(profile: &mut Value) -> Result<Vec<&mut Map<String, Value>>, String> {
    profile
        .get_mut("lenses")
        .and_then(Value::as_array_mut)
        .ok_or("expected a lenses list")?
        .iter_mut()
        .map(|lens| {
            lens.get_mut("display")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| "expected each lens to have a display object".to_owned())
        })
        .collect()
}

/// The `view` object of every rig.
fn views(profile: &mut Value) -> Result<Vec<&mut Map<String, Value>>, String> {
    profile
        .get_mut("rigs")
        .and_then(Value::as_array_mut)
        .ok_or("expected a rigs list")?
        .iter_mut()
        .map(|rig| {
            rig.get_mut("view")
                .and_then(Value::as_object_mut)
                .ok_or_else(|| "expected each rig to have a view object".to_owned())
        })
        .collect()
}

fn kind(object: &Map<String, Value>) -> Option<&str> {
    object.get("kind").and_then(Value::as_str)
}
