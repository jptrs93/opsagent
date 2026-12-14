//! Sign each request for the bucket selected by the engine.
//! Never forward a signed URL to a redirect target or an error reply.
use crate::{
    Credential,
    archive::{Destination, Object, Target},
};
use futures_util::TryStreamExt;
use reqwest::{Client, Response};
use rusty_s3::{Bucket as S3, Credentials, S3Action, UrlStyle};
use std::{io, time::Duration};
use tokio_util::io::{ReaderStream, StreamReader};

#[derive(Debug)]
pub struct Bucket {
    pub endpoint: String,
    pub region: String,
    pub name: String,
    pub prefix: String,
    pub access_key: String,
    pub secret: Credential,
}

const VALIDITY: Duration = Duration::from_secs(300);

pub(super) fn client() -> io::Result<Client> {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(3600))
        .build()
        .map_err(|_| io::Error::other("asset HTTP client"))
}

fn success(result: reqwest::Result<Response>) -> io::Result<Response> {
    result
        .ok()
        .filter(|r| r.status().is_success())
        .ok_or(io::Error::other("asset bucket request failed"))
}

impl Bucket {
    fn target(&self, key: &str) -> io::Result<(S3, Credentials, String)> {
        let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
        let region = if self.region.is_empty() {
            "us-east-1"
        } else {
            &self.region
        };
        let endpoint = if self.endpoint.is_empty() {
            format!("https://s3.{region}.amazonaws.com")
        } else {
            self.endpoint.clone()
        };
        if self.name.is_empty() || self.access_key.is_empty() || self.secret.0.is_empty() {
            return Err(invalid());
        }
        let bucket = S3::new(
            endpoint.parse().map_err(|_| invalid())?,
            UrlStyle::Path,
            self.name.clone(),
            region.to_owned(),
        )
        .map_err(|_| invalid())?;
        let credentials = Credentials::new(
            &self.access_key,
            std::str::from_utf8(&self.secret.0).map_err(|_| invalid())?,
        );
        let prefix = self.prefix.trim_matches('/');
        let path = if prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{prefix}/{key}")
        };
        Ok((bucket, credentials, path))
    }

    fn signed_put(&self, key: &str, sha256: &[u8; 32], size: u64) -> io::Result<Destination> {
        let (bucket, credentials, path) = self.target(key)?;
        let headers = std::collections::BTreeMap::from([
            ("content-length".to_owned(), size.to_string()),
            ("if-none-match".to_owned(), "*".to_owned()),
            (
                "x-amz-checksum-sha256".to_owned(),
                openssl::base64::encode_block(sha256),
            ),
        ]);
        let mut put = bucket.put_object(Some(&credentials), &path);
        for (name, value) in &headers {
            put.headers_mut().insert(name.as_str(), value.as_str());
        }
        let url = put.sign(VALIDITY).to_string();
        Ok(Destination { url, headers })
    }

    pub(super) async fn put(
        &self,
        client: &Client,
        key: &str,
        sha256: &[u8; 32],
        size: u64,
        data: tokio::fs::File,
    ) -> io::Result<()> {
        let destination = self.signed_put(key, sha256, size)?;
        let mut request = client.put(destination.url);
        for (name, value) in destination.headers {
            request = request.header(name, value);
        }
        let body = reqwest::Body::wrap_stream(ReaderStream::with_capacity(data, super::CHUNK));
        success(request.body(body).send().await)?;
        Ok(())
    }

    pub(super) async fn get(&self, client: &Client, key: &str) -> io::Result<Box<super::Reader>> {
        let (bucket, credentials, path) = self.target(key)?;
        let url = bucket.get_object(Some(&credentials), &path).sign(VALIDITY);
        let response = success(client.get(url).send().await)?;
        let stream = response
            .bytes_stream()
            .map_err(|_| io::Error::other("asset bucket read failed"));
        Ok(Box::new(StreamReader::new(stream)))
    }
}

/// Direct single-part uploads by members. A HEAD with checksum mode
/// enabled confirms the exact bytes before the primary registers them.
#[derive(Debug)]
pub struct ArchiveBucket {
    bucket: Bucket,
    http: Client,
}

