//! The glob patterns a [`super::Location::Patterns`] kind finds its files by.

use std::path::Path;

/// Whether a project-relative path matches a location pattern: `**`
/// matches any number of folders, and `*` any text within one name.
pub fn matches(pattern: &str, path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let pattern: Vec<&str> = pattern.split('/').collect();
    match_parts(&pattern, &parts)
}

fn match_parts(pattern: &[&str], parts: &[String]) -> bool {
    match pattern.split_first() {
        None => parts.is_empty(),
        Some((&"**", rest)) => (0..=parts.len()).any(|skip| match_parts(rest, &parts[skip..])),
        Some((first, rest)) => parts
            .split_first()
            .is_some_and(|(part, others)| match_name(first, part) && match_parts(rest, others)),
    }
}

fn match_name(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        }
    }
}
