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
/// The record of an install an installer made on the machine, in the data
/// directory of the node.
pub const EXTERNAL: &str = "external-install.json";

/// The node states `time` as the external time of its release while it runs
/// this install.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct External {
    pub version: String,
    pub time: i64,
}

impl External {
    pub fn write(&self, data: &Path) -> Result<()> {
        let path = data.join(EXTERNAL);
        let stage = tempfile::NamedTempFile::new_in(data)?;
        fs::write(stage.path(), serde_json::to_vec(self)?)?;
        stage.as_file().sync_all()?;
        stage.persist(path)?;
        fs::File::open(data)?.sync_all()?;
        Ok(())
    }
}
/// Where the files of every published release are. A file the source of a
/// node does not hold is read from here.
pub const PUBLISHED: &str = "https://github.com/jptrs93/opsagent/releases/download";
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

async fn download(client: &reqwest::Client, url: String, output: &Path) -> Result<bool> {
    let mut response = client.get(&url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    ensure!(
        response.status().is_success(),
        "{url}: {}",
        response.status()
    );
    let mut file = tokio::fs::File::create(output).await?;
    while let Some(bytes) = response.chunk().await? {
        file.write_all(&bytes).await?;
    }
    file.flush().await?;
    Ok(true)
}

/// The published file of a release, which a redirect of the publisher leads
/// to. No credential is sent.
async fn published(version: &str, name: &str, output: &Path) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent("OpenDeploy")
        .build()?;
    let url = format!("{PUBLISHED}/{version}/{name}");
    ensure!(
        download(&client, url, output).await?,
        "release {version} does not publish {name}"
    );
    Ok(())
}

impl Repository<'_> {
    /// Returns whether the file came from the published release.
    async fn fetch(&self, version: &str, name: &str, output: &Path) -> Result<bool> {
        let held = match self {
            Self::Directory(root) => match tokio::fs::copy(root.join(name), output).await {
                Ok(_) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => return Err(e).with_context(|| format!("copy {name}")),
            },
            Self::Server(url, client) => {
                let url = format!("{}/{name}", url.trim_end_matches('/'));
                download(client, url, output).await?
            }
        };
        if !held {
            published(version, name, output).await?;
        }
        Ok(!held)
    }

    async fn binary(
        &self,
        version: &str,
        file: &str,
        output: &Path,
        expected: [u8; 32],
    ) -> Result<()> {
        let published = self.fetch(version, file, output).await?;
        let mut binary = tokio::fs::File::open(output).await?;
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
            "checksum mismatch for {file}"
        );
        binary
            .set_permissions(fs::Permissions::from_mode(0o755))
            .await?;
        binary.sync_all().await?;
        if let (true, Self::Directory(root)) = (published, self) {
            keep(root, file, output, expected)?;
        }
        Ok(())
    }
}

/// A directory of releases keeps what it read from the published release, so
/// the nodes that read from it find the file there. The checksum file comes
/// last: a version is listed once both are held.
fn keep(root: &Path, file: &str, verified: &Path, sha256: [u8; 32]) -> Result<()> {
    let stage = tempfile::NamedTempFile::new_in(root)?;
    fs::copy(verified, stage.path())?;
    fs::set_permissions(stage.path(), fs::Permissions::from_mode(0o755))?;
    stage.as_file().sync_all()?;
    stage.persist(root.join(file))?;
    let sum = tempfile::NamedTempFile::new_in(root)?;
    fs::write(sum.path(), format!("{}\n", hex::encode(sha256)))?;
    fs::set_permissions(sum.path(), fs::Permissions::from_mode(0o644))?;
    sum.as_file().sync_all()?;
    sum.persist(root.join(format!("{file}.sha256")))?;
    fs::File::open(root)?.sync_all()?;
    Ok(())
}

impl Source {
    fn repository(&self) -> Result<Repository<'_>> {
        Ok(match self {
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
        })
    }

    pub async fn prepare(
        &self,
        base: &Path,
        version: &str,
        hashes: Option<[[u8; 32]; 2]>,
    ) -> Result<Prepared> {
        ensure!(valid(version), "invalid release version");
        let repository = self.repository()?;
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
                    .fetch(version, &format!("{file}.sha256"), &checksum)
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
            repository
                .binary(version, &file, &stage.path().join(name), expected)
                .await?;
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

    /// Fetch the reconciler of a release, which supplies the proxy image,
    /// to `dir/version`. The file appears only with the stated hash.
    pub async fn reconciler(&self, dir: &Path, version: &str, sha256: [u8; 32]) -> Result<()> {
        ensure!(valid(version), "invalid release version");
        let stage = tempfile::NamedTempFile::new_in(dir)?;
        let file = format!("{}-{version}-linux-{ARCH}", BINARIES[1]);
        self.repository()?
            .binary(version, &file, stage.path(), sha256)
            .await?;
        stage.persist(dir.join(version))?;
        fs::File::open(dir)?.sync_all()?;
        Ok(())
    }
}

fn valid(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_alphanumeric())
        && version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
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
        let proxies = base.join("proxy");
        fs::create_dir(&proxies)?;
        assert!(source.reconciler(&proxies, "v2", [0; 32]).await.is_err());
        assert_eq!(fs::read_dir(&proxies)?.count(), 0);
        source.reconciler(&proxies, "v2", hashes[1]).await?;
        let held = fs::read(proxies.join("v2"))?;
        assert_eq!(<[u8; 32]>::from(Sha256::digest(&held)), hashes[1]);
        Ok(())
    }
}
