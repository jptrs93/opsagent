//! Shared release preparation for installation and projection-driven upgrades.
use anyhow::{Context, anyhow};
use sha2::{Digest, Sha256};
use std::{
    fmt, fs,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    NotFound,
    Download,
    HashMismatch,
    VersionMismatch,
    Install,
}

#[derive(Debug)]
pub struct Error {
    pub cause: Cause,
    pub detail: anyhow::Error,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.detail.fmt(f)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.detail.source()
    }
}

pub type Result<T> = std::result::Result<T, Error>;

trait Caused<T> {
    fn cause(self, cause: Cause) -> Result<T>;
}

impl<T, E: Into<anyhow::Error>> Caused<T> for std::result::Result<T, E> {
    fn cause(self, cause: Cause) -> Result<T> {
        self.map_err(|e| Error {
            cause,
            detail: e.into(),
        })
    }
}

use Cause::*;

/// The node states `time` as the external time of its release while it runs
/// this install.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct External {
    pub version: String,
    pub time: i64,
}

impl External {
    pub fn write(&self, data: &Path) -> anyhow::Result<()> {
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
        let tmp = tempfile::tempdir_in(&self.base).cause(Install)?;
        symlink(self.stage.path(), tmp.path().join("current")).cause(Install)?;
        let release = self.stage.keep();
        sync(release.parent().unwrap())?;
        fs::rename(tmp.path().join("current"), self.base.join("current")).cause(Install)?;
        sync(&self.base)
    }
}

fn sync(dir: &Path) -> Result<()> {
    fs::File::open(dir)
        .and_then(|d| d.sync_all())
        .cause(Install)
}

enum Repository<'a> {
    Directory(&'a Path),
    Server(&'a str, reqwest::Client),
}

async fn download(client: &reqwest::Client, url: String, output: &Path) -> Result<bool> {
    let mut response = client.get(&url).send().await.cause(Download)?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(false);
    }
    if !response.status().is_success() {
        return Err(anyhow!("{url}: {}", response.status())).cause(Download);
    }
    let mut file = tokio::fs::File::create(output).await.cause(Install)?;
    while let Some(bytes) = response.chunk().await.cause(Download)? {
        file.write_all(&bytes).await.cause(Install)?;
    }
    file.flush().await.cause(Install)?;
    Ok(true)
}

/// The published file of a release, which a redirect of the publisher leads
/// to. No credential is sent.
async fn published(version: &str, name: &str, output: &Path) -> Result<()> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent("OpenDeploy")
        .build()
        .cause(Download)?;
    let url = format!("{PUBLISHED}/{version}/{name}");
    if !download(&client, url, output).await? {
        return Err(anyhow!("release {version} does not publish {name}")).cause(NotFound);
    }
    Ok(())
}

