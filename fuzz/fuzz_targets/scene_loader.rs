//! Any bytes as a scene file. The scene loader the game uses and the scene
//! kind's checks, which validation runs, must accept exactly the same
//! files, and neither may panic.

#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use steelgum::kinds::{self, KindContext, NamedFiles};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let loaded = steelgum::Scene::from_json(text);
    let Some(kind) = kinds::engine()
        .ok()
        .and_then(|engine| engine.get("steelgum.scene"))
    else {
        panic!("the scene kind is not registered");
    };
    let context = KindContext {
        root: Path::new("steelgum-fuzz-project"),
        document: Path::new("scenes/fuzz.json"),
        named_files: NamedFiles::Skip,
    };
    let checked = steelgum::json_text::parse_value(data)
        .is_ok_and(|value| kind.load(value, &context).is_ok());
    assert_eq!(
        loaded.is_ok(),
        checked,
        "the scene loader and the scene kind disagree: {:?}",
        loaded
            .err()
            .map(|error| steelgum_platform::error_chain::ErrorChain(&error).to_string())
    );
});