impl ArchiveBucket {
    pub fn new(bucket: Bucket) -> io::Result<Self> {
        Ok(Self {
            bucket,
            http: client()?,
        })
    }
}

#[async_trait::async_trait]
impl Target for ArchiveBucket {
    async fn head(&self, key: &str) -> io::Result<Option<Object>> {
        let (bucket, credentials, path) = self.bucket.target(key)?;
        let mut head = bucket.head_object(Some(&credentials), &path);
        head.headers_mut().insert("x-amz-checksum-mode", "ENABLED");
        let response = self
            .http
            .head(head.sign(VALIDITY))
            .header("x-amz-checksum-mode", "ENABLED")
            .timeout(Duration::from_secs(30))
            .send()
            .await;
        if matches!(&response, Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND) {
            return Ok(None);
        }
        let response = success(response)?;
        let headers = response.headers();
        let size = headers
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        let sha256 = headers
            .get("x-amz-checksum-sha256")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| openssl::base64::decode_block(s).ok())
            .and_then(|v| v.try_into().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        Ok(Some(Object { size, sha256 }))
    }

    fn presign_put(&self, key: &str, expected: &Object) -> io::Result<Destination> {
        self.bucket.signed_put(key, &expected.sha256, expected.size)
    }
}

// Physical log backups use the same signing and conditional write rules as
// archive objects. The service supplies keys under one physical log prefix.
#[async_trait::async_trait]
impl backup::Store for ArchiveBucket {
    async fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        use rusty_s3::actions::ListObjectsV2;
        let (bucket, credentials, path) = self.bucket.target(prefix)?;
        let mut keys = vec![];
        let mut token = None;
        loop {
            let mut action = bucket.list_objects_v2(Some(&credentials));
            action.with_prefix(path.as_str());
            if let Some(t) = token {
                action.with_continuation_token(t);
            }
            let response = success(self.http.get(action.sign(VALIDITY)).send().await)?;
            let body = response
                .text()
                .await
                .map_err(|_| io::Error::other("backup listing failed"))?;
            let page = ListObjectsV2::parse_response(&body)
                .map_err(|_| io::Error::other("invalid S3 listing"))?;
            for object in page.contents {
                let name = object
                    .key
                    .strip_prefix(&path)
                    .ok_or(io::ErrorKind::InvalidData)?;
                if !name.is_empty() {
                    keys.push(format!("{prefix}{name}"));
                }
            }
            token = page.next_continuation_token;
            if token.is_none() {
                return Ok(keys);
            }
        }
    }

    async fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        use tokio::io::AsyncReadExt;
        let mut bytes = vec![];
        self.bucket
            .get(&self.http, key)
            .await?
            .read_to_end(&mut bytes)
            .await?;
        Ok(bytes)
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        use sha2::{Digest, Sha256};
        let size = bytes.len() as u64;
        let (sha256, bytes) = tokio::task::spawn_blocking(move || {
            let digest: [u8; 32] = Sha256::digest(&bytes).into();
            (digest, bytes)
        })
        .await?;
        let destination = self.bucket.signed_put(key, &sha256, size)?;
        let mut request = self.http.put(destination.url);
        for (name, value) in destination.headers {
            request = request.header(name, value);
        }
        let result = request.body(bytes).send().await;
        // An earlier successful PUT may have lost its reply.
        if matches!(&result, Ok(r) if r.status()==reqwest::StatusCode::PRECONDITION_FAILED) {
            if let Some(found) = self.head(key).await?
                && found.size == size
                && found.sha256 == sha256
            {
                return Ok(());
            }
            return Err(io::Error::other("conflicting backup object"));
        }
        success(result)?;
        Ok(())
    }

    async fn delete(&self, key: &str) -> io::Result<()> {
        let (bucket, credentials, path) = self.bucket.target(key)?;
        let url = bucket
            .delete_object(Some(&credentials), &path)
            .sign(VALIDITY);
        success(self.http.delete(url).send().await)?;
        Ok(())
    }
}
