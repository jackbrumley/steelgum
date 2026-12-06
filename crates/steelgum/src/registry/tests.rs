use super::*;

/// Every constant below is built in a `const` or `static` item, so this
/// file only compiles while each check accepts a well-formed value at
/// compile time.
const OPERATION: OperationId = OperationId::new("01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e23");
const COMMAND: CommandId = CommandId::new("01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e24");
const LEAP_DAY: Date = Date::new(2028, 2, 29);
const ANCHOR: DocsAnchor = DocsAnchor::new("agent-interface.md", "tool-naming");

static EXAMPLE: Operation = Operation {
    id: OPERATION,
    name: "example.read",
    description: "Read an example, for the registry's own tests.",
    owner: crate::here!(),
    reads: &[
        Data::Kind(crate::SCENE_KIND),
        Data::Foreign(Foreign::GameSource),
    ],
    writes: &[],
    access: Access::ReadOnly,
    needs: &[Need::Window],
    idempotent: true,
    dry_run: false,
    reach: Reach::Everywhere,
    docs: ANCHOR,
    renamed_from: &[],
};

static RETIRED: &[Retired<CommandId>] = &[Retired {
    id: COMMAND,
    name: "example.old",
    on: Date::new(2026, 12, 5),
    reason: "Replaced by example.read",
}];

#[test]
fn ids_keep_their_uuid_and_print_it() {
    assert_eq!(
        OPERATION.to_string(),
        "01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e23"
    );
    assert_eq!(
        COMMAND.uuid().to_string(),
        "01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e24"
    );
    assert_eq!(RETIRED[0].id, COMMAND);
}

#[test]
fn here_names_the_calling_package_and_module() {
    assert_eq!(
        EXAMPLE.owner,
        Owner {
            package: "steelgum",
            module: "steelgum::registry::tests",
        }
    );
}

#[test]
fn an_operation_holds_what_it_declares() {
    assert_eq!(EXAMPLE.reads[0], Data::Kind(crate::SCENE_KIND));
    assert_eq!(EXAMPLE.access, Access::ReadOnly);
    assert_eq!(EXAMPLE.docs.to_string(), "agent-interface.md#tool-naming");
}

#[test]
#[should_panic(expected = "must be 36 lowercase hexadecimal characters")]
fn an_id_refuses_a_malformed_uuid() {
    OperationId::new("01938a5e-7c1d-7b40-9e2f");
}

#[test]
#[should_panic(expected = "must not be the nil UUID")]
fn an_id_refuses_the_nil_uuid() {
    CommandId::new("00000000-0000-0000-0000-000000000000");
}

#[test]
#[should_panic(expected = "must be version 7")]
fn an_id_refuses_a_version_4_uuid() {
    CommandId::new("01938a5e-7c1d-4b40-9e2f-4a6c0d8b1e23");
}

#[test]
fn a_date_prints_as_iso_8601() {
    assert_eq!(LEAP_DAY.to_string(), "2028-02-29");
    assert_eq!(Date::new(2100, 2, 28).to_string(), "2100-02-28");
    assert_eq!(Date::new(2026, 12, 31).day(), 31);
}

#[test]
#[should_panic(expected = "must name a day its month has")]
fn a_date_refuses_a_leap_day_outside_a_leap_year() {
    Date::new(2026, 2, 29);
}

#[test]
#[should_panic(expected = "must name a day its month has")]
fn a_date_refuses_a_leap_day_in_a_century_that_is_not_a_leap_year() {
    Date::new(2100, 2, 29);
}

#[test]
#[should_panic(expected = "must name a day its month has")]
fn a_date_refuses_the_31st_of_a_30_day_month() {
    Date::new(2026, 4, 31);
}

#[test]
#[should_panic(expected = "must have a month from 1 to 12")]
fn a_date_refuses_month_13() {
    Date::new(2026, 13, 1);
}

#[test]
#[should_panic(expected = "must name a day its month has")]
fn a_date_refuses_day_0() {
    Date::new(2026, 1, 0);
}

#[test]
#[should_panic(expected = "must fall between 2025 and 9999")]
fn a_date_refuses_a_year_before_steelgum() {
    Date::new(2024, 1, 1);
}

#[test]
fn a_docs_anchor_accepts_a_page_in_a_subfolder() {
    let anchor = DocsAnchor::new("registry/plan.md", "work-plan");
    assert_eq!(anchor.page(), "registry/plan.md");
    assert_eq!(anchor.anchor(), "work-plan");
}

#[test]
#[should_panic(expected = "a docs page must be a path under docs/ ending in .md")]
fn a_docs_anchor_refuses_a_page_without_md() {
    DocsAnchor::new("agent-interface", "tool-naming");
}

#[test]
#[should_panic(expected = "a docs page must be a path under docs/ ending in .md")]
fn a_docs_anchor_refuses_a_page_that_leaves_docs() {
    DocsAnchor::new("../AGENTS.md", "tool-requests");
}

#[test]
#[should_panic(expected = "a docs page must be a path under docs/ ending in .md")]
fn a_docs_anchor_refuses_an_absolute_page() {
    DocsAnchor::new("/agent-interface.md", "tool-naming");
}

#[test]
#[should_panic(expected = "a docs anchor must be a GitHub heading anchor")]
fn a_docs_anchor_refuses_a_hash() {
    DocsAnchor::new("agent-interface.md", "#tool-naming");
}

#[test]
#[should_panic(expected = "a docs anchor must be a GitHub heading anchor")]
fn a_docs_anchor_refuses_an_empty_anchor() {
    DocsAnchor::new("agent-interface.md", "");
}
