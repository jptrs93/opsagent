//! The Go writers use signed integers, required maps and zstd. Build
//! descriptors directly so arbitrary JSON keys never enter a schema parser.
use parquet::{
    basic::{Compression, LogicalType, Repetition, TimeUnit, Type},
    data_type::DataType,
    errors::Result,
    file::{
        metadata::{KeyValue, SortingColumn},
        properties::WriterProperties,
        reader::SerializedFileReader,
        writer::{SerializedFileWriter, SerializedRowGroupWriter},
    },
    schema::types::{Type as Schema, TypePtr},
};
use std::{fs::File, os::unix::fs::OpenOptionsExt, path::Path};

pub(super) type Group<'a> = SerializedRowGroupWriter<'a, File>;

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Int,
    Long,
    Double,
    Bool,
    Text,
    Bytes,
    Time,
}

pub(super) fn leaf(name: &str, kind: Kind, optional: bool) -> Result<TypePtr> {
    use Kind::*;
    let (physical, logical) = match kind {
        Int => (Type::INT32, Some(LogicalType::integer(32, true))),
        Long => (Type::INT64, Some(LogicalType::integer(64, true))),
        Double => (Type::DOUBLE, None),
        Bool => (Type::BOOLEAN, None),
        Text => (Type::BYTE_ARRAY, Some(LogicalType::String)),
        Bytes => (Type::BYTE_ARRAY, None),
        Time => (
            Type::INT64,
            Some(LogicalType::timestamp(true, TimeUnit::MILLIS)),
        ),
    };
    Ok(Schema::primitive_type_builder(name, physical)
        .with_logical_type(logical)
        .with_repetition(if optional {
            Repetition::OPTIONAL
        } else {
            Repetition::REQUIRED
        })
        .build()?
        .into())
}

pub(super) fn map(name: &str, value: TypePtr) -> Result<TypePtr> {
    let pair = Schema::group_type_builder("key_value")
        .with_repetition(Repetition::REPEATED)
        .with_fields(vec![leaf("key", Kind::Text, false)?, value])
        .build()?;
    Ok(Schema::group_type_builder(name)
        .with_repetition(Repetition::REQUIRED)
        .with_logical_type(Some(LogicalType::Map))
        .with_fields(vec![pair.into()])
        .build()?
        .into())
}

/// Both tables have an INT64 time column. Go logs use nanoseconds
/// while metric timestamps use milliseconds. Keep groups without bounds.
pub(super) fn reader(
    path: &Path,
    window: Option<(i64, i64)>,
    units_per_ms: i64,
) -> std::io::Result<SerializedFileReader<File>> {
    use parquet::file::{serialized_reader::ReadOptionsBuilder, statistics::Statistics};
    let mut options = ReadOptionsBuilder::new();
    if let Some((start, end)) = window {
        options = options.with_predicate(Box::new(move |group, _| {
            let stats = group
                .columns()
                .iter()
                .find(|c| c.column_path().parts() == ["time"])
                .and_then(|c| c.statistics());
            let Some(Statistics::Int64(times)) = stats else {
                return true;
            };
            times
                .min_opt()
                .is_none_or(|t| t.div_euclid(units_per_ms) < end)
                && times
                    .max_opt()
                    .is_none_or(|t| t.div_euclid(units_per_ms) >= start)
        }));
    }
    SerializedFileReader::new_with_options(File::open(path)?, options.build()).map_err(crate::error)
}
pub(super) fn create(
    path: &Path,
    name: &str,
    fields: Vec<TypePtr>,
    sort: &[i32],
    metadata: Vec<KeyValue>,
) -> Result<SerializedFileWriter<File>> {
    let schema = Schema::group_type_builder(name)
        .with_fields(fields)
        .build()?;
    let sorting = sort
        .iter()
        .map(|&column_idx| SortingColumn {
            column_idx,
            descending: false,
            nulls_first: false,
        })
        .collect();
    let props = WriterProperties::builder()
        .set_compression(Compression::ZSTD(Default::default()))
        .set_sorting_columns((!sort.is_empty()).then_some(sorting))
        .set_key_value_metadata((!metadata.is_empty()).then_some(metadata))
        .build();
    let file = File::options()
        .create_new(true)
        .write(true)
        .mode(0o640)
        .open(path)?;
    SerializedFileWriter::new(file, schema.into(), props.into())
}

pub(super) fn finish(mut file: SerializedFileWriter<File>) -> Result<u64> {
    file.finish()?;
    file.inner().sync_all()?;
    Ok(file.inner().metadata()?.len())
}

pub(super) fn write<T: DataType>(
    group: &mut Group<'_>,
    values: Vec<T::T>,
    defs: Option<&[i16]>,
    reps: Option<&[i16]>,
) -> Result<()> {
    let mut c = group.next_column()?.expect("column declared by schema");
    c.typed::<T>().write_batch(&values, defs, reps)?;
    c.close()
}
pub(super) fn required<T: DataType>(
    group: &mut Group<'_>,
    values: impl Iterator<Item = T::T>,
) -> Result<()> {
    write::<T>(group, values.collect(), None, None)
}
pub(super) fn optional<T: DataType>(
    group: &mut Group<'_>,
    values: impl Iterator<Item = Option<T::T>>,
) -> Result<()> {
    let mut defs = Vec::new();
    let present = values
        .inspect(|v| defs.push(i16::from(v.is_some())))
        .flatten()
        .collect();
    write::<T>(group, present, Some(&defs), None)
}

// A map has one pair of levels per entry, or one (0,0) for an empty map.
// Each leaf of the map shares those levels, including nested value fields.
pub(super) struct Entries<K, V> {
    defs: Vec<i16>,
    reps: Vec<i16>,
    pub pairs: Vec<(K, V)>,
}
impl<K, V> Entries<K, V> {
    pub(super) fn add(&mut self, entries: impl Iterator<Item = (K, V)>) {
        let before = self.pairs.len();
        for pair in entries {
            self.defs.push(1);
            self.reps.push(i16::from(self.pairs.len() != before));
            self.pairs.push(pair);
        }
        if before == self.pairs.len() {
            self.defs.push(0);
            self.reps.push(0);
        }
    }
    pub(super) fn column<T: DataType>(
        &self,
        group: &mut Group<'_>,
        get: impl Fn(&(K, V)) -> T::T,
    ) -> Result<()> {
        write::<T>(
            group,
            self.pairs.iter().map(get).collect(),
            Some(&self.defs),
            Some(&self.reps),
        )
    }
}
impl<K, V> Default for Entries<K, V> {
    fn default() -> Self {
        Self {
            defs: vec![],
            reps: vec![],
            pairs: vec![],
        }
    }
}
