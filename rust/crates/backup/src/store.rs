use async_trait::async_trait;
use std::{
    fmt::Debug,
    io::{self, Write},
    path::PathBuf,
};
use tokio::{fs, task};

/// Keys are relative to the configured destination. Writes are immutable.
/// Repeating a write of the same bytes and deleting a missing key succeed.
#[async_trait]
pub trait Store: Send + Sync + Debug {
    async fn list(&self, prefix: &str) -> io::Result<Vec<String>>;
    async fn get(&self, key: &str) -> io::Result<Vec<u8>>;
    async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()>;
    async fn delete(&self, key: &str) -> io::Result<()>;
}

/// A filesystem destination with the same object layout as S3.
#[derive(Debug)]
pub struct Directory(pub PathBuf);

#[async_trait]
impl Store for Directory {
    async fn list(&self, prefix: &str) -> io::Result<Vec<String>> {
        let mut entries = match fs::read_dir(self.0.join(prefix)).await {
            Ok(v) => v,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e),
        };
        let mut keys = vec![];
        while let Some(entry) = entries.next_entry().await? {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with('.') {
                keys.push(format!("{prefix}{name}"));
            }
        }
        Ok(keys)
    }

    async fn get(&self, key: &str) -> io::Result<Vec<u8>> {
        fs::read(self.0.join(key)).await
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) -> io::Result<()> {
        let path = self.0.join(key);
        task::spawn_blocking(move || {
            use std::fs;
            let dir = path.parent().unwrap();
            fs::create_dir_all(dir)?;
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            temp.write_all(&bytes)?;
            temp.as_file().sync_all()?;
            match temp.persist_noclobber(&path) {
                Ok(_) => (),
                Err(e)
                    if e.error.kind() == io::ErrorKind::AlreadyExists
                        && fs::read(&path)? == bytes => {}
                Err(e) => return Err(e.error),
            }
            fs::File::open(dir)?.sync_all()
        })
        .await?
    }

    async fn delete(&self, key: &str) -> io::Result<()> {
        match fs::remove_file(self.0.join(key)).await {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
