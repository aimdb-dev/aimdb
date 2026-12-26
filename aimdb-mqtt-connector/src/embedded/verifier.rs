//! Certificate verification for `mqtts://`: rustls-webpki, over the RustCrypto
//! algorithms `embedded-tls` already links.
//!
//! `embedded-tls` 0.19's own `pki` verifier must not be used for this. It never
//! checks that an issuer is a CA, so the holder of any certificate under the
//! trusted root can issue one for the broker's name. It also requires the
//! trusted root to have signed the *last* certificate the server sends, which
//! refuses servers that append a cross-signed root.

use core::marker::PhantomData;
use core::time::Duration;

use embedded_tls::{
    Aes128GcmSha256, CertificateEntryRef, CertificateRef, CertificateVerifyRef, SignatureScheme,
    TlsClock, TlsError, TlsVerifier,
};
use pki_types::{
    alg_id, AlgorithmIdentifier, CertificateDer, InvalidSignature, ServerName,
    SignatureVerificationAlgorithm, UnixTime,
};
use sha2::{Digest, Sha256, Sha384, Sha512};
use sha2_tls::Digest as _;

/// Room for the server's own certificate (DER). The rest of the chain is not
/// kept, so this covers an RSA-4096 leaf with headroom.
const CERT_BUFFER_SIZE: usize = 4096;

/// The most certificates `embedded-tls` parses from a server.
const MAX_CERTIFICATES: usize = 16;

/// What the server signs to prove it holds the certificate's key (RFC 8446,
/// section 4.4.3): 64 spaces, this context, and the transcript hash.
const SIGNATURE_CONTEXT: &[u8] = b"TLS 1.3, server CertificateVerify\x00";
const SIGNED_LEN: usize = 64 + SIGNATURE_CONTEXT.len() + 32;

/// Verifies a broker's certificate chain against one trusted root.
pub(super) struct Verifier<'a, Clock> {
    root: CertificateDer<'a>,
    host: &'a str,
    /// The server's certificate and the transcript hash it must sign, once the
    /// chain is verified.
    verified: Option<(heapless::Vec<u8, CERT_BUFFER_SIZE>, [u8; 32])>,
    clock: PhantomData<Clock>,
}

impl<'a, Clock> Verifier<'a, Clock> {
    pub(super) fn new(root_der: &'a [u8], host: &'a str) -> Self {
        Self {
            root: CertificateDer::from(root_der),
            host,
            verified: None,
            clock: PhantomData,
        }
    }
}

