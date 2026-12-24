//! TLS client configuration shared by the network drivers (rustls + aws-lc-rs, which offers the
//! post-quantum key exchange X25519MLKEM768 first).
//!
//! The certificate check follows the connection's SSL mode (see [`rbeaver_core::SslConfig::cert_check`]):
//! `None` encrypts only, `Chain` verifies the certificate chain but not the host name (libpq's verify-ca),
//! `Full` verifies both (verify-full). Trusted CAs come from the configured CA file, otherwise from the
//! operating system's trust store.

use std::sync::Arc;

use rbeaver_core::{CertCheck, SslConfig};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};

/// Build the rustls client configuration for `ssl`. Errors are user-facing ("can't read CA certificate …").
pub fn client_config(ssl: &SslConfig) -> Result<ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let algorithms = provider.signature_verification_algorithms;
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
    let builder = match ssl.cert_check() {
        CertCheck::None => builder.dangerous().with_custom_certificate_verifier(Arc::new(EncryptOnly(algorithms))),
        check => {
            let roots = Arc::new(trusted_roots(ssl)?);
            let webpki = WebPkiServerVerifier::builder_with_provider(roots, provider.clone()).build().map_err(|e| e.to_string())?;
            if check == CertCheck::Full {
                builder.with_webpki_verifier(webpki)
            } else {
                builder.dangerous().with_custom_certificate_verifier(Arc::new(ChainOnly(webpki)))
            }
        }
    };
    let (cert, key) = (ssl.client_cert.trim(), ssl.client_key.trim());
    match (cert.is_empty(), key.is_empty()) {
        (true, true) => Ok(builder.with_no_client_auth()),
        (false, false) => {
            let chain = read_certs(cert, "client certificate")?;
            let key = PrivateKeyDer::from_pem_file(expand_home(key)).map_err(|e| format!("can't read client private key {key}: {e}"))?;
            builder.with_client_auth_cert(chain, key).map_err(|e| format!("client certificate rejected: {e}"))
        }
        _ => Err("a client certificate needs both the certificate and its private key".into()),
    }
}

/// The configured CA file, or the operating system's trust store.
fn trusted_roots(ssl: &SslConfig) -> Result<RootCertStore, String> {
    let mut roots = RootCertStore::empty();
    let ca = ssl.ca_cert.trim();
    if !ca.is_empty() {
        let (added, _) = roots.add_parsable_certificates(read_certs(ca, "CA certificate")?);
        if added == 0 {
            return Err(format!("no usable certificate in CA file {ca}"));
        }
        return Ok(roots);
    }
    let native = rustls_native_certs::load_native_certs();
    for e in &native.errors {
        log::warn!("system trust store: {e}");
    }
    roots.add_parsable_certificates(native.certs);
    if roots.is_empty() {
        return Err("no trusted CA certificates found on this system; set a CA certificate in the SSL settings".into());
    }
    Ok(roots)
}

fn read_certs(path: &str, what: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(expand_home(path))
        .map_err(|e| format!("can't read {what} {path}: {e}"))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("bad PEM in {what} {path}: {e}"))?;
    if certs.is_empty() {
        return Err(format!("no certificate found in {what} {path}"));
    }
    Ok(certs)
}

/// Turn a raw TLS certificate failure from either driver into something a user can act on. Other errors pass through.
pub(crate) fn explain(raw: String) -> String {
    let lower = raw.to_lowercase();
    if !lower.contains("certificate") {
        return raw;
    }
    let why = if lower.contains("unknownissuer") {
        "the server's certificate isn't signed by a CA you trust"
    } else if lower.contains("notvalidforname") {
        "the server's certificate doesn't match the host name"
    } else if lower.contains("expired") {
        "the server's certificate has expired"
    } else if lower.contains("notvalidyet") {
        "the server's certificate isn't valid yet"
    } else if lower.contains("selfsigned") || lower.contains("self signed") {
        "the server uses a self-signed certificate"
    } else {
        "the server's certificate was rejected"
    };
    format!(
        "SSL: {why}. Add the server's CA certificate in the SSL settings, or use the \"require\" SSL mode to encrypt \
         without verifying the certificate. ({raw})"
    )
}

pub(crate) fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")), std::env::home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

/// `prefer` / `require` without a CA: the handshake signature is still checked (so the session keys belong to
/// whoever holds the certificate's key), but the certificate itself is not.
#[derive(Debug)]
struct EncryptOnly(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for EncryptOnly {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}

/// verify-ca: full WebPKI verification, except that a host-name mismatch is accepted.
#[derive(Debug)]
struct ChainOnly(Arc<WebPkiServerVerifier>);

impl ServerCertVerifier for ChainOnly {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.0.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now) {
            Err(rustls::Error::InvalidCertificate(CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. })) => {
                Ok(ServerCertVerified::assertion())
            }
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbeaver_core::SslMode;

    fn tmp(name: &str, body: &str) -> String {
        let dir = std::env::temp_dir().join(format!("rbeaver-tls-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn explains_certificate_failures() {
        let e = explain("CodecError { IO error: `invalid peer certificate: UnknownIssuer' }".into());
        assert!(e.starts_with("SSL: the server's certificate isn't signed by a CA you trust."), "{e}");
        assert!(e.contains("\"require\""));
        assert!(explain("invalid peer certificate: NotValidForName".into()).contains("doesn't match the host name"));
        assert_eq!(explain("Access denied for user 'x'".into()), "Access denied for user 'x'");
    }

    #[test]
    fn builds_a_config_for_every_mode_without_files() {
        for mode in [SslMode::Default, SslMode::Prefer, SslMode::Require] {
            let ssl = SslConfig { mode, ..Default::default() };
            assert!(client_config(&ssl).is_ok(), "{mode:?}");
        }
    }

    #[test]
    fn offers_post_quantum_key_exchange_first() {
        let config = client_config(&SslConfig { mode: SslMode::Require, ..Default::default() }).unwrap();
        let groups: Vec<_> = config.crypto_provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups[0], rustls::NamedGroup::X25519MLKEM768);
        assert!(groups.contains(&rustls::NamedGroup::X25519), "servers without it still work: {groups:?}");
    }

    #[test]
    fn reports_unreadable_or_empty_certificate_files_clearly() {
        let ssl = SslConfig { mode: SslMode::VerifyCa, ca_cert: "/nonexistent/ca.pem".into(), ..Default::default() };
        let err = client_config(&ssl).unwrap_err();
        assert!(err.contains("CA certificate") && err.contains("/nonexistent/ca.pem"), "{err}");
        let empty = tmp("empty.pem", "not a certificate\n");
        let ssl = SslConfig { mode: SslMode::VerifyFull, ca_cert: empty.clone(), ..Default::default() };
        let err = client_config(&ssl).unwrap_err();
        assert!(err.contains("no certificate found"), "{err}");
        let ssl = SslConfig { mode: SslMode::Require, client_cert: empty, ..Default::default() };
        assert!(client_config(&ssl).unwrap_err().contains("both the certificate and its private key"));
    }
}
