//! A link from a registry item to the documentation that describes it.

use std::fmt;

use crate::identity::valid_label;

/// The extension every documentation page has.
const PAGE_EXTENSION: &str = ".md";

/// A heading on a page in `docs/`, as its GitHub anchor, such as
/// `agent-interface.md#references-and-safe-renames`.
///
/// The constructor checks the shape when the build evaluates the constant.
/// The hygiene rule `docs-anchor` checks that the heading exists.
///
/// ```compile_fail
/// const BROKEN: steelgum::registry::DocsAnchor =
///     steelgum::registry::DocsAnchor::new("agent-interface.md", "#Tool naming");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocsAnchor {
    page: &'static str,
    anchor: &'static str,
}

impl DocsAnchor {
    /// `page` is a path under `docs/` ending in `.md`: labels (lowercase
    /// letters, digits, `-` and `_`) separated by `/`. `anchor` is a GitHub
    /// heading anchor without the `#`, which is a label too.
    pub const fn new(page: &'static str, anchor: &'static str) -> Self {
        if !is_page(page) {
            panic!(
                "a docs page must be a path under docs/ ending in .md, in lowercase letters, digits, `-`, `_` and `/`"
            );
        }
        if !valid_label(anchor) {
            panic!(
                "a docs anchor must be a GitHub heading anchor without `#`: lowercase letters, digits, `-` and `_`"
            );
        }
        Self { page, anchor }
    }

    pub const fn page(self) -> &'static str {
        self.page
    }

    pub const fn anchor(self) -> &'static str {
        self.anchor
    }
}

impl fmt::Display for DocsAnchor {
    /// `page#anchor`, relative to `docs/`.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}#{}", self.page, self.anchor)
    }
}

/// Whether `page` is one or more labels separated by `/`, then `.md`.
const fn is_page(page: &str) -> bool {
    let extension = PAGE_EXTENSION.as_bytes();
    let bytes = page.as_bytes();
    if bytes.len() <= extension.len() {
        return false;
    }
    let (mut rest, ending) = page.split_at(bytes.len() - extension.len());
    if !same_bytes(ending.as_bytes(), extension) {
        return false;
    }
    loop {
        let (segment, after) = first_segment(rest);
        if !valid_label(segment) {
            return false;
        }
        match after {
            Some(after) => rest = after,
            None => return true,
        }
    }
}

/// The text before the first `/`, and the text after it if there is one.
const fn first_segment(text: &str) -> (&str, Option<&str>) {
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'/' {
            let (segment, slash_and_after) = text.split_at(at);
            let (_, after) = slash_and_after.split_at(1);
            return (segment, Some(after));
        }
        at += 1;
    }
    (text, None)
}

const fn same_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut at = 0;
    while at < left.len() {
        if left[at] != right[at] {
            return false;
        }
        at += 1;
    }
    true
}
