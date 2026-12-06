//! Asset provenance: where a project file came from, who made it, the
//! licence it is used under and when it was imported. It lives in the
//! file's `.uid` sidecar beside the UUID.
//!
//! The schema validator has no `pattern`, so [`Licence::parse`] and
//! [`IsoDate::parse`] check the text when a sidecar is loaded.

use std::borrow::Cow;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Every current SPDX license identifier, from the SPDX License List
/// 3.29.0; identifiers the list retired are left out. Update both lists
/// together from a newer release.
const LICENSE_IDS: &str = include_str!("spdx-licenses.txt");
/// Every current SPDX exception identifier, from the same list release.
const EXCEPTION_IDS: &str = include_str!("spdx-exceptions.txt");
/// The prefix of a licence the project names itself, such as a store's
/// licence: `LicenseRef-` followed by letters, digits, `.` and `-`.
const LICENCE_REF_PREFIX: &str = "LicenseRef-";

/// Where a project file came from.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Provenance {
    /// Where the file came from: a store page, a URL, or the tool or
    /// person that made it.
    #[schemars(length(min = 1))]
    pub source: String,
    /// Who made the file.
    #[schemars(length(min = 1))]
    pub author: String,
    /// The licence the project uses the file under.
    pub licence: Licence,
    /// The order or receipt that bought the file, when it was bought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String", length(min = 1))]
    pub purchase: Option<String>,
    /// The day the file was imported into the project.
    pub imported: IsoDate,
}

