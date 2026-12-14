//! A bounded async client shared by source lookups. Credentials are never
//! forwarded via redirects. Only provider modules construct request URLs.
use reqwest::{Client, StatusCode, Url};
use serde::de::DeserializeOwned;
use std::time::Duration;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    Missing,
    RateLimited,
    Unavailable,
}
pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Remote {
    client: Client,
    pub(crate) github: Url,
}

impl Remote {
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .https_only(true)
            .user_agent("OpenDeploy")
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|_| Error::Unavailable)?;
        Ok(Self {
            client,
            github: Url::parse("https://api.github.com/repos/").unwrap(),
        })
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        url: Url,
        token: Option<&[u8]>,
    ) -> Result<T> {
        let mut request = self.client.get(url);
        if let Some(t) = token {
            request = request.bearer_auth(std::str::from_utf8(t).map_err(|_| Error::Invalid)?);
        }
        let mut response = request.send().await.map_err(|_| Error::Unavailable)?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED => return Err(Error::Missing),
            StatusCode::TOO_MANY_REQUESTS | StatusCode::FORBIDDEN => {
                return Err(Error::RateLimited);
            }
            _ => return Err(Error::Unavailable),
        }
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Unavailable)? {
            if data.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(Error::Unavailable);
            }
            data.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&data).map_err(|_| Error::Unavailable)
    }
}

pub(crate) fn millis(date: &str) -> Result<i64> {
    OffsetDateTime::parse(date, &Rfc3339)
        .map(|t| (t.unix_timestamp_nanos() / 1_000_000) as i64)
        .map_err(|_| Error::Unavailable)
}

pub(crate) fn path(mut url: Url, parts: &[&str]) -> Result<Url> {
    let mut segments = url.path_segments_mut().unwrap();
    segments.pop_if_empty();
    for &part in parts {
        if matches!(part, "" | "." | "..") {
            return Err(Error::Invalid);
        }
        segments.push(part);
    }
    drop(segments);
    Ok(url)
}

#[cfg(test)]
impl Remote {
    pub(crate) fn fixture(url: &str) -> Self {
        Self {
            client: Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            github: Url::parse(url).unwrap(),
        }
    }
}
