//! Public pull access only. Registry and token service origins are fixed.
use crate::{
    git::{Findings, Version},
    remote::{Error, Remote, Result, path},
};
use reqwest::Url;
use serde::Deserialize;

#[derive(Debug)]
pub struct Check {
    pub image: String,
    pub list_tags: bool,
}

#[derive(Deserialize)]
struct Bearer {
    token: String,
}
#[derive(Deserialize)]
struct Tags {
    tags: Option<Vec<String>>,
}

fn repository(input: &str) -> Result<(&str, String, Option<&str>)> {
    let (registry, repo) = match input.split_once('/') {
        Some(("ghcr.io", path)) => ("ghcr.io", path),
        Some(("docker.io" | "registry-1.docker.io", path)) => ("registry-1.docker.io", path),
        Some((host, _)) if host.contains('.') || host.contains(':') => return Err(Error::Invalid),
        _ => ("registry-1.docker.io", input),
    };
    let (repo, tag) = match repo.rsplit_once(':') {
        Some((r, t)) => (r, Some(t)),
        None => (repo, None),
    };
    if repo.split('/').any(|s| {
        matches!(s, "" | "." | "..")
            || !s.bytes().all(|b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.' | b'_')
            })
    }) {
        return Err(Error::Invalid);
    }
    let name = if registry == "registry-1.docker.io" && !repo.contains('/') {
        format!("library/{repo}")
    } else {
        repo.to_owned()
    };
    Ok((registry, name, tag))
}

impl Remote {
    pub async fn image(&self, check: &Check) -> Result<Findings> {
        let mut findings = Findings::default();
        let Ok((host, name, tag)) = repository(&check.image) else {
            findings.record("image", false, "Invalid or unsupported image");
            return Ok(findings);
        };
        let (auth, service) = if host == "ghcr.io" {
            ("https://ghcr.io/token", "ghcr.io")
        } else {
            ("https://auth.docker.io/token", "registry.docker.io")
        };
        let mut url = Url::parse(auth).unwrap();
        url.query_pairs_mut()
            .append_pair("service", service)
            .append_pair("scope", &format!("repository:{name}:pull"));
        let response = async {
            let token: Bearer = self.get(url, None).await?;
            let base = Url::parse(&format!("https://{host}/v2/")).unwrap();
            let mut url = path(
                path(base, &name.split('/').collect::<Vec<_>>())?,
                &["tags", "list"],
            )?;
            url.set_query(Some("n=1000"));
            self.get::<Tags>(url, Some(token.token.as_bytes())).await
        }
        .await;
        let tags = match response {
            Ok(list) => list.tags.unwrap_or_default(),
            Err(Error::Missing) => {
                findings.record("image", false, "Image unavailable");
                return Ok(findings);
            }
            Err(e) => return Err(e),
        };
        findings.record("image", true, "");
        if let Some(tag) = tag {
            findings.record("tag", tags.iter().any(|s| s == tag), "Tag unavailable");
        }
        if check.list_tags {
            findings.versions = Some(
                tags.into_iter()
                    .map(|id| Version {
                        label: id.clone(),
                        id,
                        author: String::new(),
                        time: 0,
                    })
                    .collect(),
            );
        }
        Ok(findings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_fixed_public_registries() {
        assert_eq!(
            repository("alpine:latest").unwrap(),
            (
                "registry-1.docker.io",
                "library/alpine".into(),
                Some("latest")
            )
        );
        assert_eq!(repository("ghcr.io/me/image").unwrap().1, "me/image");
        for input in [
            "external.example/name",
            "https://example.org/path",
            "ghcr.io/../repo",
            "local:123/a",
            "ghcr.io/a%2fb",
        ] {
            assert!(repository(input).is_err());
        }
    }
}
