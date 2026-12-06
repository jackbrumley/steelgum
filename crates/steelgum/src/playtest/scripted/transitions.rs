//! The scene transitions a route expects, against those the game reported.

use std::path::{Path, PathBuf};

use super::ExpectedTransition;
use crate::identity::Uuid;
use crate::playtest::RouteNames;
use crate::playtest::report::{Assertion, SceneTransition};

/// Compare the transitions a route expects with those the game reported,
/// naming the first that differs.
pub fn transition_assertion(
    expected: &[ExpectedTransition],
    observed: &[SceneTransition],
    names: &RouteNames,
) -> Assertion {
    // Each expected transition as the game reports one. A UUID no scene
    // file has is shown as itself, and matches nothing.
    let expected: Vec<SceneTransition> = expected
        .iter()
        .map(|transition| {
            let scene = |uuid: Uuid| {
                names
                    .scene(uuid)
                    .map_or_else(|_| PathBuf::from(uuid.to_string()), Path::to_owned)
            };
            let object = |uuid: Uuid| {
                names
                    .object(uuid)
                    .map_or_else(|_| uuid.to_string(), |(_, label)| label.to_owned())
            };
            SceneTransition {
                tick: 0,
                from: scene(transition.from),
                exit: object(transition.exit),
                to: scene(transition.to),
                arrival: object(transition.arrival),
            }
        })
        .collect();
    let same = |expected: &SceneTransition, observed: &SceneTransition| {
        expected.from == observed.from
            && expected.exit == observed.exit
            && expected.to == observed.to
            && expected.arrival == observed.arrival
    };
    let describe = |from: &Path, exit: &str, to: &Path, arrival: &str| {
        format!("{} / {exit} → {} / {arrival}", from.display(), to.display())
    };
    let first_change = (0..expected.len().max(observed.len())).find(|&index| {
        match (expected.get(index), observed.get(index)) {
            (Some(expected), Some(observed)) => !same(expected, observed),
            _ => true,
        }
    });
    let mut assertion = Assertion {
        id: "transitions".into(),
        label: "Scene transitions".into(),
        passed: first_change.is_none(),
        detail: format!("{} expected transitions matched", expected.len()),
        scene: None,
        object: None,
        state: None,
        observed: None,
        tick: None,
    };
    if let Some(index) = first_change {
        let wanted = expected.get(index);
        let actual = observed.get(index);
        assertion.detail = format!(
            "Step {}. Expected {}. Observed {}.",
            index + 1,
            wanted.map_or_else(
                || "no transition".to_owned(),
                |t| describe(&t.from, &t.exit, &t.to, &t.arrival)
            ),
            actual.map_or_else(
                || "no transition".to_owned(),
                |t| describe(&t.from, &t.exit, &t.to, &t.arrival)
            ),
        );
        assertion.scene = wanted
            .map(|t| t.from.clone())
            .or_else(|| actual.map(|t| t.from.clone()));
        assertion.object = wanted
            .map(|t| t.exit.clone())
            .or_else(|| actual.map(|t| t.exit.clone()));
    }
    assertion
}