impl<Clock: TlsClock> TlsVerifier<Aes128GcmSha256> for Verifier<'_, Clock> {
    /// The host is given to [`Verifier::new`], so that it is checked even when
    /// `embedded-tls` is not told one.
    fn set_hostname_verification(&mut self, _hostname: &str) -> Result<(), TlsError> {
        Ok(())
    }

    fn verify_certificate(
        &mut self,
        transcript: &sha2_tls::Sha256,
        certificate: CertificateRef<'_>,
    ) -> Result<(), TlsError> {
        // Without the time an expired certificate would pass. `run_tls` waits
        // for the clock before it dials.
        let now = Clock::now().ok_or(TlsError::InvalidCertificate)?;

        let mut chain = heapless::Vec::<CertificateDer<'_>, MAX_CERTIFICATES>::new();
        for entry in &certificate.entries {
            let CertificateEntryRef::X509(der) = entry else {
                return Err(TlsError::InvalidCertificate);
            };
            chain
                .push(CertificateDer::from(*der))
                .map_err(|_| TlsError::InsufficientSpace)?;
        }
        let (leaf, intermediates) = chain.split_first().ok_or(TlsError::InvalidCertificate)?;

        let anchor = webpki::anchor_from_trusted_cert(&self.root).map_err(invalid)?;
        let server = webpki::EndEntityCert::try_from(leaf).map_err(invalid)?;
        // Finds a path from the leaf to the root, whatever else the server sent.
        server
            .verify_for_usage(
                CERTIFICATE_ALGORITHMS,
                &[anchor],
                intermediates,
                UnixTime::since_unix_epoch(Duration::from_secs(now)),
                webpki::KeyUsage::server_auth(),
                None,
                None,
            )
            .map_err(invalid)?;
        let name = ServerName::try_from(self.host).map_err(|_| TlsError::InvalidCertificate)?;
        server
            .verify_is_valid_for_subject_name(&name)
            .map_err(invalid)?;

        let leaf =
            heapless::Vec::from_slice(leaf.as_ref()).map_err(|_| TlsError::InsufficientSpace)?;
        self.verified = Some((leaf, transcript.clone().finalize().into()));
        Ok(())
    }

    fn verify_signature(&mut self, verify: CertificateVerifyRef<'_>) -> Result<(), TlsError> {
        let (leaf, transcript) = self.verified.take().ok_or(TlsError::InvalidHandshake)?;

        let mut signed = [0x20; SIGNED_LEN];
        let (context, hash) = signed[64..].split_at_mut(SIGNATURE_CONTEXT.len());
        context.copy_from_slice(SIGNATURE_CONTEXT);
        hash.copy_from_slice(&transcript);

        let algorithm: &dyn SignatureVerificationAlgorithm = match verify.signature_scheme {
            SignatureScheme::EcdsaSecp256r1Sha256 => &ECDSA_P256_SHA256,
            SignatureScheme::EcdsaSecp384r1Sha384 => &ECDSA_P384_SHA384,
            SignatureScheme::RsaPssRsaeSha256 => &RSA_PSS_SHA256,
            SignatureScheme::RsaPssRsaeSha384 => &RSA_PSS_SHA384,
            SignatureScheme::RsaPssRsaeSha512 => &RSA_PSS_SHA512,
            // TLS 1.3 allows RSA PKCS#1 signatures in certificates only.
            _ => return Err(TlsError::InvalidSignatureScheme),
        };
        let leaf = CertificateDer::from(leaf.as_slice());
        webpki::EndEntityCert::try_from(&leaf)
            .and_then(|server| server.verify_signature(algorithm, &signed, verify.signature))
            .map_err(|_| TlsError::InvalidSignature)
    }
}

fn invalid(error: webpki::Error) -> TlsError {
    crate::events::report(crate::events::MqttEvent::TlsCertificateRefused { error });
    TlsError::InvalidCertificate
}

type Verify = fn(&[u8], &[u8], &[u8]) -> Result<(), InvalidSignature>;

/// A signature algorithm rustls-webpki can call.
#[derive(Debug)]
struct Algorithm {
    public_key: AlgorithmIdentifier,
    signature: AlgorithmIdentifier,
    /// Public key, message, signature.
    verify: Verify,
}

impl SignatureVerificationAlgorithm for Algorithm {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        (self.verify)(public_key, message, signature)
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.public_key
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.signature
    }
}

/// The algorithms accepted for the signatures inside a chain.
static CERTIFICATE_ALGORITHMS: &[&dyn SignatureVerificationAlgorithm] = &[
    &ECDSA_P256_SHA256,
    &ECDSA_P256_SHA384,
    &ECDSA_P384_SHA256,
    &ECDSA_P384_SHA384,
    &RSA_PKCS1_SHA256,
    &RSA_PKCS1_SHA384,
    &RSA_PKCS1_SHA512,
];

