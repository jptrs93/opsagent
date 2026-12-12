use std::fs::{File, OpenOptions};
use std::io;
use std::num::NonZeroU32;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSize(NonZeroU32);

impl PageSize {
    pub fn new(bytes: u32) -> Option<Self> {
        NonZeroU32::new(bytes).map(Self)
    }

    pub fn bytes(self) -> u32 {
        self.0.get()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    A,
    B,
}

impl Slot {
    pub fn page(self) -> u32 {
        match self {
            Slot::A => 0,
            Slot::B => 1,
        }
    }

    pub fn other(self) -> Slot {
        match self {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }
}

#[derive(Debug)]
pub struct PageFile {
    pub file: Arc<File>,
    pub page_size: PageSize,
    pub page_count: u32,
}

impl PageFile {
    pub fn open(path: &Path, page_size: PageSize) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let length = file.metadata()?.len();
        let size = u64::from(page_size.bytes());
        let page_count = length / size;
        if !length.is_multiple_of(size)
            || !(2..=u64::from(crate::buffer::SLOT)).contains(&page_count)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid state file length",
            ));
        }
        Ok(Self {
            file: Arc::new(file),
            page_size,
            page_count: page_count as u32,
        })
    }

    pub(crate) fn read_into(&self, page: u32, bytes: &mut [u8]) -> io::Result<()> {
        self.file.read_exact_at(bytes, offset(self.page_size, page))
    }

    pub fn read_page(&self, page: u32) -> io::Result<Vec<u8>> {
        read_at_page(
            &self.file,
            self.page_size,
            page,
            self.page_size.bytes() as usize,
        )
    }
}

pub(crate) fn read_at_page(
    file: &File,
    page_size: PageSize,
    page: u32,
    byte_length: usize,
) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; byte_length];
    file.read_exact_at(&mut bytes, offset(page_size, page))?;
    Ok(bytes)
}

pub(crate) fn write_at_page(
    file: &File,
    page_size: PageSize,
    page: u32,
    bytes: &[u8],
) -> io::Result<()> {
    file.write_all_at(bytes, offset(page_size, page))
}

fn offset(page_size: PageSize, page: u32) -> u64 {
    u64::from(page) * u64::from(page_size.bytes())
}

#[cfg(test)]
pub(crate) fn test_file(bytes: &[u8]) -> Arc<File> {
    static FILES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let number = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("matstate-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes).expect("the file written");
    let file = OpenOptions::new().read(true).write(true).open(&path);
    let file = file.expect("the file opened");
    std::fs::remove_file(&path).expect("the file removed");
    Arc::new(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_are_read_and_written_from_the_start_of_a_page() {
        let page_size = PageSize::new(4).expect("a page size");
        let file = test_file(b"aaaabbbbccccdddd");
        let read = |page, byte_length| read_at_page(&file, page_size, page, byte_length);
        assert_eq!(read(1, 6).expect("read"), b"bbbbcc");
        write_at_page(&file, page_size, 2, b"xxxxxy").expect("written");
        assert_eq!(read(0, 16).expect("read"), b"aaaabbbbxxxxxydd");
    }
}
