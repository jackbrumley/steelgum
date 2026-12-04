//! Reading the Asset Studio commands' arguments: numbers, `[x, y, z]`
//! vectors, joint lists and indices, each with the error an agent needs.

use anyhow::{Context as _, Result, bail};
use serde_json::Value;

use super::super::Arguments;
use super::super::table::text;

pub(super) fn required<'a>(arguments: &'a Arguments, name: &str) -> Result<&'a str> {
    text(arguments, name)?.with_context(|| format!("{name} is required."))
}

pub(super) fn number(arguments: &Arguments, name: &str) -> Result<f32> {
    arguments
        .get(name)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .with_context(|| format!("{name} must be a number."))
}

pub(super) fn optional_number(arguments: &Arguments, name: &str) -> Result<Option<f32>> {
    match arguments.get(name) {
        None => Ok(None),
        Some(_) => number(arguments, name).map(Some),
    }
}

/// Three numbers, as `[x, y, z]`.
pub(super) fn vector(arguments: &Arguments, name: &str) -> Result<Option<[f32; 3]>> {
    let Some(value) = arguments.get(name) else {
        return Ok(None);
    };
    let numbers: Vec<f32> = value
        .as_array()
        .filter(|items| items.len() == 3)
        .and_then(|items| {
            items
                .iter()
                .map(|item| item.as_f64().map(|number| number as f32))
                .collect()
        })
        .with_context(|| format!("{name} must be three numbers, [x, y, z]."))?;
    Ok(Some([numbers[0], numbers[1], numbers[2]]))
}

/// A list of joint names, as an array of strings or one comma-separated string.
pub(super) fn names(arguments: &Arguments, name: &str) -> Result<Option<Vec<String>>> {
    let Some(value) = arguments.get(name) else {
        return Ok(None);
    };
    let list: Vec<String> = match value {
        Value::String(text) => text
            .split(',')
            .map(str::trim)
            .filter(|joint| !joint.is_empty())
            .map(str::to_owned)
            .collect(),
        Value::Array(items) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .filter(|joint| !joint.is_empty())
                    .map(str::to_owned)
                    .with_context(|| format!("{name} must list joint names."))
            })
            .collect::<Result<_>>()?,
        _ => bail!("{name} must be a list of joint names."),
    };
    Ok(Some(list))
}

/// A non-negative whole number.
pub(super) fn index(arguments: &Arguments, name: &str) -> Result<Option<u64>> {
    match arguments.get(name) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .with_context(|| format!("{name} must be a whole number, 0 or more.")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn arguments(value: Value) -> Arguments {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn reads_numbers_vectors_and_joint_lists() {
        let given = arguments(json!({
            "time": 0.5, "contacts": "foot_l, foot_r", "trails": ["hand_l"], "bad": 3,
            "translation": [0, 0.1, 0], "short": [1, 2], "seq": 4,
        }));
        assert_eq!(number(&given, "time").unwrap(), 0.5);
        assert!(number(&given, "speed").is_err());
        assert_eq!(optional_number(&given, "speed").unwrap(), None);
        assert_eq!(vector(&given, "translation").unwrap(), Some([0., 0.1, 0.]));
        assert!(vector(&given, "short").is_err());
        assert_eq!(
            names(&given, "contacts").unwrap().unwrap(),
            ["foot_l", "foot_r"]
        );
        assert_eq!(names(&given, "trails").unwrap().unwrap(), ["hand_l"]);
        assert!(names(&given, "bad").is_err());
        assert!(names(&given, "missing").unwrap().is_none());
        assert_eq!(index(&given, "seq").unwrap(), Some(4));
        assert!(index(&given, "time").is_err());
    }
}