static ECDSA_P256_SHA256: Algorithm = Algorithm {
    public_key: alg_id::ECDSA_P256,
    signature: alg_id::ECDSA_SHA256,
    verify: |key, message, signature| p256(key, &Sha256::digest(message), signature),
};
static ECDSA_P256_SHA384: Algorithm = Algorithm {
    public_key: alg_id::ECDSA_P256,
    signature: alg_id::ECDSA_SHA384,
    verify: |key, message, signature| p256(key, &Sha384::digest(message), signature),
};
static ECDSA_P384_SHA256: Algorithm = Algorithm {
    public_key: alg_id::ECDSA_P384,
    signature: alg_id::ECDSA_SHA256,
    verify: |key, message, signature| p384(key, &Sha256::digest(message), signature),
};
static ECDSA_P384_SHA384: Algorithm = Algorithm {
    public_key: alg_id::ECDSA_P384,
    signature: alg_id::ECDSA_SHA384,
    verify: |key, message, signature| p384(key, &Sha384::digest(message), signature),
};
static RSA_PKCS1_SHA256: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PKCS1_SHA256,
    verify: rsa_pkcs1::<Sha256>,
};
static RSA_PKCS1_SHA384: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PKCS1_SHA384,
    verify: rsa_pkcs1::<Sha384>,
};
static RSA_PKCS1_SHA512: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PKCS1_SHA512,
    verify: rsa_pkcs1::<Sha512>,
};
// TLS 1.3's rsa_pss_rsae schemes sign with a plain RSA key, so the key is
// identified as one, not as an RSASSA-PSS key.
static RSA_PSS_SHA256: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PSS_SHA256,
    verify: rsa_pss::<Sha256>,
};
static RSA_PSS_SHA384: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PSS_SHA384,
    verify: rsa_pss::<Sha384>,
};
static RSA_PSS_SHA512: Algorithm = Algorithm {
    public_key: alg_id::RSA_ENCRYPTION,
    signature: alg_id::RSA_PSS_SHA512,
    verify: rsa_pss::<Sha512>,
};

fn p256(key: &[u8], digest: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
    use p256::ecdsa::{signature::hazmat::PrehashVerifier as _, Signature, VerifyingKey};
    let signature = Signature::from_der(signature).map_err(|_| InvalidSignature)?;
    VerifyingKey::from_sec1_bytes(key)
        .and_then(|key| key.verify_prehash(digest, &signature))
        .map_err(|_| InvalidSignature)
}

fn p384(key: &[u8], digest: &[u8], signature: &[u8]) -> Result<(), InvalidSignature> {
    use p384::ecdsa::{signature::hazmat::PrehashVerifier as _, Signature, VerifyingKey};
    let signature = Signature::from_der(signature).map_err(|_| InvalidSignature)?;
    VerifyingKey::from_sec1_bytes(key)
        .and_then(|key| key.verify_prehash(digest, &signature))
        .map_err(|_| InvalidSignature)
}

/// Decodes an RSA public key of 2048 to 4096 bits.
fn rsa_key(key: &[u8]) -> Result<rsa::PublicKey, InvalidSignature> {
    use rsa::{pkcs1::DecodeRsaPublicKey as _, traits::PublicKeyParts as _};
    let key = rsa::PublicKey::from_pkcs1_der(key).map_err(|_| InvalidSignature)?;
    if !(2048..=4096).contains(&key.n().bit_width()) {
        return Err(InvalidSignature);
    }
    Ok(key)
}

fn rsa_pkcs1<D>(key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature>
where
    D: Digest + rsa::pkcs8::AssociatedOid,
{
    use rsa::signature::Verifier as _;
    let signature = rsa::pkcs1v15::Signature::try_from(signature).map_err(|_| InvalidSignature)?;
    rsa::pkcs1v15::VerifyingKey::<D>::new(rsa_key(key)?)
        .verify(message, &signature)
        .map_err(|_| InvalidSignature)
}

fn rsa_pss<D>(key: &[u8], message: &[u8], signature: &[u8]) -> Result<(), InvalidSignature>
where
    D: Digest + sha2::digest::FixedOutputReset,
{
    use rsa::signature::Verifier as _;
    let signature = rsa::pss::Signature::try_from(signature).map_err(|_| InvalidSignature)?;
    rsa::pss::VerifyingKey::<D>::new(rsa_key(key)?)
        .verify(message, &signature)
        .map_err(|_| InvalidSignature)
}
