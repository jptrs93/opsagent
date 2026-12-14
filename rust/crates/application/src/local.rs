//! Node-local identity shared by the host bootstrap and the worker.
use openssl::{
    base64,
    pkey::{Id, PKey},
};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
};

/// Replace a private file durably without ever installing a partial value.
pub fn persist(path: &Path, data: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap();
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    File::open(dir)?.sync_all()
}

/// Keep the same raw, base64-encoded Curve25519 private key as Go's wgkey.
/// Only the public key leaves the host.
pub fn wireguard(data_dir: &Path) -> io::Result<String> {
    let path = data_dir.join("wireguard.key");
    let key = match fs::read_to_string(&path) {
        Ok(s) => {
            let bytes = base64::decode_block(s.trim()).map_err(io::Error::other)?;
            PKey::private_key_from_raw_bytes(&bytes, Id::X25519)?
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = PKey::generate_x25519()?;
            let encoded = base64::encode_block(&key.raw_private_key()?);
            persist(&path, encoded.as_bytes())?;
            key
        }
        Err(e) => return Err(e),
    };
    Ok(base64::encode_block(&key.raw_public_key()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn transport_key_survives_a_restart() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let first = wireguard(dir.path())?;
        assert_eq!(first, wireguard(dir.path())?);
        let path = dir.path().join("wireguard.key");
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        fs::write(&path, b"broken")?;
        assert!(wireguard(dir.path()).is_err());
        assert_eq!(fs::read(path)?, b"broken");
        Ok(())
    }
}
