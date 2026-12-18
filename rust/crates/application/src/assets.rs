//! The engine owns content records. The shared HTTP client carries no
//! tenant credentials. Each request is signed for its pinned destination.
use async_trait::async_trait;
use datamodel::entities::core::AssetContent;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fmt::Debug,
    io,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};
use tokio::{
    fs::{self, File},
    io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::Semaphore,
};
mod s3;
pub use s3::{ArchiveBucket, Bucket};
type Tenant = [u8; 32];
type Reader = dyn AsyncRead + Send + Unpin;
const CHUNK: usize = 64 * 1024;

#[derive(Debug)]
pub struct Stored {
    pub storage_key: String,
    pub sha256: [u8; 32],
    pub size_bytes: u64,
}

#[async_trait]
pub trait Store: Send + Sync + Debug {
    async fn put_stream(&self, tenant: Tenant, key: &str, data: &mut Reader) -> io::Result<()>;
    async fn reader(&self, tenant: Tenant, key: &str) -> io::Result<Box<Reader>>;
}

type Content = HashMap<(Tenant, String), Arc<[u8]>>;
/// Small in-memory store for tests. Configure Directory on a persistent host.
#[derive(Debug, Default)]
pub struct Memory(Mutex<Content>);

#[async_trait]
impl Store for Memory {
    async fn put_stream(&self, tenant: Tenant, key: &str, source: &mut Reader) -> io::Result<()> {
        const MAX: usize = 16 * 1024 * 1024;
        let mut data = Vec::new();
        source.take(MAX as u64 + 1).read_to_end(&mut data).await?;
        if data.len() > MAX {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let data = Arc::<[u8]>::from(data);
        let mut map = self.0.lock().unwrap();
        let std::collections::hash_map::Entry::Vacant(slot) = map.entry((tenant, key.to_owned()))
        else {
            return Err(io::ErrorKind::AlreadyExists.into());
        };
        slot.insert(data);
        Ok(())
    }
    async fn reader(&self, tenant: Tenant, key: &str) -> io::Result<Box<Reader>> {
        let object = self
            .0
            .lock()
            .unwrap()
            .get(&(tenant, key.to_owned()))
            .cloned()
            .ok_or(io::ErrorKind::NotFound)?;
        Ok(Box::new(io::Cursor::new(object)))
    }
}

/// Host-selected directory. The host provisions the root at startup.
#[derive(Debug)]
pub struct Directory(pub std::path::PathBuf);

fn local_key(key: &str) -> io::Result<()> {
    if key.len() != 64 || !key.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(())
}

// The Go primary kept the object of a content at its storage key alone,
// and a content migrated from it keeps that key, which is no key of ours.
fn object_key(tenant: Tenant, key: &str) -> String {
    if local_key(key).is_ok() {
        format!("{}/{key}", hex::encode(tenant))
    } else {
        key.to_owned()
    }
}

#[async_trait]
impl Store for Directory {
    async fn put_stream(&self, tenant: Tenant, key: &str, data: &mut Reader) -> io::Result<()> {
        local_key(key)?;
        let dir = self.0.join(hex::encode(tenant));
        fs::create_dir_all(&dir).await?;
        File::open(&self.0).await?.sync_all().await?;
        // Only a committed content record makes this key readable.
        let mut file = File::create_new(dir.join(key)).await?;
        let mut buf = vec![0; CHUNK];
        loop {
            let n = data.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        File::open(dir).await?.sync_all().await
    }

    async fn reader(&self, tenant: Tenant, key: &str) -> io::Result<Box<Reader>> {
        local_key(key)?;
        Ok(Box::new(
            File::open(self.0.join(hex::encode(tenant)).join(key)).await?,
        ))
    }
}

pub async fn temporary_file() -> io::Result<File> {
    let file = tokio::task::spawn_blocking(tempfile::tempfile).await??;
    Ok(File::from_std(file))
}

#[derive(Debug)]
pub struct Storage {
    local: Arc<dyn Store>,
    http: reqwest::Client,
    slots: Arc<Semaphore>,
}

impl Storage {
    pub fn new(local: Arc<dyn Store>, limit: NonZeroUsize) -> io::Result<Self> {
        Ok(Self {
            local,
            http: s3::client()?,
            slots: Arc::new(Semaphore::new(limit.get())),
        })
    }

    /// Reserve before the HTTP adapter accepts a body or creates a spool.
    pub fn reserve(&self) -> io::Result<tokio::sync::OwnedSemaphorePermit> {
        self.slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| io::ErrorKind::WouldBlock.into())
    }

