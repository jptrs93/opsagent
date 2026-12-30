//! The keys of a node, shared by the leader and the worker of one host.
use auth::node::MachineKeys;
use std::{
    fs::File,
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

/// Load or atomically install the independent keys for this machine.
pub fn machine_keys(data_dir: &Path) -> io::Result<MachineKeys> {
    let path = data_dir.join(MachineKeys::FILE);
    match MachineKeys::read(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let machine_keys =
                MachineKeys::generate().ok_or_else(|| io::Error::other("no randomness"))?;
            persist(&path, &machine_keys.file().0)?;
            Ok(machine_keys)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn machine_keys_survive_a_restart_and_a_broken_file_is_kept() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let first = machine_keys(dir.path())?;
        assert_eq!(first.signing_key(), machine_keys(dir.path())?.signing_key());
        let path = dir.path().join(MachineKeys::FILE);
        assert_eq!(path.metadata()?.permissions().mode() & 0o777, 0o600);
        fs::write(&path, b"broken")?;
        assert!(machine_keys(dir.path()).is_err());
        assert_eq!(fs::read(path)?, b"broken");
        Ok(())
    }
}
