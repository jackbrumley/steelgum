use super::*;

#[test]
fn licences_accept_spdx_expressions_and_licence_references() {
    for text in [
        "MIT",
        "CC0-1.0",
        "GPL-3.0-or-later",
        "Apache-2.0+",
        "MIT OR Apache-2.0",
        "CC-BY-4.0 AND (MIT OR BSD-3-Clause)",
        "(MIT)",
        "GPL-2.0-only WITH Classpath-exception-2.0",
        "LicenseRef-Store-Standard.v2",
        "LicenseRef-Synty AND CC-BY-4.0",
    ] {
        let licence = Licence::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(licence.as_str(), text);
    }
}

#[test]
fn licences_reject_anything_else() {
    for text in [
        "",
        "   ",
        "Proprietary",
        "mit",
        "GPL-2.0",
        "MIT OR",
        "AND MIT",
        "MIT Apache-2.0",
        "(MIT",
        "MIT)",
        "()",
        "MIT WITH",
        "MIT WITH Proprietary-exception",
        "MIT or Apache-2.0",
        "LicenseRef-",
        "LicenseRef-Store_Standard",
        "DocumentRef-x:LicenseRef-y",
    ] {
        assert!(
            matches!(Licence::parse(text), Err(ProvenanceError::Licence { .. })),
            "{text:?} parsed"
        );
    }
    let error = Licence::parse("mit").unwrap_err().to_string();
    assert!(error.contains("spelled \"MIT\""), "{error}");
}

#[test]
fn dates_must_be_real_calendar_days() {
    for text in ["2026-12-05", "2024-02-29", "2000-02-29", "0001-01-01"] {
        assert_eq!(IsoDate::parse(text).unwrap().as_str(), text);
    }
    for text in [
        "",
        "2026-12-5",
        "2026/12/05",
        "2026-13-01",
        "2026-00-10",
        "2026-04-31",
        "2023-02-29",
        "1900-02-29",
        "0000-01-01",
        "2026-12-05T00:00:00Z",
        " 2026-12-05",
        "+026-12-05",
    ] {
        assert_eq!(
            IsoDate::parse(text),
            Err(ProvenanceError::Date(text.to_owned())),
            "{text:?}"
        );
    }
}

#[test]
fn provenance_needs_its_text_fields() {
    let mut provenance = Provenance {
        source: "https://example.com/pack".into(),
        author: "A. Maker".into(),
        licence: Licence::parse("CC0-1.0").unwrap(),
        purchase: None,
        imported: IsoDate::parse("2026-12-05").unwrap(),
    };
    assert_eq!(provenance.check(), Ok(()));
    provenance.purchase = Some(" ".into());
    assert_eq!(provenance.check(), Err(ProvenanceError::Empty("purchase")));
    provenance.author = String::new();
    assert_eq!(provenance.check(), Err(ProvenanceError::Empty("author")));
}

#[test]
fn provenance_reads_only_its_own_fields() {
    let text =
        r#"{"source": "s", "author": "a", "licence": "MIT", "imported": "2026-12-05", "price": 3}"#;
    let error = serde_json::from_str::<Provenance>(text).unwrap_err();
    assert!(error.to_string().contains("price"), "{error}");
    let bad = r#"{"source": "s", "author": "a", "licence": "Mine", "imported": "2026-12-05"}"#;
    let error = serde_json::from_str::<Provenance>(bad).unwrap_err();
    assert!(error.to_string().contains("SPDX"), "{error}");
}
