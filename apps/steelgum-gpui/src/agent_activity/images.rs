//! Image copies beside the agent activity log, and their pruning.
//!
//! Tools save images in short-lived capture folders that Steelgum reuses, so
//! the log keeps its own copy of each one. Copies are named
//! `<seq>-<index>.png` after their entry and live in the log's image folder.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read as _, Write as _};
use std::path::Path;

use anyhow::{Context as _, Result, ensure};

use super::{Entry, Image, NewImage};
use steelgum::error_chain::ErrorChain;

/// The largest image the log copies.
const MAX_SINGLE_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Copy an entry's images. An image that cannot be copied is left out and reported.
pub(super) fn copy(directory: &Path, seq: u64, images: Vec<NewImage>) -> (Vec<Image>, Vec<String>) {
    let mut copied = Vec::new();
    let mut errors = Vec::new();
    for (index, image) in images.into_iter().enumerate() {
        let file = format!("{seq}-{index}.png");
        match copy_one(&image.source, &directory.join(&file)) {
            Ok(bytes) => copied.push(Image {
                name: image.name,
                file,
                bytes,
                camera: image.camera,
            }),
            Err(error) => errors.push(format!(
                "{}: {}",
                image.source.display(),
                ErrorChain(error.as_ref())
            )),
        }
    }
    (copied, errors)
}

fn copy_one(source: &Path, destination: &Path) -> Result<u64> {
    ensure!(
        fs::symlink_metadata(source)
            .with_context(|| format!("Could not read {}", source.display()))?
            .is_file(),
        "{} is not a file",
        source.display()
    );
    let mut bytes = Vec::new();
    File::open(source)?
        .take(MAX_SINGLE_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_SINGLE_IMAGE_BYTES,
        "the image is larger than {} MiB",
        MAX_SINGLE_IMAGE_BYTES / (1024 * 1024)
    );
    ensure!(bytes.starts_with(PNG_SIGNATURE), "the file is not a PNG");
    let directory = destination
        .parent()
        .context("An image copy needs a folder")?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(&bytes)?;
    file.persist(destination)
        .map_err(|error| error.error)
        .with_context(|| format!("Could not save {}", destination.display()))?;
    Ok(bytes.len() as u64)
}

/// Drop the oldest entries' images until the kept images fit in `limit` bytes.
pub(super) fn cap(entries: &mut [Entry], limit: u64) {
    let mut total: u64 = entries
        .iter()
        .flat_map(|entry| &entry.images)
        .map(|image| image.bytes)
        .sum();
    for entry in entries.iter_mut() {
        if total <= limit {
            break;
        }
        total -= entry.images.iter().map(|image| image.bytes).sum::<u64>();
        entry.pruned_images += entry.images.len();
        entry.images.clear();
    }
}

/// Delete files in the image folder that no kept entry names, including
/// copies left by an interrupted write. Callers hold the log lock.
pub(super) fn remove_unreferenced(directory: &Path, entries: &[Entry]) -> Result<()> {
    let kept: HashSet<&str> = entries
        .iter()
        .flat_map(|entry| &entry.images)
        .map(|image| image.file.as_str())
        .collect();
    for item in fs::read_dir(directory)
        .with_context(|| format!("Could not list {}", directory.display()))?
    {
        let item = item?;
        let name = item.file_name();
        if name.to_str().is_some_and(|name| kept.contains(name)) || !item.file_type()?.is_file() {
            continue;
        }
        let path = item.path();
        fs::remove_file(&path).with_context(|| format!("Could not remove {}", path.display()))?;
    }
    Ok(())
}

/// A copy's name: `<seq>-<index>.png`, with no folder.
pub(super) fn valid_file_name(name: &str) -> bool {
    name.strip_suffix(".png")
        .and_then(|stem| stem.split_once('-'))
        .is_some_and(|(seq, index)| {
            [seq, index]
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        })
}
