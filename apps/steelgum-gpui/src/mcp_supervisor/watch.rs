//! Notices when a worker's binary has been rebuilt.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How long a changed binary must stay unchanged before a worker runs it,
/// so a build still writing or linking the file is not started.
const SETTLE: Duration = Duration::from_secs(1);

/// Identifies one build of a file. A rebuild replaces the file (a new inode
/// on Unix) or rewrites it (a new size or modification time).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Fingerprint {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    inode: u64,
}

impl Fingerprint {
    pub(super) fn read(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(io::Error::other("not a built executable"));
        }
        Ok(Self {
            len: metadata.len(),
            modified: metadata.modified()?,
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&metadata),
        })
    }

    /// When the build was written, which is when it was linked.
    pub(super) fn modified_rfc3339(&self) -> String {
        chrono::DateTime::<chrono::Local>::from(self.modified)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    }
}

pub(super) struct Watch {
    binary: PathBuf,
    running: Fingerprint,
    /// A change seen, and since when it has stayed the same.
    seen: Option<(Fingerprint, Instant)>,
    /// The last change reported, so a waiting swap is not reported again.
    reported: Option<Fingerprint>,
}

impl Watch {
    pub(super) fn new(binary: PathBuf, running: Fingerprint) -> Self {
        Self {
            binary,
            running,
            seen: None,
            reported: None,
        }
    }

    pub(super) fn binary(&self) -> &Path {
        &self.binary
    }

    /// Whether the binary now holds a different, settled build.
    pub(super) fn changed(&mut self) -> bool {
        // A missing or empty file is a build in progress.
        let current = Fingerprint::read(&self.binary).ok();
        self.observe(current, Instant::now())
    }

    fn observe(&mut self, current: Option<Fingerprint>, now: Instant) -> bool {
        let Some(current) = current
            .filter(|current| *current != self.running && Some(current) != self.reported.as_ref())
        else {
            self.seen = None;
            return false;
        };
        match &self.seen {
            Some((seen, since)) if *seen == current => {
                if now.duration_since(*since) < SETTLE {
                    return false;
                }
                self.seen = None;
                self.reported = Some(current);
                true
            }
            _ => {
                self.seen = Some((current, now));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(len: u64) -> Fingerprint {
        Fingerprint {
            len,
            modified: SystemTime::UNIX_EPOCH,
            #[cfg(unix)]
            inode: len,
        }
    }

    #[test]
    fn reports_a_rebuild_once_it_settles_and_only_once() {
        let start = Instant::now();
        let mut watch = Watch::new(PathBuf::from("steelgum-gpui"), build(1));
        assert!(!watch.observe(Some(build(1)), start));
        // Still linking: the file changes, disappears, then settles.
        assert!(!watch.observe(Some(build(2)), start));
        assert!(!watch.observe(None, start + SETTLE));
        assert!(!watch.observe(Some(build(3)), start + SETTLE));
        assert!(!watch.observe(Some(build(3)), start + SETTLE + SETTLE / 2));
        assert!(watch.observe(Some(build(3)), start + SETTLE * 2));
        assert!(!watch.observe(Some(build(3)), start + SETTLE * 5));
        // A later rebuild is reported again.
        assert!(!watch.observe(Some(build(4)), start + SETTLE * 6));
        assert!(watch.observe(Some(build(4)), start + SETTLE * 8));
    }
}
