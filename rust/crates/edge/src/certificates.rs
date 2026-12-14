//! Certificates of the public listener by server name. A handshake reads
//! the current entry, so a renewal replaces a certificate without a restart.
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
};
use tokio_rustls::rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};

/// A chain and its private key from one PEM bundle.
pub fn certified(bundle: &[u8]) -> Option<Arc<CertifiedKey>> {
    #[expect(deprecated, reason = "ring is the provider this workspace links")]
    let provider = tokio_rustls::rustls::crypto::ring::default_provider();
    let chain = CertificateDer::pem_slice_iter(bundle)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let key = PrivateKeyDer::from_pem_slice(bundle).ok()?;
    CertifiedKey::from_der(chain, key, &provider)
        .ok()
        .map(Arc::new)
}

#[derive(Debug, Default)]
pub struct Certificates {
    names: RwLock<HashMap<String, Arc<CertifiedKey>>>,
    fallback: RwLock<Option<Arc<CertifiedKey>>>,
}

impl Certificates {
    pub fn set(&self, name: &str, key: Arc<CertifiedKey>) {
        self.names
            .write()
            .unwrap()
            .insert(name.to_ascii_lowercase(), key);
    }

    pub fn remove(&self, name: &str) {
        self.names
            .write()
            .unwrap()
            .remove(&name.to_ascii_lowercase());
    }

    /// Served to a client that names no server or an unknown one, such as
    /// a browser that reaches a self-hosted primary by address.
    pub fn set_fallback(&self, key: Option<Arc<CertifiedKey>>) {
        *self.fallback.write().unwrap() = key;
    }
}

impl ResolvesServerCert for Certificates {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        hello
            .server_name()
            .and_then(|name| self.names.read().unwrap().get(name).cloned())
            .or_else(|| self.fallback.read().unwrap().clone())
    }
}
