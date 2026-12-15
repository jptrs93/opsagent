//! Shared release preparation for installation and projection-driven upgrades.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

pub const BASE: &str = "/usr/local/lib/opendeploy";
const BINARIES: [&str; 2] = ["opendeploy-node", "opendeploy-reconciler"];
const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "amd64"
};

#[derive(Clone, Debug)]
pub enum Source {
    Directory(PathBuf),
    Server { url: String, ca: Option<PathBuf> },
}

#[derive(Debug)]
pub struct Prepared {
    stage: tempfile::TempDir,
    base: PathBuf,
}

impl Prepared {
    pub fn reconciler(&self) -> PathBuf {
        self.stage.path().join(BINARIES[1])
    }

    /// Keep the old directory intact. Even during the switch, a running node
    /// finds its own child by resolving the executable it started from.
    pub fn activate(self) -> Result<()> {
        let tmp = tempfile::tempdir_in(&self.base)?;
        symlink(self.stage.path(), tmp.path().join("current"))?;
        let release = self.stage.keep();
        fs::File::open(release.parent().unwrap())?.sync_all()?;
        fs::rename(tmp.path().join("current"), self.base.join("current"))?;
        fs::File::open(self.base)?.sync_all()?;
        Ok(())
    }
}

enum Repository<'a> {
    Directory(&'a Path),
    Server(&'a str, reqwest::Client),
}

impl Repository<'_> {
    async fn fetch(&self, name: &str, output: &Path) -> Result<()> {
        match self {
            Self::Directory(root) => {
                tokio::fs::copy(root.join(name), output)
                    .await
                    .with_context(|| format!("copy {name}"))?;
            }
            Self::Server(url, client) => {
                let mut response = client
                    .get(format!("{}/{name}", url.trim_end_matches('/')))
                    .send()
                    .await?
                    .error_for_status()?;
                let mut file = tokio::fs::File::create(output).await?;
                while let Some(bytes) = response.chunk().await? {
                    file.write_all(&bytes).await?;
                }
                file.flush().await?;
            }
        }
        Ok(())
    }
}

impl Source {
    pub async fn prepare(
        &self,
        base: &Path,
        version: &str,
        hashes: Option<[[u8; 32]; 2]>,
    ) -> Result<Prepared> {
        ensure!(
            version.starts_with(|c: char| c.is_ascii_alphanumeric())
                && version
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c)),
            "invalid release version"
        );
        let repository = match self {
            Source::Directory(root) => Repository::Directory(root),
            Source::Server { url, ca } => {
                let mut client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(300))
                    .redirect(reqwest::redirect::Policy::none());
                if let Some(path) = ca {
                    for cert in reqwest::Certificate::from_pem_bundle(&fs::read(path)?)? {
                        client = client.add_root_certificate(cert);
                    }
                }
                Repository::Server(url, client.build()?)
            }
        };
        let releases = base.join("release");
        fs::create_dir_all(&releases)?;
        let stage = tempfile::Builder::new()
            .prefix(&format!("{version}-"))
            .tempdir_in(releases)?;
        for (index, name) in BINARIES.iter().enumerate() {
            let file = format!("{name}-{version}-linux-{ARCH}");
            let expected = if let Some(digests) = hashes {
                digests[index]
            } else {
                let checksum = stage.path().join("checksum");
                repository
                    .fetch(&format!("{file}.sha256"), &checksum)
                    .await?;
                let bytes = fs::read_to_string(&checksum)?;
                let mut digest = [0; 32];
                hex::decode_to_slice(
                    bytes
                        .split_whitespace()
                        .next()
                        .context("missing checksum")?,
                    &mut digest,
                )?;
                fs::remove_file(checksum)?;
                digest
            };
            let path = stage.path().join(name);
            repository.fetch(&file, &path).await?;
            let mut binary = tokio::fs::File::open(&path).await?;
            let mut digest = Sha256::new();
            let mut buffer = vec![0; 128 * 1024];
            loop {
                let n = binary.read(&mut buffer).await?;
                if n == 0 {
                    break;
                }
                digest.update(&buffer[..n]);
            }
            ensure!(
                <[u8; 32]>::from(digest.finalize()) == expected,
                "checksum mismatch for {name}"
            );
            binary
                .set_permissions(fs::Permissions::from_mode(0o755))
                .await?;
            binary.sync_all().await?;
        }
        // Verify the complete pair before executing either binary.
        for name in BINARIES {
            let output = Command::new(stage.path().join(name))
                .arg("--version")
                .env_remove("OPENDEPLOY_NODE_INVITE")
                .kill_on_drop(true)
                .output()
                .await?;
            ensure!(
                output.status.success()
                    && std::str::from_utf8(&output.stdout)?.trim() == format!("{name} {version}"),
                "version mismatch for {name}"
            );
        }
        fs::File::open(stage.path())?.sync_all()?;
        Ok(Prepared {
            stage,
            base: base.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_switch_after_both_hashes_and_versions_match() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path();
        let source = Source::Directory(base.into());
        let mut hashes = [[0; 32]; 2];
        for (i, name) in BINARIES.iter().enumerate() {
            let body = format!("#!/bin/sh\necho {name} v1\n");
            hashes[i] = Sha256::digest(body.as_bytes()).into();
            for v in ["v1", "v2"] {
                let path = format!("{name}-{v}-linux-{ARCH}");
                fs::write(base.join(&path), &body)?;
                fs::write(base.join(format!("{path}.sha256")), hex::encode(hashes[i]))?;
            }
        }
        let initial = source.prepare(base, "v1", None).await?;
        assert!(!base.join("current").exists());
        initial.activate()?;
        let old = fs::read_link(base.join("current"))?;
        assert!(source.prepare(base, "v2", Some(hashes)).await.is_err());
        let mut bad = hashes;
        bad[1] = [0; 32];
        assert!(source.prepare(base, "v1", Some(bad)).await.is_err());
        assert_eq!(fs::read_link(base.join("current"))?, old);
        source.prepare(base, "v1", Some(hashes)).await?.activate()?;
        assert_ne!(fs::read_link(base.join("current"))?, old);
        assert!(old.join(BINARIES[1]).exists());
        Ok(())
    }
}
