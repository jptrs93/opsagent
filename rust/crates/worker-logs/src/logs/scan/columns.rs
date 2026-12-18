//! Batch reads of the flat columns in a log archive.
use crate::error;
use ::parquet::{
    column::reader::ColumnReaderImpl,
    data_type::{ByteArrayType, DataType},
    file::{
        metadata::ParquetMetaData, properties::ReaderProperties, reader::RowGroupReader,
        serialized_reader::SerializedRowGroupReader,
    },
};
use std::{fs, io, path::Path, sync::Arc};

// Reuse the typed buffers across batches. The raw and string columns
// can be much larger than the keys, especially on long log lines.
pub(super) struct Column<T: DataType> {
    reader: ColumnReaderImpl<T>,
    values: Vec<T::T>,
}

impl<T: DataType> Column<T> {
    pub(super) fn open(group: &dyn RowGroupReader, name: &str) -> io::Result<Self> {
        let index = group
            .metadata()
            .columns()
            .iter()
            .position(|c| c.column_path().parts() == [name])
            .ok_or_else(|| io::Error::other(format!("missing log column {name}")))?;
        let reader = T::get_column_reader(group.get_column_reader(index).map_err(error)?)
            .ok_or_else(|| io::Error::other(format!("invalid log column {name}")))?;
        Ok(Self {
            reader,
            values: Vec::new(),
        })
    }

    pub(super) fn skip(&mut self, n: usize) -> io::Result<()> {
        if self.reader.skip_records(n).map_err(error)? != n {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(())
    }

    pub(super) fn read(&mut self, n: usize) -> io::Result<&[T::T]> {
        self.values.clear();
        self.reader
            .read_records(n, None, None, &mut self.values)
            .map_err(error)?;
        if self.values.len() != n {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(&self.values)
    }
}

// Optional strings are packed without nulls. Consume a value for each
// nonzero definition level, preserving the positions of missing strings.
#[derive(Default)]
pub(super) struct Text {
    column: Option<Column<ByteArrayType>>,
    levels: Vec<i16>,
    next: usize,
}

impl Text {
    pub(super) fn open(group: &dyn RowGroupReader, name: &str, needed: bool) -> io::Result<Self> {
        let column = needed.then(|| Column::open(group, name)).transpose()?;
        Ok(Self {
            column,
            ..Self::default()
        })
    }

    pub(super) fn skip(&mut self, n: usize) -> io::Result<()> {
        if let Some(col) = &mut self.column {
            col.skip(n)?;
        }
        Ok(())
    }

    pub(super) fn read(&mut self, n: usize) -> io::Result<()> {
        let Some(col) = &mut self.column else {
            return Ok(());
        };
        self.levels.clear();
        col.values.clear();
        self.next = 0;
        col.reader
            .read_records(n, Some(&mut self.levels), None, &mut col.values)
            .map_err(error)?;
        if self.levels.len() != n {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(())
    }

    pub(super) fn next(&mut self, i: usize) -> io::Result<&str> {
        let Some(col) = &self.column else {
            return Ok("");
        };
        if self.levels[i] == 0 {
            return Ok("");
        }
        let value = col
            .values
            .get(self.next)
            .ok_or(io::ErrorKind::UnexpectedEof)?;
        self.next += 1;
        value.as_utf8().map_err(error)
    }
}

// File::try_clone shares the seek offset. Give each group an independent
// handle while sharing the file footer between tasks.
pub(super) fn open_group<'a>(
    path: &Path,
    metadata: &'a ParquetMetaData,
    g: usize,
) -> io::Result<SerializedRowGroupReader<'a, fs::File>> {
    SerializedRowGroupReader::new(
        Arc::new(fs::File::open(path)?),
        metadata.row_group(g),
        metadata.page_index_for_row_group(g),
        Arc::new(ReaderProperties::builder().build()),
    )
    .map_err(error)
}
