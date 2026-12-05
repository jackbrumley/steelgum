use std::sync::Arc;

use rustls::{
    CipherSuite, ClientConfig, ClientConnection, NamedGroup, RootCertStore, ServerConfig,
    ServerConnection, SignatureScheme,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName},
};

use super::*;

// A P-256 root and a server certificate for `update.test` it signed, valid
// until 2126, made with OpenSSL for these tests only.
const TEST_ROOT: &[u8] = include_bytes!("../fixtures/tls/root.der");
const TEST_SERVER: &[u8] = include_bytes!("../fixtures/tls/server.der");
const TEST_SERVER_KEY: &[u8] = include_bytes!("../fixtures/tls/server-key.der");
const TEST_HOST: &str = "update.test";

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    tls_config()
        .unversioned_rustls_crypto_provider()
        .clone()
        .expect("the updater names its crypto provider")
}

fn suite_names(provider: &rustls::crypto::CryptoProvider) -> Vec<CipherSuite> {
    provider
        .cipher_suites
        .iter()
        .map(|suite| suite.suite())
        .collect()
}

#[test]
fn updater_verifies_webpki_roots_with_the_rustcrypto_provider() {
    let config = tls_config();
    assert_eq!(config.provider(), TlsProvider::Rustls);
    assert!(matches!(config.root_certs(), RootCerts::WebPki));
    assert!(!config.disable_verification());
    let provider = provider();
    assert!(
        Arc::ptr_eq(&provider, &CRYPTO_PROVIDER),
        "one shared provider"
    );
    assert_eq!(
        suite_names(&provider),
        suite_names(&rustls_rustcrypto::provider())
    );
}

/// api.github.com negotiates TLS 1.3, AES-128-GCM and X25519 and serves an
/// all-ECDSA chain (P-256 leaf, P-384 intermediates and root). RSA is kept so
/// a move to an RSA certificate does not stop the updater.
#[test]
fn provider_covers_what_the_release_endpoint_needs() {
    let provider = provider();
    let suites = suite_names(&provider);
    for suite in [
        CipherSuite::TLS13_AES_128_GCM_SHA256,
        CipherSuite::TLS13_AES_256_GCM_SHA384,
        CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
    ] {
        assert!(suites.contains(&suite), "missing {suite:?}");
    }
    let groups: Vec<NamedGroup> = provider
        .kx_groups
        .iter()
        .map(|group| group.name())
        .collect();
    for group in [
        NamedGroup::X25519,
        NamedGroup::secp256r1,
        NamedGroup::secp384r1,
    ] {
        assert!(groups.contains(&group), "missing {group:?}");
    }
    let schemes = provider
        .signature_verification_algorithms
        .supported_schemes();
    for scheme in [
        SignatureScheme::ECDSA_NISTP256_SHA256,
        SignatureScheme::ECDSA_NISTP384_SHA384,
        SignatureScheme::RSA_PKCS1_SHA256,
        SignatureScheme::RSA_PSS_SHA256,
    ] {
        assert!(schemes.contains(&scheme), "missing {scheme:?}");
    }
}

fn client(roots: RootCertStore) -> ClientConnection {
    let config = ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("the provider supports TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(TEST_HOST).expect("host name");
    ClientConnection::new(Arc::new(config), name).expect("client connection")
}

fn server() -> ServerConnection {
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TEST_SERVER_KEY.to_vec()));
    let config = ServerConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_safe_default_protocol_versions()
        .expect("the provider supports TLS 1.2 and 1.3")
        .with_no_client_auth()
        .with_single_cert(vec![CertificateDer::from(TEST_SERVER.to_vec())], key)
        .expect("server certificate");
    ServerConnection::new(Arc::new(config)).expect("server connection")
}

/// Run the handshake in memory until both sides finish or one fails.
fn handshake(
    client: &mut ClientConnection,
    server: &mut ServerConnection,
) -> Result<(), rustls::Error> {
    while client.is_handshaking() || server.is_handshaking() {
        let mut bytes = Vec::new();
        client
            .write_tls(&mut bytes)
            .expect("client writes to memory");
        server
            .read_tls(&mut bytes.as_slice())
            .expect("server reads from memory");
        server.process_new_packets()?;
        bytes.clear();
        server
            .write_tls(&mut bytes)
            .expect("server writes to memory");
        client
            .read_tls(&mut bytes.as_slice())
            .expect("client reads from memory");
        client.process_new_packets()?;
    }
    Ok(())
}

#[test]
fn provider_completes_a_verified_tls13_handshake() {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(TEST_ROOT))
        .expect("test root");
    let mut client = client(roots);
    let mut server = server();
    handshake(&mut client, &mut server).expect("handshake");
    assert_eq!(
        client.protocol_version(),
        Some(rustls::ProtocolVersion::TLSv1_3)
    );
    assert_eq!(
        client
            .negotiated_key_exchange_group()
            .map(|group| group.name()),
        Some(NamedGroup::X25519)
    );
}

#[test]
fn webpki_roots_reject_a_certificate_they_did_not_issue() {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let mut client = client(roots);
    let mut server = server();
    let error = handshake(&mut client, &mut server).expect_err("an untrusted server must fail");
    assert_eq!(
        error,
        rustls::Error::InvalidCertificate(rustls::CertificateError::UnknownIssuer)
    );
}
