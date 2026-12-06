//! Any bytes as a Steelgum file: the strict JSON read, the header and every
//! registered kind's version check and load. None may panic, and every
//! refusal names its kind and at least one problem.

#![no_main]

use std::path::Path;

use libfuzzer_sys::fuzz_target;
use steelgum::kinds::{self, FileHeader, KindContext, NamedFiles};

fuzz_target!(|data: &[u8]| {
    let Ok(value) = steelgum::json_text::parse_value(data) else {
        return;
    };
    let read = FileHeader::read(&value);
    let Ok(engine) = kinds::engine() else {
        panic!("the engine kinds do not register");
    };
    if let Ok(kind) = engine.identify(&value) {
        assert!(read.as_ref().is_ok_and(|header| header.kind == kind.id()));
    }
    // Named files are skipped, so no load reads the disk under this root.
    let context = KindContext {
        root: Path::new("steelgum-fuzz-project"),
        document: Path::new("fuzz.json"),
        named_files: NamedFiles::Skip,
    };
    for kind in engine.iter() {
        let results = [
            kind.stored_version(&value).map(drop),
            kind.require_current(&value),
            kind.load(value.clone(), &context).map(drop),
        ];
        for refused in results.into_iter().filter_map(Result::err) {
            assert_eq!(refused.kind, kind.id());
            assert!(!refused.problems.is_empty());
        }
    }
});