impl Repository<'_> {
    /// Returns whether the file came from the published release.
    async fn fetch(&self, version: &str, name: &str, output: &Path) -> Result<bool> {
        let held = match self {
            Self::Directory(root) => match tokio::fs::copy(root.join(name), output).await {
                Ok(_) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
                Err(e) => {
                    return Err(e)
                        .with_context(|| format!("copy {name}"))
                        .cause(Download);
                }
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
        let mut binary = tokio::fs::File::open(output).await.cause(Install)?;
        let mut digest = Sha256::new();
        let mut buffer = vec![0; 128 * 1024];
        loop {
            let n = binary.read(&mut buffer).await.cause(Install)?;
            if n == 0 {
                break;
            }
            digest.update(&buffer[..n]);
        }
        if <[u8; 32]>::from(digest.finalize()) != expected {
            return Err(anyhow!("checksum mismatch for {file}")).cause(HashMismatch);
        }
        binary
            .set_permissions(fs::Permissions::from_mode(0o755))
            .await
            .cause(Install)?;
        binary.sync_all().await.cause(Install)?;
        if let (true, Self::Directory(root)) = (published, self) {
            keep(root, file, output, expected).cause(Install)?;
        }
        Ok(())
    }
}

/// A directory of releases keeps what it read from the published release, so
/// the nodes that read from it find the file there. The checksum file comes
/// last: a version is listed once both are held.
fn keep(root: &Path, file: &str, verified: &Path, sha256: [u8; 32]) -> anyhow::Result<()> {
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
                let client = || -> anyhow::Result<reqwest::Client> {
                    let mut client = reqwest::Client::builder()
                        .timeout(Duration::from_secs(300))
                        .redirect(reqwest::redirect::Policy::none());
                    if let Some(path) = ca {
                        for cert in reqwest::Certificate::from_pem_bundle(&fs::read(path)?)? {
                            client = client.add_root_certificate(cert);
                        }
                    }
                    Ok(client.build()?)
                };
                Repository::Server(url, client().cause(Download)?)
            }
        })
    }

    pub async fn prepare(
        &self,
        base: &Path,
        version: &str,
        hashes: Option<[[u8; 32]; 2]>,
    ) -> Result<Prepared> {
        named(version)?;
        let repository = self.repository()?;
        let releases = base.join("release");
        fs::create_dir_all(&releases).cause(Install)?;
        let stage = tempfile::Builder::new()
            .prefix(&format!("{version}-"))
            .tempdir_in(releases)
            .cause(Install)?;
        for (index, name) in BINARIES.iter().enumerate() {
            let file = format!("{name}-{version}-linux-{ARCH}");
            let expected = if let Some(digests) = hashes {
                digests[index]
            } else {
                let checksum = stage.path().join("checksum");
                repository
                    .fetch(version, &format!("{file}.sha256"), &checksum)
                    .await?;
                let bytes = fs::read_to_string(&checksum).cause(Install)?;
                let mut digest = [0; 32];
                let stated = bytes.split_whitespace().next().context("missing checksum");
                stated
                    .and_then(|hex| Ok(hex::decode_to_slice(hex, &mut digest)?))
                    .cause(Download)?;
                fs::remove_file(checksum).cause(Install)?;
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
                .await
                .cause(VersionMismatch)?;
            if !output.status.success()
                || output.stdout.trim_ascii() != format!("{name} {version}").as_bytes()
            {
                return Err(anyhow!("version mismatch for {name}")).cause(VersionMismatch);
            }
        }
        sync(stage.path())?;
        Ok(Prepared {
            stage,
            base: base.to_owned(),
        })
    }

    /// Fetch the reconciler of a release, which supplies the proxy image,
    /// to `dir/version`. The file appears only with the stated hash.
    pub async fn reconciler(&self, dir: &Path, version: &str, sha256: [u8; 32]) -> Result<()> {
        named(version)?;
        let stage = tempfile::NamedTempFile::new_in(dir).cause(Install)?;
        let file = format!("{}-{version}-linux-{ARCH}", BINARIES[1]);
        self.repository()?
            .binary(version, &file, stage.path(), sha256)
            .await?;
        stage.persist(dir.join(version)).cause(Install)?;
        sync(dir)
    }
}

