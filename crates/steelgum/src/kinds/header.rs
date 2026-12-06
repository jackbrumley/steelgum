//! The header every Steelgum file carries: its kind and version.
//!
//! A file of a registered kind starts with `"kind": "<kind id>"` and
//! `"version": N`. [`FileHeader::read`] reads both at the boundary, before
//! anything else looks at the document. A missing or malformed field is an
//! error: Steelgum never assumes a version.
//!
//! Formats that shipped before the header store less. [`Unheaded`] records,
//! per kind, which old versions stored only `version` or nothing, so the
//! upgrade command can name the version of such a file. That record
//! describes shipped formats; it is never a default for a current file.

use serde_json::{Value, json};

use super::Problem;

/// The command that raises every file of a project to its current version.
pub const UPGRADE_COMMAND: &str = "steelgum --upgrade-project";
/// The top-level field naming a file's kind.
pub const KIND_FIELD: &str = "kind";
/// The top-level field naming a file's version.
pub const VERSION_FIELD: &str = "version";

/// A file's kind and version, as stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHeader {
    pub kind: String,
    pub version: u32,
}

impl FileHeader {
    /// Read the header of a full-header file. Both fields are required.
    pub fn read(value: &Value) -> Result<Self, HeaderError> {
        let object = value.as_object().ok_or(HeaderError::NotAnObject)?;
        let kind = match object.get(KIND_FIELD) {
            None => return Err(HeaderError::MissingKind),
            Some(Value::String(kind)) => kind.clone(),
            Some(other) => return Err(HeaderError::MalformedKind(other.clone())),
        };
        let version = read_version(value)?.ok_or(HeaderError::MissingVersion)?;
        Ok(Self { kind, version })
    }
}

/// A `version` field, when present: a whole number from 1.
fn read_version(value: &Value) -> Result<Option<u32>, HeaderError> {
    match value.get(VERSION_FIELD) {
        None => Ok(None),
        Some(stored) => stored
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .filter(|number| *number >= 1)
            .map(Some)
            .ok_or_else(|| HeaderError::MalformedVersion(stored.clone())),
    }
}

/// Which shipped versions of a kind stored less than the full header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unheaded {
    /// Every version stores `kind` and `version`.
    None,
    /// Versions 1 to `through` stored `version` but no `kind`.
    VersionOnly { through: u32 },
    /// Version 1 stored neither field. Versions 2 to `through` stored
    /// `version` but no `kind`.
    Bare { through: u32 },
}

impl Unheaded {
    /// The last version without the full header, if any.
    pub fn through(self) -> Option<u32> {
        match self {
            Self::None => None,
            Self::VersionOnly { through } | Self::Bare { through } => Some(through),
        }
    }

    /// Whether files of `version` store the full header.
    pub fn is_headed(self, version: u32) -> bool {
        self.through().is_none_or(|through| version > through)
    }
}

/// Who writes and reads the files of a kind, which decides what happens to
/// an older version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Project files in Git. Loaders refuse an older version and name
    /// [`UPGRADE_COMMAND`], which rewrites the whole project as one diff.
    Authored,
    /// Files in one person's state or config folder, outside any project.
    /// The upgrade command cannot reach them and no diff reviews them, so
    /// the owner upgrades an older file through its migrations, writes it
    /// back at once and reports the upgrade.
    PerUser,
}

/// Why a file's header is not one Steelgum reads.
#[derive(Clone, Debug, PartialEq)]
pub enum HeaderError {
    NotAnObject,
    MissingKind,
    /// A game kind's file without its header. Game kinds never shipped
    /// one, so the fix is to add it, not to upgrade.
    MissingHeader {
        kind: String,
        version: u32,
    },
    MalformedKind(Value),
    MissingVersion,
    MalformedVersion(Value),
    /// The file names a kind no registry here knows.
    UnknownKind(String),
    /// The file names a kind other than the one its location or caller expects.
    WrongKind {
        expected: String,
        found: String,
    },
    /// The file stores a `kind` at a version that shipped without one.
    UnexpectedKind {
        version: u32,
    },
    /// An authored file at an older version.
    Older {
        kind: String,
        version: u32,
        current: u32,
    },
    /// A file written by a newer Steelgum.
    Newer {
        kind: String,
        version: u32,
        current: u32,
    },
}

impl HeaderError {
    /// The JSON Pointer of the field at fault.
    pub fn pointer(&self) -> &'static str {
        match self {
            Self::NotAnObject => "",
            Self::MissingKind
            | Self::MissingHeader { .. }
            | Self::MalformedKind(_)
            | Self::UnknownKind(_)
            | Self::WrongKind { .. }
            | Self::UnexpectedKind { .. } => "/kind",
            Self::MissingVersion
            | Self::MalformedVersion(_)
            | Self::Older { .. }
            | Self::Newer { .. } => "/version",
        }
    }

    pub fn problem(&self) -> Problem {
        Problem {
            pointer: self.pointer().to_owned(),
            message: self.to_string(),
        }
    }
}

