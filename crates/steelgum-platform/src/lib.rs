//! The process foundations every Steelgum program shares: per-user
//! folders, diagnostic logging and error display.
//!
//! The editor, the MCP server, game runners, the updater and the
//! development tools all need these before they load any project data, so
//! this crate depends on nothing else in Steelgum. Each module is the one
//! owner of its concern (see `docs/ownership.md`):
//!
//! - [`user_folders`] resolves the per-user state, configuration and home
//!   folders.
//! - [`log`] writes diagnostics to `logs/<program>.log` and standard error.
//! - [`error_chain`] shows an error and every cause once.
//!
//! `test_support`, behind the `test-support` feature, holds helpers that
//! tests in every crate share.

pub mod error_chain;
pub mod log;
// Test helpers other crates share through the `test-support` feature, which
// only their dev-dependencies enable, so no shipped build compiles them.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod user_folders;
