use anyhow::{bail, Context, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, sync::Arc};

#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    secret: String,
    cert: String,
    tls_key: String,
}

pub struct Identity {
    signing: SigningKey,
    pub id: String,
    pub cert: Vec<u8>,
    pub tls_key: Vec<u8>,
}

pub fn fingerprint(public: &[u8]) -> String {
    hex::encode(Sha256::digest(public))
}

pub fn atomic_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let parent = path.parent().context("保存路径无效")?;
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(windows)]
    crate::private_files::restrict_to_current_user(temp.path(), false)?;
    use std::io::Write;
    temp.write_all(&serde_json::to_vec_pretty(value)?)?;
    temp.as_file().sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

impl Identity {
    pub fn load(dir: &Path) -> Result<Arc<Self>> {
        fs::create_dir_all(dir)?;
        #[cfg(windows)]
        crate::private_files::restrict_to_current_user(dir, true)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        let path = dir.join("identity.json");
        #[cfg(windows)]
        if path.exists() {
            crate::private_files::restrict_to_current_user(&path, false)?;
        }
        let stored: StoredIdentity = if path.exists() {
            serde_json::from_slice(&fs::read(&path)?)
                .context("设备身份文件损坏，请先备份后再移除 identity.json")?
        } else {
            let signing = SigningKey::generate(&mut OsRng);
            let cert = rcgen::generate_simple_self_signed(vec!["fasttransfer.local".into()])?;
            let stored = StoredIdentity {
                secret: hex::encode(signing.to_bytes()),
                cert: hex::encode(cert.cert.der()),
                tls_key: hex::encode(cert.key_pair.serialize_der()),
            };
            atomic_json(&path, &stored)?;
            stored
        };
        let secret: [u8; 32] = hex::decode(stored.secret)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("设备密钥长度无效"))?;
        let signing = SigningKey::from_bytes(&secret);
        let id = fingerprint(signing.verifying_key().as_bytes());
        Ok(Arc::new(Self {
            signing,
            id,
            cert: hex::decode(stored.cert)?,
            tls_key: hex::decode(stored.tls_key)?,
        }))
    }
    pub fn public(&self) -> String {
        hex::encode(self.signing.verifying_key().as_bytes())
    }
    pub fn sign(&self, message: &[u8]) -> String {
        hex::encode(self.signing.sign(message).to_bytes())
    }
    pub fn verify(public: &str, signature: &str, message: &[u8]) -> Result<String> {
        let bytes: [u8; 32] = hex::decode(public)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("无效公钥"))?;
        let signature = Signature::from_slice(&hex::decode(signature)?)?;
        VerifyingKey::from_bytes(&bytes)?
            .verify(message, &signature)
            .context("设备身份认证失败")?;
        Ok(fingerprint(&bytes))
    }
    pub fn server_config(&self) -> Result<Arc<rustls::ServerConfig>> {
        let mut config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.cert.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.tls_key.clone())),
            )?;
        config.alpn_protocols = vec![b"fasttransfer/1".to_vec()];
        Ok(Arc::new(config))
    }
}

/// Self-signed TLS proves certificate possession; protocol.rs binds that exact
/// certificate to the persistent Ed25519 identity before any offer is accepted.
#[derive(Debug)]
struct SelfSignedVerifier;
impl rustls::client::danger::ServerCertVerifier for SelfSignedVerifier {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::ring::default_provider().signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}
pub fn client_config() -> Arc<rustls::ClientConfig> {
    let mut config = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(SelfSignedVerifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"fasttransfer/1".to_vec()];
    Arc::new(config)
}
pub fn validate_identity(expected: &str, actual: &str) -> Result<()> {
    if expected != actual {
        bail!("目标设备身份已改变，请重新搜索并核对指纹");
    }
    Ok(())
}
