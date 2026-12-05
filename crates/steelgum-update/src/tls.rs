//! HTTPS for the update check: rustls with the RustCrypto provider, so the
//! updater links no C or assembly cryptography (no `ring`, no `aws-lc-rs`).
//! Certificates are verified against the Mozilla roots in `webpki-roots`,
//! which are compiled in and need no platform library.

use std::sync::{Arc, LazyLock};

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// One provider for the process, so every agent shares ureq's connection
/// pool key (ureq pools connections by provider identity).
static CRYPTO_PROVIDER: LazyLock<Arc<rustls::crypto::CryptoProvider>> =
    LazyLock::new(|| Arc::new(rustls_rustcrypto::provider()));

/// The TLS settings every updater request uses. ureq is built without a
/// default provider, so a request without this config fails instead of
/// silently choosing one.
pub(crate) fn tls_config() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::WebPki)
        .disable_verification(false)
        .unversioned_rustls_crypto_provider(Arc::clone(&CRYPTO_PROVIDER))
        .build()
}

#[cfg(test)]
#[path = "tls_tests.rs"]
mod tests;
