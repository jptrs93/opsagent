//! Only canonical public GitHub HTTPS repository URLs can receive a GitHub credential.
pub fn repository(url: &str) -> Option<(&str, &str)> {
    let path = url
        .strip_prefix("https://github.com/")?
        .trim_end_matches('/');
    let (owner, repo) = path.split_once('/')?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    for name in [owner, repo] {
        if matches!(name, "" | "." | "..")
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        {
            return None;
        }
    }
    Some((owner, repo))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_an_exact_origin_and_two_components() {
        assert_eq!(
            repository("https://github.com/team/repo.git"),
            Some(("team", "repo"))
        );
        for url in [
            "https://github.com.example/team/repo",
            "https://github.com@other/team/repo",
            "http://github.com/team/repo",
            "https://github.com/team/repo/tree",
            "https://github.com/team/..",
            "https://github.com/team/%2E%2E",
        ] {
            assert_eq!(repository(url), None);
        }
    }
}

use crate::{
    git::{self, Version},
    remote::{Error, Remote, Result, millis, path},
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Repo {
    default_branch: String,
}
#[derive(Deserialize)]
struct Branch {
    name: String,
}
#[derive(Deserialize)]
struct Revision {
    sha: String,
    commit: Details,
}
#[derive(Deserialize)]
struct Details {
    message: String,
    author: Author,
}
#[derive(Deserialize)]
struct Author {
    name: String,
    date: String,
}
#[derive(Deserialize)]
struct File {
    r#type: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub binaries: Vec<Binary>,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Binary {
    pub architecture: datamodel::entities::core::CpuArchitecture,
    pub sha256: [u8; 32],
    pub reconciler_sha256: [u8; 32],
}

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    name: Option<String>,
    published_at: String,
    author: Publisher,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Publisher {
    login: String,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}

const ARCHITECTURES: [(&str, datamodel::entities::core::CpuArchitecture); 2] = [
    ("amd64", datamodel::entities::core::CpuArchitecture::Amd64),
    ("arm64", datamodel::entities::core::CpuArchitecture::Arm64),
];

/// A version can be published for one architecture before the other.
/// A partially published pair is never offered to an operator.
fn binaries(tag: &str, digest: impl Fn(&str) -> Option<[u8; 32]>) -> Vec<Binary> {
    ARCHITECTURES
        .into_iter()
        .filter_map(|(suffix, architecture)| {
            let target = format!("{tag}-linux-{suffix}");
            Some(Binary {
                architecture,
                sha256: digest(&format!("opendeploy-node-{target}"))?,
                reconciler_sha256: digest(&format!("opendeploy-reconciler-{target}"))?,
            })
        })
        .collect()
}

/// The self-hosted release directory is also the worker download root.
/// Discover versions from staged node files, never a client-supplied path.
pub fn installed(dir: &std::path::Path, tag: &str) -> Result<Vec<Release>> {
    use std::{collections::BTreeMap, fs};
    let mut versions = BTreeMap::new();
    for entry in fs::read_dir(dir).map_err(|_| Error::Unavailable)? {
        let entry = entry.map_err(|_| Error::Unavailable)?;
        let name = entry.file_name();
        let Some(file) = name
            .to_str()
            .and_then(|s| s.strip_prefix("opendeploy-node-"))
        else {
            continue;
        };
        let Some(id) = file
            .strip_suffix("-linux-amd64")
            .or_else(|| file.strip_suffix("-linux-arm64"))
        else {
            continue;
        };
        if !tag.is_empty() && tag != id {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .map_err(|_| Error::Unavailable)?;
        let time = modified
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as i64;
        versions.insert(id.to_owned(), time);
    }
    let mut releases = Vec::new();
    for (id, time) in versions {
        let binaries = binaries(&id, |file| {
            if !dir.join(file).is_file() {
                return None;
            }
            let hash = fs::read_to_string(dir.join(format!("{file}.sha256"))).ok()?;
            let mut sum = [0; 32];
            hex::decode_to_slice(hash.split_whitespace().next()?, &mut sum).ok()?;
            Some(sum)
        });
        if !binaries.is_empty() {
            releases.push(Release {
                version: Version {
                    label: id.clone(),
                    id,
                    time,
                    author: "local".into(),
                },
                binaries,
            });
        }
    }
    releases.sort_by_key(|r| std::cmp::Reverse(r.version.time));
    Ok(releases)
}

/// The releases a primary offers: the published ones, with the binaries its
/// own directory holds in place of the published binary of the same
/// architecture, and the releases only the directory holds. A node reads
/// the directory first, so its hashes are the ones that match.
pub fn offered(mut published: Vec<Release>, held: Vec<Release>) -> Vec<Release> {
    for local in held {
        let Some(release) = published
            .iter_mut()
            .find(|r| r.version.id == local.version.id)
        else {
            published.push(local);
            continue;
        };
        for binary in local.binaries {
            release
                .binaries
                .retain(|b| b.architecture != binary.architecture);
            release.binaries.push(binary);
        }
    }
    published.sort_by_key(|r| std::cmp::Reverse(r.version.time));
    published
}

impl Published {
    fn release(self) -> Result<Release> {
        let binaries = binaries(&self.tag_name, |name| {
            let digest = self
                .assets
                .iter()
                .find(|a| a.name == name)?
                .digest
                .as_ref()?;
            let mut sum = [0; 32];
            hex::decode_to_slice(digest.strip_prefix("sha256:")?, &mut sum).ok()?;
            Some(sum)
        });
        let label = self
            .name
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.tag_name.clone());
        Ok(Release {
            version: Version {
                id: self.tag_name,
                label,
                author: self.author.login,
                time: millis(&self.published_at)?,
            },
            binaries,
        })
    }
}

impl Remote {
    pub async fn releases(&self, tag: &str) -> Result<Vec<Release>> {
        let mut url = path(self.github.clone(), &["jptrs93", "opsagent", "releases"])?;
        let releases: Vec<Published> = if tag.is_empty() {
            url.set_query(Some("per_page=50"));
            self.get(url, None).await?
        } else {
            vec![self.get(path(url, &["tags", tag])?, None).await?]
        };
        releases
            .into_iter()
            .map(Published::release)
            .filter(|r| !matches!(r,Ok(r) if r.binaries.is_empty()))
            .collect()
    }

    pub async fn inspect(&self, check: &git::Check, token: Option<&[u8]>) -> Result<git::Findings> {
        let Some((owner, name)) = repository(&check.url) else {
            return Ok(git::inspect(check, None));
        };
        let repo = path(self.github.clone(), &[owner, name])?;
        let info = match self.get::<Repo>(repo.clone(), token).await {
            Err(Error::Missing) => return Ok(git::inspect(check, None)),
            other => other?,
        };
        let branch = check.branch.as_ref().unwrap_or(&info.default_branch);
        let mut findings = git::Findings {
            selected_branch: Some(branch.clone()),
            ..Default::default()
        };
        findings.record("url", true, "");
        if check.list_branches {
            let mut names = vec![];
            for page in 1..=10 {
                let mut url = path(repo.clone(), &["branches"])?;
                url.set_query(Some(&format!("per_page=100&page={page}")));
                let batch: Vec<Branch> = self.get(url, token).await?;
                let count = batch.len();
                names.extend(batch.into_iter().map(|b| b.name));
                if count < 100 {
                    break;
                }
                if page == 10 {
                    return Err(Error::Unavailable);
                }
            }
            findings.branches = Some(names);
        }
        // Resolve the branch as a branch before passing its SHA to the commits API.
        #[derive(Deserialize)]
        struct Head {
            commit: Tip,
        }
        #[derive(Deserialize)]
        struct Tip {
            sha: String,
        }
        let tip = match self
            .get::<Head>(path(repo.clone(), &["branches", branch])?, token)
            .await
        {
            Err(Error::Missing) => {
                findings.record("branch", false, "Branch unavailable");
                return Ok(findings);
            }
            other => other?.commit.sha,
        };
        findings.record("branch", true, "");
        if check.list_commits {
            let mut url = path(repo.clone(), &["commits"])?;
            url.query_pairs_mut()
                .append_pair("sha", &tip)
                .append_pair("per_page", "25");
            let commits: Vec<Revision> = self.get(url, token).await?;
            findings.versions = Some(
                commits
                    .into_iter()
                    .map(|r| {
                        Ok(Version {
                            id: r.sha,
                            label: r.commit.message.lines().next().unwrap_or("").into(),
                            author: r.commit.author.name,
                            time: millis(&r.commit.author.date)?,
                        })
                    })
                    .collect::<Result<_>>()?,
            );
        }
        let revision = check.commit.as_ref().unwrap_or(&tip);
        if check.commit.is_some() {
            let mut found = revision == &tip
                || findings
                    .versions
                    .as_ref()
                    .is_some_and(|v| v.iter().any(|c| c.id == *revision));
            if !found && revision.len() == 40 && revision.bytes().all(|b| b.is_ascii_hexdigit()) {
                #[derive(Deserialize)]
                struct Comparison {
                    status: String,
                }
                let url = path(repo.clone(), &["compare", &format!("{revision}...{tip}")])?;
                match self.get::<Comparison>(url, token).await {
                    Ok(c) => found = matches!(c.status.as_str(), "identical" | "ahead"),
                    Err(Error::Missing) => {}
                    Err(e) => return Err(e),
                }
            }
            findings.record("commit", found, "Commit unavailable on selected branch");
            if !found {
                return Ok(findings);
            }
        }
        if let Some(file) = &check.flake_path {
            let mut url = path(
                path(repo, &["contents"])?,
                &file.split('/').collect::<Vec<_>>(),
            )?;
            url.query_pairs_mut().append_pair("ref", revision);
            let found = match self.get::<serde_json::Value>(url, token).await {
                Ok(v) => serde_json::from_value::<File>(v).is_ok_and(|f| f.r#type == "file"),
                Err(Error::Missing) => false,
                Err(e) => return Err(e),
            };
            findings.record("flake_path", found, "Flake unavailable at selected commit")
        }
        Ok(findings)
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        thread,
    };

    fn server(
        expected: Vec<(&'static str, &'static str, bool)>,
    ) -> (Remote, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Remote::fixture(&format!("http://{}/repos/", listener.local_addr().unwrap()));
        let worker = thread::spawn(move || {
            for (path, body, bearer) in expected {
                let (mut stream, _) = listener.accept().unwrap();
                let headers = BufReader::new(&stream)
                    .lines()
                    .map(std::io::Result::unwrap)
                    .take_while(|s| !s.is_empty())
                    .collect::<Vec<_>>();
                assert_eq!(headers[0], format!("GET /repos/{path} HTTP/1.1"));
                assert_eq!(
                    headers
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case("authorization: Bearer tenant-only")),
                    bearer
                );
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        (client, worker)
    }

    #[tokio::test]
    async fn github_uses_the_branch_tip_for_history_and_the_selected_revision_for_files() {
        let (client, worker) = server(vec![
            ("org/repo", r#"{"default_branch":"main"}"#, true),
            (
                "org/repo/branches?per_page=100&page=1",
                r#"[{"name":"main"}]"#,
                true,
            ),
            (
                "org/repo/branches/main",
                r#"{"commit":{"sha":"head"}}"#,
                true,
            ),
            (
                "org/repo/commits?sha=head&per_page=25",
                r#"[{"sha":"older","commit":{"message":"change\nbody","author":{"name":"dev","date":"2026-01-01T00:00:00Z"}}}]"#,
                true,
            ),
            (
                "org/repo/contents/sub/flake.nix?ref=older",
                r#"{"type":"file"}"#,
                true,
            ),
            (
                "jptrs93/opsagent/releases/tags/v1",
                r#"{"tag_name":"v1","name":null,"published_at":"2026-01-01T00:00:00Z","author":{"login":"team"},"assets":[{"name":"opendeploy-node-v1-linux-arm64","digest":"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},{"name":"opendeploy-reconciler-v1-linux-arm64","digest":"sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"}]}"#,
                false,
            ),
        ]);
        let request = git::Check {
            url: "https://github.com/org/repo.git".into(),
            list_branches: true,
            list_commits: true,
            commit: Some("older".into()),
            flake_path: Some("sub/flake.nix".into()),
            ..Default::default()
        };
        let result = client
            .inspect(&request, Some(b"tenant-only"))
            .await
            .unwrap();
        assert!(result.checks.iter().all(|c| c.ok));
        assert_eq!(result.versions.unwrap()[0].label, "change");
        assert_eq!(result.branches.unwrap(), ["main"]);
        let releases = client.releases("v1").await.unwrap();
        assert_eq!(releases[0].binaries[0].sha256, [0xaa; 32]);
        assert_eq!(releases[0].binaries[0].reconciler_sha256, [0xbb; 32]);
        worker.join().unwrap();
    }
    #[test]
    fn a_held_binary_replaces_the_published_one_of_its_architecture() {
        use datamodel::entities::core::CpuArchitecture::{Amd64, Arm64};
        let release = |id: &str, time, binaries: &[(_, u8)]| Release {
            version: Version {
                id: id.into(),
                label: id.into(),
                author: "a".into(),
                time,
            },
            binaries: binaries
                .iter()
                .map(|&(architecture, sum)| Binary {
                    architecture,
                    sha256: [sum; 32],
                    reconciler_sha256: [sum; 32],
                })
                .collect(),
        };
        let offered = offered(
            vec![
                release("v2", 20, &[(Amd64, 1), (Arm64, 1)]),
                release("v1", 10, &[(Amd64, 1)]),
            ],
            vec![
                release("v2", 5, &[(Arm64, 9)]),
                release("dev", 30, &[(Arm64, 9)]),
            ],
        );
        let ids: Vec<_> = offered.iter().map(|r| r.version.id.as_str()).collect();
        assert_eq!(ids, ["dev", "v2", "v1"]);
        assert_eq!(offered[1].version.time, 20);
        let sums: Vec<_> = offered[1]
            .binaries
            .iter()
            .map(|b| (b.architecture, b.sha256[0]))
            .collect();
        assert_eq!(sums, [(Amd64, 1), (Arm64, 9)]);
    }
}