    /// Store a completed spool. The bucket signature includes the whole-file digest.
    pub async fn store_file(
        &self,
        tenant: Tenant,
        mut file: File,
        sha256: [u8; 32],
        bucket: Option<&Bucket>,
        keep_local: bool,
    ) -> io::Result<Stored> {
        let size_bytes = file.metadata().await?.len();
        let random =
            crate::Credential::generate().map_err(|_| io::Error::other("asset key generation"))?;
        let storage_key = hex::encode(&random.0);
        if keep_local || bucket.is_none() {
            file.rewind().await?;
            self.local
                .put_stream(tenant, &storage_key, &mut file)
                .await?;
        }
        if let Some(bucket) = bucket {
            file.rewind().await?;
            let key = object_key(tenant, &storage_key);
            bucket
                .put(&self.http, &key, &sha256, size_bytes, file)
                .await?;
        }
        Ok(Stored {
            storage_key,
            sha256,
            size_bytes,
        })
    }

    /// A missing or corrupt local copy can fall back to its pinned S3 destination.
    pub async fn verified_file(
        &self,
        tenant: Tenant,
        content: &AssetContent,
        bucket: Option<&Bucket>,
    ) -> io::Result<File> {
        let key = &content.redacted.storage_key.0;
        {
            let local = async {
                let reader = self.local.reader(tenant, key).await?;
                verify(reader, content).await
            }
            .await;
            if local.is_ok() || bucket.is_none() {
                return local;
            }
        }
        let key = object_key(tenant, key);
        let reader = bucket
            .ok_or(io::ErrorKind::NotFound)?
            .get(&self.http, &key)
            .await?;
        verify(reader, content).await
    }
}

async fn verify(mut source: Box<Reader>, content: &AssetContent) -> io::Result<File> {
    let mut file = temporary_file().await?;
    let mut digest = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0; CHUNK];
    loop {
        let n = source.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > content.unredacted.size_bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
        digest.update(&buf[..n]);
        file.write_all(&buf[..n]).await?;
    }
    if size != content.unredacted.size_bytes || digest.finalize()[..] != content.unredacted.sha256 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.flush().await?;
    file.rewind().await?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use datamodel::entities::core::{
        AssetArchive, AssetContentState, Attached, NonEmptyString, PositiveU32,
    };
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
    };

    fn storage() -> Storage {
        Storage::new(Arc::new(Memory::default()), 2.try_into().unwrap()).unwrap()
    }

    async fn upload(
        storage: &Storage,
        tenant: Tenant,
        bytes: &[u8],
        bucket: Option<&Bucket>,
        local: bool,
    ) -> io::Result<Stored> {
        let mut file = temporary_file().await?;
        file.write_all(bytes).await?;
        file.flush().await?;
        storage
            .store_file(tenant, file, Sha256::digest(bytes).into(), bucket, local)
            .await
    }
    async fn download(
        storage: &Storage,
        tenant: Tenant,
        content: &AssetContent,
        bucket: Option<&Bucket>,
    ) -> io::Result<Vec<u8>> {
        let mut file = storage.verified_file(tenant, content, bucket).await?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).await?;
        Ok(bytes)
    }

    #[tokio::test]
    async fn identical_uploads_create_distinct_immutable_objects() -> io::Result<()> {
        let store = storage();
        let first = upload(&store, [1; 32], &[], None, true).await?;
        let second = upload(&store, [1; 32], &[], None, true).await?;
        assert_eq!(first.sha256, second.sha256);
        assert_ne!(first.storage_key, second.storage_key);
        assert!(
            store
                .local
                .put_stream([1; 32], &first.storage_key, &mut &[1u8][..])
                .await
                .is_err()
        );
        for key in [&first.storage_key, &second.storage_key] {
            let mut file = store.local.reader([1; 32], key).await?;
            assert_eq!(file.read(&mut [0]).await?, 0);
        }
        Ok(())
    }

    fn test_bucket(listener: &TcpListener) -> Bucket {
        Bucket {
            endpoint: format!("http://{}", listener.local_addr().unwrap()),
            region: "test".into(),
            name: "objects".into(),
            prefix: "/assets/".into(),
            access_key: "testkey".into(),
            secret: crate::Credential(b"test-secret".to_vec()),
        }
    }

    #[tokio::test]
    async fn backup_lists_pages_and_uses_conditional_checksummed_objects() -> io::Result<()> {
        use backup::Store as BackupStore;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let target = ArchiveBucket::new(test_bucket(&listener))?;
        let server = thread::spawn(move || -> io::Result<()> {
            for step in 0..=6 {
                let (mut stream, _) = listener.accept()?;
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line)?;
                assert!(line.contains("X-Amz-Signature="));
                let mut headers = String::new();
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h)?;
                    if h == "\r\n" || h.is_empty() {
                        break;
                    }
                    headers.push_str(&h.to_ascii_lowercase());
                }
                let mut status = "200 OK";
                let mut extra = String::new();
                let body = match step {
                    0 | 1 => {
                        assert!(line.starts_with("GET /objects"));
                        assert!(line.contains("prefix=assets%2Flog%2F"), "{line}");
                        let page = if step == 0 {
                            "<IsTruncated>true</IsTruncated><NextContinuationToken>more</NextContinuationToken>"
                        } else {
                            assert!(line.contains("continuation-token=more"));
                            "<IsTruncated>false</IsTruncated>"
                        };
                        format!(
                            r#"<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">{page}<Contents><Key>assets/log/{step}</Key><Size>4</Size></Contents></ListBucketResult>"#
                        )
                    }
                    2 | 3 => {
                        assert!(line.starts_with("PUT /objects/assets/log/0?"));
                        assert!(headers.contains("if-none-match: *"));
                        assert!(headers.contains("x-amz-checksum-sha256:"));
                        let mut bytes = [0; 4];
                        reader.read_exact(&mut bytes)?;
                        assert_eq!(&bytes, b"data");
                        if step == 3 {
                            status = "412 Precondition Failed";
                        }
                        String::new()
                    }
                    4 => {
                        assert!(line.starts_with("HEAD /objects/assets/log/0?"));
                        extra = format!(
                            "x-amz-checksum-sha256: {}\r\n",
                            openssl::base64::encode_block(&Sha256::digest(b"data"))
                        );
                        String::new()
                    }
                    5 => {
                        assert!(line.starts_with("GET /objects/assets/log/0?"));
                        "data".into()
                    }
                    _ => {
                        assert!(line.starts_with("DELETE /objects/assets/log/0?"));
                        String::new()
                    }
                };
                let len = if step == 4 { 4 } else { body.len() };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nConnection: close\r\n{extra}Content-Length: {len}\r\n\r\n{body}"
                )?;
            }
            Ok(())
        });
        assert_eq!(target.list("log/").await?, ["log/0", "log/1"]);
        for _ in 0..2 {
            target.put("log/0", b"data".to_vec()).await?;
        }
        assert_eq!(target.get("log/0").await?, b"data");
        target.delete("log/0").await?;
        server.join().unwrap()?;
        Ok(())
    }

    #[tokio::test]
    async fn archive_grants_bind_the_size_and_digest_and_confirm_via_head() -> io::Result<()> {
        use crate::archive::{Object, Target};
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let target = ArchiveBucket::new(test_bucket(&listener))?;
        let object = Object {
            size: 4,
            sha256: Sha256::digest(b"data").into(),
        };
        let checksum = openssl::base64::encode_block(&object.sha256);
        let grant = target.presign_put("tenant/node/hash", &object)?;
        assert_eq!(grant.headers["content-length"], "4");
        assert_eq!(grant.headers["x-amz-checksum-sha256"], checksum);
        assert_eq!(grant.headers["if-none-match"], "*");
        let url = reqwest::Url::parse(&grant.url).unwrap();
        let signed = url
            .query_pairs()
            .find(|(k, _)| k == "X-Amz-SignedHeaders")
            .unwrap()
            .1;
        for header in grant.headers.keys() {
            assert!(signed.split(';').any(|name| name == header));
        }
        let server = thread::spawn(move || -> io::Result<()> {
            for (status, include_checksum) in [
                ("404 Not Found", false),
                ("200 OK", true),
                ("403 Forbidden", false),
                ("200 OK", false),
            ] {
                let (mut stream, _) = listener.accept()?;
                let mut reader = BufReader::new(&stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers)?, 0);
                }
                assert!(headers.starts_with("HEAD /objects/assets/tenant/node/hash?"));
                assert!(headers.contains("x-amz-checksum-mode: ENABLED"));
                let digest = if include_checksum {
                    format!("x-amz-checksum-sha256: {checksum}\r\n")
                } else {
                    String::new()
                };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: 4\r\n{digest}Connection: close\r\n\r\n"
                )?;
            }
            Ok(())
        });
        let key = "tenant/node/hash";
        assert_eq!(target.head(key).await?, None);
        assert_eq!(target.head(key).await?, Some(object));
        let error = target.head(key).await.unwrap_err();
        assert!(!error.to_string().contains("Signature"));
        assert_eq!(
            target.head(key).await.unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        server.join().unwrap()
    }

    #[tokio::test]
    async fn signed_bucket_requests_use_private_keys_and_verified_bytes() -> io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let bucket = test_bucket(&listener);
        let payload = "X".repeat(CHUNK * 3 + 17);
        let expected = payload.clone();
        let tenant = [2; 32];
        let server = thread::spawn(move || -> io::Result<()> {
            let mut object = String::new();
            for turn in 0..4 {
                let (mut stream, _) = listener.accept()?;
                let mut reader = BufReader::new(&stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers)?, 0);
                }
                let (request, query) = headers.split_once('?').unwrap();
                assert!(query.contains("X-Amz-Signature="));
                assert!(query.contains("X-Amz-Credential=testkey"));
                assert!(!headers.contains("test-secret"));
                let (method, path) = request.split_once(' ').unwrap();
                assert!(path.starts_with(&format!("/objects/assets/{}/", hex::encode(tenant))));
                let body = if turn == 0 || turn == 3 {
                    assert_eq!(method, "PUT");
                    assert!(headers.contains("if-none-match: *"));
                    assert!(headers.contains(&format!("content-length: {}", expected.len())));
                    let mut data = vec![0; expected.len()];
                    reader.read_exact(&mut data)?;
                    assert_eq!(data, expected.as_bytes());
                    let digest = openssl::base64::encode_block(&Sha256::digest(data));
                    assert!(headers.contains(&format!("x-amz-checksum-sha256: {digest}")));
                    assert_ne!(object, path);
                    object = path.to_owned();
                    ""
                } else {
                    assert_eq!(method, "GET");
                    assert_eq!(path, object);
                    if turn == 1 { expected.as_str() } else { "oops" }
                };
                let status = if turn == 3 { "403 Forbidden" } else { "200 OK" };
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )?;
            }
            Ok(())
        });
        let local = storage();
        let saved = upload(&local, tenant, payload.as_bytes(), Some(&bucket), true).await?;
        let content = AssetContent::from(datamodel::entities::core::LogicalAssetContent {
            id: 1,
            storage_key: NonEmptyString(saved.storage_key),
            size_bytes: saved.size_bytes,
            sha256: saved.sha256,
            archive: Some(AssetArchive {
                settings_version: PositiveU32(1),
            }),
            state: AssetContentState::Attached(Attached {}),
        });
        assert_eq!(
            &*download(&local, tenant, &content, Some(&bucket)).await?,
            payload.as_bytes()
        );
        let fresh = storage();
        assert_eq!(
            &*download(&fresh, tenant, &content, Some(&bucket)).await?,
            payload.as_bytes()
        );
        assert_eq!(
            download(&fresh, tenant, &content, Some(&bucket))
                .await
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert!(
            upload(&fresh, tenant, payload.as_bytes(), Some(&bucket), false)
                .await
                .is_err()
        );
        server.join().unwrap()
    }

    #[tokio::test]
    async fn a_content_migrated_from_go_is_read_at_its_storage_key_alone() -> io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let bucket = test_bucket(&listener);
        let key = "0193b2a4-7c1e-7d3a-9f00-5a6b7c8d9e0f";
        let server = thread::spawn(move || -> io::Result<()> {
            let (mut stream, _) = listener.accept()?;
            let mut reader = BufReader::new(&stream);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut headers)?, 0);
            }
            let (request, _) = headers.split_once('?').unwrap();
            assert_eq!(request, format!("GET /objects/assets/{key}"));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello"
            )
        });
        let content = AssetContent::from(datamodel::entities::core::LogicalAssetContent {
            id: 1,
            storage_key: NonEmptyString(key.into()),
            size_bytes: 5,
            sha256: Sha256::digest(b"hello").into(),
            archive: Some(AssetArchive {
                settings_version: PositiveU32(1),
            }),
            state: AssetContentState::Attached(Attached {}),
        });
        let dir = tempfile::tempdir()?;
        let store = Storage::new(
            Arc::new(Directory(dir.path().into())),
            2.try_into().unwrap(),
        )?;
        assert_eq!(
            &*download(&store, [2; 32], &content, Some(&bucket)).await?,
            b"hello"
        );
        server.join().unwrap()
    }
}
