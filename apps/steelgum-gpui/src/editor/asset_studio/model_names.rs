//! Short names that tell the browser's models apart in its narrow column.
//!
//! Model files often share a leading word: Groundsector's bodies are all
//! `base-…`, its clothing `combat-…`. A middle ellipsis shows every one of
//! them as the same `base-…lb`, so the row's second line names what differs
//! instead: the file name after the leading words its whole family shares,
//! and the folder when two files would still read the same.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Characters that separate the words of a file name.
const SEPARATORS: [char; 3] = ['-', '_', '.'];

/// The distinguishing name of each model, by path.
pub(super) fn distinguishing_names<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
) -> BTreeMap<PathBuf, String> {
    let stems: Vec<(&Path, Stem)> = paths
        .into_iter()
        .map(|path| (path, Stem::of(path)))
        .collect();
    // A family is every model whose name starts with the same word.
    let mut families: HashMap<&str, Vec<&Stem>> = HashMap::new();
    for (_, stem) in &stems {
        families.entry(stem.word(0)).or_default().push(stem);
    }
    let names: Vec<(&Path, String)> = stems
        .iter()
        .map(|(path, stem)| {
            let family = &families[stem.word(0)];
            (*path, stem.after(shared_words(family)).to_owned())
        })
        .collect();
    let mut uses: HashMap<&str, usize> = HashMap::new();
    for (_, name) in &names {
        *uses.entry(name.as_str()).or_default() += 1;
    }
    names
        .iter()
        .map(|(path, name)| {
            let shown = if uses[name.as_str()] > 1 {
                with_folder(path, name)
            } else {
                name.clone()
            };
            (path.to_path_buf(), shown)
        })
        .collect()
}

/// How many leading words every member of a family has in common. A model
/// alone in its family shares none, so it keeps its whole name.
fn shared_words(family: &[&Stem]) -> usize {
    let [first, rest @ ..] = family else {
        return 0;
    };
    if rest.is_empty() {
        return 0;
    }
    (0..first.len())
        .take_while(|&index| {
            rest.iter()
                .all(|other| index < other.len() && other.word(index) == first.word(index))
        })
        .count()
}

/// `FOLDER/NAME`, for two models that differ only by folder.
fn with_folder(path: &Path, name: &str) -> String {
    match path
        .parent()
        .and_then(Path::file_name)
        .map(|folder| folder.to_string_lossy())
    {
        Some(folder) => format!("{folder}/{name}"),
        None => path.display().to_string(),
    }
}

/// A model's file name without its extension, split into words.
struct Stem {
    text: String,
    /// The byte offset where each word starts.
    starts: Vec<usize>,
}

impl Stem {
    fn of(path: &Path) -> Self {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        let text = [".glb", ".gltf"]
            .iter()
            .find_map(|extension| name.strip_suffix(extension))
            .unwrap_or(&name)
            .to_owned();
        let starts = std::iter::once(0)
            .chain(
                text.char_indices()
                    .filter(|(_, character)| SEPARATORS.contains(character))
                    .map(|(index, _)| index + 1),
            )
            .collect();
        Self { text, starts }
    }

    fn len(&self) -> usize {
        self.starts.len()
    }

    fn word(&self, index: usize) -> &str {
        let end = self
            .starts
            .get(index + 1)
            .map_or(self.text.len(), |next| next - 1);
        &self.text[self.starts[index]..end]
    }

    /// The name from word `skip` on, or the whole name when that leaves nothing.
    fn after(&self, skip: usize) -> &str {
        match self.starts.get(skip) {
            Some(&start) if skip > 0 => &self.text[start..],
            _ => &self.text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(paths: &[&str]) -> Vec<String> {
        let found = distinguishing_names(paths.iter().map(Path::new));
        paths
            .iter()
            .map(|path| found[Path::new(path)].clone())
            .collect()
    }

    #[test]
    fn bodies_that_share_a_prefix_show_what_differs() {
        assert_eq!(
            names(&[
                "assets/base-body/base-female.glb",
                "assets/base-body/base-female.infantry.glb",
                "assets/base-body/base-female.rig.glb",
                "assets/base-body/base-male.glb",
                "assets/base-body/base-male.infantry.glb",
            ]),
            [
                "female",
                "female.infantry",
                "female.rig",
                "male",
                "male.infantry"
            ]
        );
    }

    #[test]
    fn a_model_alone_in_its_family_keeps_its_name() {
        assert_eq!(
            names(&[
                "weapons/m4a1.glb",
                "clothing/combat-shirt-female.glb",
                "clothing/combat-boots-male.gltf",
            ]),
            ["m4a1", "shirt-female", "boots-male"]
        );
    }

    #[test]
    fn a_name_that_is_the_shared_prefix_stays_whole() {
        assert_eq!(
            names(&[
                "suppressor.glb",
                "suppressor-box.glb",
                "suppressor-wide.glb"
            ]),
            ["suppressor", "box", "wide"]
        );
    }

    #[test]
    fn the_same_name_in_two_folders_shows_the_folder() {
        assert_eq!(
            names(&["people/hero.glb", "props/hero.glb", "lamp.glb"]),
            ["people/hero", "props/hero", "lamp"]
        );
    }
}
