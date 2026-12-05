//! Steps that raise older character profiles to the current version.

use serde_json::{Map, Value, json};

use crate::kinds::MigrationContext;

/// Version 2 added tier direction limits, tier locks and stamina drains.
/// A version 1 profile had none of them, so every tier applies in any
/// direction, nothing locks a tier and nothing drains stamina.
pub(super) fn tier_rules_and_drains(
    value: &mut Value,
    _: &MigrationContext<'_>,
) -> Result<(), String> {
    let profile = object(value, "the profile")?;
    let tiers = profile
        .get_mut("tiers")
        .and_then(Value::as_array_mut)
        .ok_or("the profile has no tiers list")?;
    for (index, tier) in tiers.iter_mut().enumerate() {
        object(tier, &format!("tier {index}"))?.insert("directions".into(), json!({"kind": "any"}));
    }
    let controls = profile
        .get_mut("controls")
        .ok_or("the profile has no controls")?;
    object(controls, "the controls")?.insert("tier_locks".into(), json!({}));
    profile.insert("drains".into(), json!([]));
    Ok(())
}

fn object<'a>(value: &'a mut Value, what: &str) -> Result<&'a mut Map<String, Value>, String> {
    value
        .as_object_mut()
        .ok_or_else(|| format!("{what} is not a JSON object"))
}
