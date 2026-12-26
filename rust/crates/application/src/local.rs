//! The seed of a node, shared by the leader and the worker of one host.
use auth::node::Seed;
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

/// The seed of this machine, made at its first start. Every key of the node
/// follows from it, so no other key file exists.
pub fn seed(data_dir: &Path) -> io::Result<Seed> {
    let path = data_dir.join(Seed::FILE);
    match fs::read(&path) {
        Ok(content) => Seed::from_file(&content)
            .ok_or_else(|| io::Error::other(format!("{} is not a node seed", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let seed = Seed::generate().ok_or_else(|| io::Error::other("no randomness"))?;
            persist(&path, &seed.file().0)?;
            Ok(seed)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn the_seed_survives_a_restart_and_a_broken_file_is_kept() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let first = seed(dir.path())?;
        assert_eq!(first.signing_key(), seed(dir.path())?.signing_key());
        let path = dir.path().join(Seed::FILE);
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        fs::write(&path, b"broken")?;
        assert!(seed(dir.path()).is_err());
        assert_eq!(fs::read(path)?, b"broken");
        Ok(())
    }
}