impl Provenance {
    /// Every text field must say something: an empty source, author or
    /// purchase records nothing.
    pub fn check(&self) -> Result<(), ProvenanceError> {
        let fields = [
            ("source", Some(&self.source)),
            ("author", Some(&self.author)),
            ("purchase", self.purchase.as_ref()),
        ];
        for (field, value) in fields {
            if value.is_some_and(|value| value.trim().is_empty()) {
                return Err(ProvenanceError::Empty(field));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProvenanceError {
    #[error("the provenance {0} is empty")]
    Empty(&'static str),
    #[error("{expression:?} is not an SPDX license expression: {reason}")]
    Licence { expression: String, reason: String },
    #[error("{0:?} is not a calendar date written YYYY-MM-DD")]
    Date(String),
}

/// An SPDX license expression: SPDX License List identifiers and
/// `LicenseRef-` names joined by `AND`, `OR` and `WITH` an exception, with
/// parentheses.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct Licence(String);

impl Licence {
    pub fn parse(text: &str) -> Result<Self, ProvenanceError> {
        let failed = |reason: String| ProvenanceError::Licence {
            expression: text.to_owned(),
            reason,
        };
        let tokens = tokens(text);
        if tokens.is_empty() {
            return Err(failed("it is empty".into()));
        }
        let mut parser = Parser { tokens, at: 0 };
        parser.expression().map_err(failed)?;
        if let Some(extra) = parser.peek() {
            return Err(failed(format!("{extra:?} is not expected here")));
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Licence {
    type Error = ProvenanceError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<Licence> for String {
    fn from(licence: Licence) -> Self {
        licence.0
    }
}

/// Split an expression into parentheses and words.
fn tokens(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    for word in text.split_whitespace() {
        let mut rest = word;
        while !rest.is_empty() {
            let end = match rest.find(['(', ')']) {
                Some(0) => 1,
                Some(at) => at,
                None => rest.len(),
            };
            tokens.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    tokens
}

/// A recursive descent over the SPDX expression grammar. `WITH` binds
/// tightest, then `AND`, then `OR`; validation only needs the shape.
struct Parser<'a> {
    tokens: Vec<&'a str>,
    at: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.tokens.get(self.at).copied()
    }

    fn next(&mut self) -> Result<&'a str, String> {
        let token = self.peek().ok_or("it ends too early")?;
        self.at += 1;
        Ok(token)
    }

    fn expression(&mut self) -> Result<(), String> {
        self.term()?;
        while matches!(self.peek(), Some("AND" | "OR")) {
            self.at += 1;
            self.term()?;
        }
        Ok(())
    }

    /// A licence, optionally `WITH` an exception, or a parenthesised
    /// expression.
    fn term(&mut self) -> Result<(), String> {
        let token = self.next()?;
        if token == "(" {
            self.expression()?;
            return match self.next()? {
                ")" => Ok(()),
                other => Err(format!("{other:?} is where a closing parenthesis belongs")),
            };
        }
        licence_id(token)?;
        if self.peek() == Some("WITH") {
            self.at += 1;
            exception_id(self.next()?)?;
        }
        Ok(())
    }
}

fn licence_id(token: &str) -> Result<(), String> {
    if let Some(name) = token.strip_prefix(LICENCE_REF_PREFIX) {
        let valid = !name.is_empty()
            && name.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '-')
            });
        return if valid {
            Ok(())
        } else {
            Err(format!(
                "{token:?} is not a licence reference: write {LICENCE_REF_PREFIX} then letters, digits, '.' and '-'"
            ))
        };
    }
    if matches!(token, "AND" | "OR" | "WITH" | ")") {
        return Err(format!("{token:?} is where a licence belongs"));
    }
    // `+` after an identifier means "this version or any later one".
    let id = token.strip_suffix('+').unwrap_or(token);
    listed(LICENSE_IDS, id, "license")
}

fn exception_id(token: &str) -> Result<(), String> {
    listed(EXCEPTION_IDS, token, "exception")
}

/// Whether `id` is in a committed SPDX list, naming the listed spelling
/// when only its case differs.
fn listed(list: &str, id: &str, what: &str) -> Result<(), String> {
    let ids = list
        .lines()
        .filter(|line| !line.starts_with('#'))
        .flat_map(str::split_whitespace);
    let mut similar = None;
    for listed in ids {
        if listed == id {
            return Ok(());
        }
        if listed.eq_ignore_ascii_case(id) {
            similar = Some(listed);
        }
    }
    Err(match similar {
        Some(listed) => format!("{id:?} is spelled {listed:?} in the SPDX {what} list"),
        None => format!(
            "{id:?} is not in the SPDX {what} list 3.29.0. Use {LICENCE_REF_PREFIX}NAME for a licence the list lacks"
        ),
    })
}

impl JsonSchema for Licence {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Licence".into()
    }

    /// A non-empty string. [`Licence::parse`] checks the expression.
    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        text_schema(
            1,
            None,
            "An SPDX license expression, such as `MIT`, `CC-BY-4.0 OR CC0-1.0` or `LicenseRef-Store-Standard`.",
        )
    }
}

/// A calendar date written `YYYY-MM-DD`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(try_from = "String", into = "String")]
pub struct IsoDate(String);

/// The length of `YYYY-MM-DD`.
const DATE_LENGTH: usize = 10;

impl IsoDate {
    pub fn parse(text: &str) -> Result<Self, ProvenanceError> {
        let invalid = || ProvenanceError::Date(text.to_owned());
        let bytes = text.as_bytes();
        let shaped = bytes.len() == DATE_LENGTH
            && bytes.iter().enumerate().all(|(at, byte)| match at {
                4 | 7 => *byte == b'-',
                _ => byte.is_ascii_digit(),
            });
        if !shaped {
            return Err(invalid());
        }
        let number = |range: std::ops::Range<usize>| text[range].parse::<u32>();
        let (year, month, day) = (
            number(0..4).map_err(|_| invalid())?,
            number(5..7).map_err(|_| invalid())?,
            number(8..10).map_err(|_| invalid())?,
        );
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(invalid()),
        };
        if year == 0 || day == 0 || day > days {
            return Err(invalid());
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for IsoDate {
    type Error = ProvenanceError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<IsoDate> for String {
    fn from(date: IsoDate) -> Self {
        date.0
    }
}

impl JsonSchema for IsoDate {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "IsoDate".into()
    }

    /// A ten-character string. [`IsoDate::parse`] checks the date.
    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        text_schema(
            DATE_LENGTH,
            Some(DATE_LENGTH),
            "A calendar date written YYYY-MM-DD.",
        )
    }
}

fn text_schema(min: usize, max: Option<usize>, description: &str) -> schemars::Schema {
    let mut schema = serde_json::Map::new();
    schema.insert("type".into(), "string".into());
    schema.insert("minLength".into(), min.into());
    if let Some(max) = max {
        schema.insert("maxLength".into(), max.into());
    }
    schema.insert("description".into(), description.into());
    schemars::Schema::from(schema)
}

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;
