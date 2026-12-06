//! `cargo dev write-fixture KIND FROM`: write the after fixture of one
//! migration step from what the step actually makes of its before fixture.
//!
//! The work lives in `steelgum::kinds::history::write_after_fixture`. It
//! only runs when asked, never from a test, and the person reviews the
//! diff before committing it: a fixture written from the step it checks
//! proves nothing until someone reads it.

use std::ffi::OsString;
use std::path::Path;

use steelgum::kinds::history::{SCHEMAS_FOLDER, write_after_fixture};
use steelgum_platform::error_chain::ErrorChain;

pub const USAGE: &str = "       cargo dev write-fixture KIND FROM   (an engine kind such as steelgum.scene, and the version its step starts from)";

/// Write the fixture and print its path.
pub fn run(arguments: &[OsString], usage: &str) -> Result<(), String> {
    let [kind, from] = arguments else {
        return Err(usage.to_owned());
    };
    let kind = kind.to_string_lossy();
    let from: u32 = from
        .to_string_lossy()
        .trim_start_matches('v')
        .parse()
        .map_err(|_| format!("FROM must be a version number such as 6\n{usage}"))?;
    let registry = steelgum::kinds::engine().map_err(|error| ErrorChain(&error).to_string())?;
    let registered = registry.get(&kind).ok_or_else(|| {
        format!(
            "{kind} is not an engine kind. The editor's per-user kinds are written by their own tests"
        )
    })?;
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(SCHEMAS_FOLDER)
        .canonicalize()
        .map_err(|error| format!("Could not find the schemas folder: {}", ErrorChain(&error)))?;
    let written = write_after_fixture(registered, &schemas, from)?;
    println!(
        "Wrote {}. Review the diff before committing it.",
        written.display()
    );
    Ok(())
}