fn named(version: &str) -> Result<()> {
    if version.starts_with(|c: char| c.is_ascii_alphanumeric())
        && version
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
    {
        return Ok(());
    }
    Err(anyhow!("invalid release version")).cause(NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_switch_after_both_hashes_and_versions_match() -> anyhow::Result<()> {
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

    fn release(dir: &Path, version: &str, bodies: [&str; 2]) -> [[u8; 32]; 2] {
        let mut hashes = [[0; 32]; 2];
        for (i, name) in BINARIES.iter().enumerate() {
            hashes[i] = Sha256::digest(bodies[i].as_bytes()).into();
            fs::write(
                dir.join(format!("{name}-{version}-linux-{ARCH}")),
                bodies[i],
            )
            .unwrap();
        }
        hashes
    }

    fn answering(status: &'static str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 4096]);
                let _ = write!(stream, "HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n");
            }
        });
        url
    }

    #[tokio::test]
    async fn a_failure_states_its_cause() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let (base, releases) = (dir.path().join("base"), dir.path().join("releases"));
        fs::create_dir_all(&releases)?;
        fs::create_dir_all(&base)?;
        let source = Source::Directory(releases.clone());
        let script = |name: &str, version: &str| format!("#!/bin/sh\necho {name} {version}\n");
        let own = |version: &str| [script(BINARIES[0], version), script(BINARIES[1], version)];
        let cause = |r: Result<Prepared>| r.unwrap_err().cause;

        assert_eq!(cause(source.prepare(&base, "../v1", None).await), NotFound);
        assert_eq!(
            source
                .reconciler(&base, "", [0; 32])
                .await
                .unwrap_err()
                .cause,
            NotFound
        );

        let v1 = own("v1");
        let hashes = release(&releases, "v1", [&v1[0], &v1[1]]);
        let mut bad = hashes;
        bad[0] = [0; 32];
        assert_eq!(
            cause(source.prepare(&base, "v1", Some(bad)).await),
            HashMismatch
        );
        assert_eq!(
            source
                .reconciler(&base, "v1", [0; 32])
                .await
                .unwrap_err()
                .cause,
            HashMismatch
        );

        let other = own("v1");
        let hashes = release(&releases, "v2", [&other[0], &other[1]]);
        assert_eq!(
            cause(source.prepare(&base, "v2", Some(hashes)).await),
            VersionMismatch
        );
        let hashes = release(&releases, "v3", ["not a program", "not a program"]);
        assert_eq!(
            cause(source.prepare(&base, "v3", Some(hashes)).await),
            VersionMismatch
        );

        fs::create_dir(releases.join(format!("{}-v4-linux-{ARCH}", BINARIES[0])))?;
        assert_eq!(
            cause(source.prepare(&base, "v4", Some([[0; 32]; 2])).await),
            Download
        );
        for status in ["500 Internal Server Error", "403 Forbidden"] {
            let server = Source::Server {
                url: answering(status),
                ca: None,
            };
            assert_eq!(
                cause(server.prepare(&base, "v1", Some(hashes)).await),
                Download
            );
        }
        let unreachable = Source::Server {
            url: "http://127.0.0.1:1".into(),
            ca: None,
        };
        assert_eq!(
            unreachable
                .reconciler(&base, "v1", [0; 32])
                .await
                .unwrap_err()
                .cause,
            Download
        );
        let missing_ca = Source::Server {
            url: "http://127.0.0.1:1".into(),
            ca: Some(dir.path().join("no-ca.pem")),
        };
        assert_eq!(
            cause(missing_ca.prepare(&base, "v1", Some(hashes)).await),
            Download
        );

        let file = dir.path().join("file");
        fs::write(&file, "")?;
        let hashes = release(&releases, "v1", [&v1[0], &v1[1]]);
        assert_eq!(
            cause(source.prepare(&file, "v1", Some(hashes)).await),
            Install
        );
        assert_eq!(
            source
                .reconciler(&dir.path().join("absent"), "v1", hashes[1])
                .await
                .unwrap_err()
                .cause,
            Install
        );
        let prepared = source.prepare(&base, "v1", Some(hashes)).await?;
        fs::remove_dir_all(&base)?;
        assert_eq!(prepared.activate().unwrap_err().cause, Install);
        Ok(())
    }

    #[test]
    fn a_failure_reads_as_its_detail() {
        let failed: Result<()> = Err(anyhow!("checksum mismatch for x")).cause(HashMismatch);
        let carried = anyhow::Error::from(failed.unwrap_err());
        assert_eq!(carried.to_string(), "checksum mismatch for x");
        assert_eq!(
            carried.downcast_ref::<Error>().map(|e| e.cause),
            Some(HashMismatch)
        );
    }
}
