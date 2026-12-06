//! `cargo dev mint-uuid`: print a new version 7 UUID for a registry
//! constant, such as an `OperationId` or a `CommandId`.
//!
//! Nobody types or derives a registry UUID by hand. The work lives in
//! `steelgum::identity::Uuid::mint`, the one owner of minting.

use std::ffi::OsString;

pub const USAGE: &str =
    "       cargo dev mint-uuid   (prints a new version 7 UUID for a registry constant)";

/// Print one new UUID.
pub fn run(arguments: &[OsString], usage: &str) -> Result<(), String> {
    if !arguments.is_empty() {
        return Err(usage.to_owned());
    }
    println!("{}", steelgum::identity::Uuid::mint());
    Ok(())
}