impl std::fmt::Display for HeaderError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAnObject => write!(formatter, "a Steelgum file must be a JSON object"),
            Self::MissingKind => write!(
                formatter,
                "needs a top-level \"kind\" naming its kind. If an older Steelgum wrote it, run `{UPGRADE_COMMAND}`"
            ),
            Self::MissingHeader { kind, version } => write!(
                formatter,
                "needs the header \"kind\": \"{kind}\", \"version\": {version} as its first fields. Add both to the file"
            ),
            Self::MalformedKind(found) => {
                write!(formatter, "\"kind\" must be a string, not {found}")
            }
            Self::MissingVersion => write!(
                formatter,
                "needs a top-level whole-number \"version\". Steelgum never assumes one"
            ),
            Self::MalformedVersion(found) => write!(
                formatter,
                "\"version\" must be a whole number from 1, not {found}"
            ),
            Self::UnknownKind(kind) => write!(
                formatter,
                "names kind {kind:?}, which this Steelgum does not know. A newer Steelgum or another game may have written it"
            ),
            Self::WrongKind { expected, found } => {
                write!(
                    formatter,
                    "is a {found:?} file where a {expected:?} file belongs"
                )
            }
            Self::UnexpectedKind { version } => write!(
                formatter,
                "version {version} files of this kind have no \"kind\" field; remove it or raise the version"
            ),
            Self::Older {
                kind,
                version,
                current,
            } => write!(
                formatter,
                "is {kind} version {version}, and this Steelgum reads only version {current}. Run `{UPGRADE_COMMAND}` to upgrade the project"
            ),
            Self::Newer {
                kind,
                version,
                current,
            } => write!(
                formatter,
                "is {kind} version {version}, newer than this Steelgum reads ({current}). Update Steelgum"
            ),
        }
    }
}

impl std::error::Error for HeaderError {}

/// The version a file of `kind` stores, given which old versions were
/// unheaded. A full header must name `kind`.
pub(super) fn stored_version(
    kind: &str,
    unheaded: Unheaded,
    value: &Value,
) -> Result<u32, HeaderError> {
    let object = value.as_object().ok_or(HeaderError::NotAnObject)?;
    if object.contains_key(KIND_FIELD) {
        let header = FileHeader::read(value)?;
        if header.kind != kind {
            return Err(HeaderError::WrongKind {
                expected: kind.to_owned(),
                found: header.kind,
            });
        }
        if !unheaded.is_headed(header.version) {
            return Err(HeaderError::UnexpectedKind {
                version: header.version,
            });
        }
        return Ok(header.version);
    }
    let version = read_version(value)?;
    match (unheaded, version) {
        (Unheaded::None, _) => Err(HeaderError::MissingKind),
        // Version 1 of a bare kind is the shape with neither field.
        (Unheaded::Bare { .. }, None) => Ok(1),
        (Unheaded::VersionOnly { .. }, None) => Err(HeaderError::MissingVersion),
        (Unheaded::VersionOnly { through }, Some(version)) if version <= through => Ok(version),
        (Unheaded::Bare { through }, Some(version)) if (2..=through).contains(&version) => {
            Ok(version)
        }
        (_, Some(_)) => Err(HeaderError::MissingKind),
    }
}

/// Check that a kind's record of unheaded versions fits its version.
pub(super) fn check_unheaded(id: &str, version: u32, unheaded: Unheaded) -> Result<(), String> {
    match unheaded.through() {
        Some(through) if through == 0 || through > version => Err(format!(
            "kind {id:?} lists unheaded versions through {through}, outside 1 to {version}"
        )),
        _ => Ok(()),
    }
}

/// Replace the derived schemas of the header fields with constants, and
/// require both. A kind whose current version is unheaded has no `kind`.
pub(super) fn header_schema(
    id: &str,
    version: u32,
    unheaded: Unheaded,
    mut schema: Value,
) -> Result<Value, String> {
    let headed = unheaded.is_headed(version);
    let fields: &[&str] = if headed {
        &[KIND_FIELD, VERSION_FIELD]
    } else {
        &[VERSION_FIELD]
    };
    let required = schema.get("required").and_then(Value::as_array);
    for field in fields {
        let listed = required.is_some_and(|names| names.iter().any(|name| name == field));
        if !listed {
            return Err(format!(
                "kind {id:?} needs a required top-level {field} field"
            ));
        }
    }
    if !headed && schema.pointer("/properties/kind").is_some() {
        return Err(format!(
            "kind {id:?} version {version} is listed as unheaded but declares a kind field"
        ));
    }
    let property = |field: &str| format!("/properties/{field}");
    *schema
        .pointer_mut(&property(VERSION_FIELD))
        .ok_or_else(|| format!("kind {id:?} needs a top-level version field"))? = json!({
        "const": version,
        "description": format!("The document version. Steelgum reads only this version; `{UPGRADE_COMMAND}` raises older files."),
    });
    if headed {
        *schema
            .pointer_mut(&property(KIND_FIELD))
            .ok_or_else(|| format!("kind {id:?} needs a top-level kind field"))? = json!({
            "const": id,
            "description": "The document kind. Every Steelgum file names its kind.",
        });
    }
    Ok(schema)
}
