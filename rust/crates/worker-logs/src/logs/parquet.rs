use super::shred::{self, BOOL, FLOAT, INT, Line, STR};
use super::*;
use crate::column::{self, Kind::*};
use ::parquet::{
    data_type::*,
    file::{
        metadata::KeyValue,
        reader::{FileReader, SerializedFileReader},
    },
    record::Field,
    schema::types::Type,
};
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
pub(super) struct Key {
    pub time: i64,
    pub node: i32,
    pub ordinal: i32,
    pub run: i32,
    pub stream: i32,
    pub seq: i64,
}
#[derive(Debug)]
pub(super) struct Row {
    pub key: Key,
    pub version: i32,
    pub raw: Vec<u8>,
}
const FIXED: [(&str, column::Kind); 8] = [
    ("instance_ordinal", Int),
    ("node", Int),
    ("raw_message", Bytes),
    ("run", Int),
    ("seq", Long),
    ("stream", Int),
    ("time", Long),
    ("version", Int),
];
const SPILL: [&str; 4] = ["spill_int", "spill_float", "spill_bool", "spill_str"];
const TYPES: [column::Kind; 4] = [Long, Double, Bool, Text];

// A Go archive has an independent index. Absence from MatDB alone
// does not establish that an unindexed final file was abandoned by us.
pub(super) fn written_by_rust(path: &Path) -> io::Result<bool> {
    let file = fs::File::open(path)?;
    Ok(SerializedFileReader::new(file).is_ok_and(|f| {
        f.metadata()
            .file_metadata()
            .created_by()
            .is_some_and(|writer| writer.starts_with("parquet-rs version "))
    }))
}

pub(super) fn read(
    path: &Path,
    window: Option<(i64, i64)>,
) -> io::Result<impl Iterator<Item = io::Result<Row>> + use<>> {
    let file = column::reader(path, window, 1_000_000)?;
    let schema = file.metadata().file_metadata().schema();
    let fields = FIXED
        .iter()
        .map(|(name, _)| {
            schema
                .get_fields()
                .iter()
                .find(|c| c.name() == *name)
                .cloned()
                .ok_or(io::ErrorKind::InvalidData)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let project = Type::group_type_builder(schema.name())
        .with_fields(fields)
        .build()
        .map_err(error)?;
    let iter = ::parquet::record::reader::RowIter::from_file_into(Box::new(file))
        .project(Some(project))
        .map_err(error)?;
    Ok(iter.map(|row| {
        let fields = row.map_err(error)?.into_columns();
        let [
            (_, Field::Int(ordinal)),
            (_, Field::Int(node)),
            (_, Field::Bytes(raw)),
            (_, Field::Int(run)),
            (_, Field::Long(seq)),
            (_, Field::Int(stream)),
            (_, Field::Long(time)),
            (_, Field::Int(version)),
        ] = fields.as_slice()
        else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        Ok(Row {
            key: Key {
                time: *time,
                node: *node,
                ordinal: *ordinal,
                run: *run,
                stream: *stream,
                seq: *seq,
            },
            version: *version,
            raw: raw.data().to_vec(),
        })
    }))
}

#[derive(Default)]
pub(super) struct Tally(BTreeMap<String, [u64; 4]>);
pub(super) type Dense = BTreeSet<(String, usize)>;
impl Tally {
    pub(super) fn add(&mut self, line: &Line, limited: bool) {
        for name in &line.order {
            if limited && self.0.len() >= 4096 && !self.0.contains_key(name) {
                continue;
            }
            self.0.entry(name.clone()).or_default()[line.fields[name].0] += 1;
        }
    }
    pub(super) fn plan(self) -> Dense {
        let mut ranked: Vec<_> = self.0.into_iter().collect();
        ranked.sort_by_key(|(_, counts)| std::cmp::Reverse(counts.iter().sum::<u64>()));
        let mut dense = Dense::new();
        for (name, counts) in ranked {
            if dense.len() + counts.iter().filter(|&&n| n > 0).count() > 400 {
                continue;
            }
            for (kind, count) in counts.into_iter().enumerate() {
                if count > 0 {
                    dense.insert((name.clone(), kind));
                }
            }
        }
        dense
    }
    pub(super) fn keys(self, dense: &Dense) -> Vec<worker_store::logs::Variant> {
        let mut keys = vec![];
        for (name, counts) in self.0 {
            for (kind, rows) in counts.into_iter().enumerate() {
                if rows != 0 {
                    keys.push(worker_store::logs::Variant {
                        key: name.clone(),
                        kind: kind as u8,
                        placement: u8::from(!dense.contains(&(name.clone(), kind))),
                        rows,
                    })
                }
            }
        }
        keys
    }
}

enum Source<'a> {
    Fixed,
    Dense(&'a str, usize),
    Spill(usize),
}
pub(super) struct Output {
    pub size: u64,
    pub keys: Vec<worker_store::logs::Variant>,
    pub first: Key,
    pub last: Key,
    pub count: u64,
    pub summary: summary::Summary,
}

pub(super) fn write(
    path: &Path,
    dep: u64,
    mut rows: impl Iterator<Item = io::Result<Row>>,
    dense: &Dense,
) -> io::Result<Output> {
    let mut schema = BTreeMap::new();
    for (name, kind) in FIXED.into_iter().chain([("level", Text), ("msg", Text)]) {
        schema.insert(
            name.to_owned(),
            (
                column::leaf(name, kind, matches!(kind, Text)).map_err(error)?,
                Source::Fixed,
            ),
        );
    }
    for (key, kind) in dense {
        let name = format!("f_{key}__{}", ["i", "f", "b", "s"][*kind]);
        let leaf = column::leaf(&name, TYPES[*kind], true).map_err(error)?;
        schema.insert(name, (leaf, Source::Dense(key, *kind)));
    }
    for (kind, name) in SPILL.iter().enumerate() {
        let value = column::leaf("value", TYPES[kind], false).map_err(error)?;
        schema.insert(
            name.to_string(),
            (
                column::map(name, value).map_err(error)?,
                Source::Spill(kind),
            ),
        );
    }
    let fields = schema.values().map(|(leaf, _)| leaf.clone()).collect();
    let meta = vec![
        KeyValue::new("sorted".into(), "1".to_string()),
        KeyValue::new("deployment".into(), dep.to_string()),
    ];
    let mut file = column::create(path, "log", fields, &[], meta).map_err(error)?;
    let mut tally = Tally::default();
    let mut first = None;
    let mut last = None;
    let mut count = 0;
    let mut summary = summary::Summary::default();
    let mut batch = Vec::new();
    loop {
        batch.clear();
        let mut bytes = 0;
        for row in rows.by_ref().take(128 * 1024) {
            let row = row?;
            if last.is_some_and(|k| k > row.key) {
                return Err(io::Error::other("unordered log merge"));
            }
            first.get_or_insert(row.key);
            last = Some(row.key);
            count += 1;
            bytes += row.raw.len();
            batch.push(row);
            // Bound memory even when the input compresses exceptionally well.
            if bytes >= 64_000_000 {
                break;
            }
        }
        if batch.is_empty() {
            break;
        }
        let lines: Vec<_> = batch.iter().map(|r| shred::parse(&r.raw)).collect();
        let first_row = count - batch.len() as u64;
        for (i, line) in lines.iter().enumerate() {
            let row = first_row + i as u64;
            summary.add_row(batch[i].key.time, &line.level, row);
            tally.add(line, false);
        }
        let mut group = file.next_row_group().map_err(error)?;
        for (name, (_, source)) in &schema {
            let g = &mut group;
            match *source {
                Source::Fixed => match name.as_str() {
                    "instance_ordinal" => {
                        column::required::<Int32Type>(g, batch.iter().map(|r| r.key.ordinal))
                    }
                    "node" => column::required::<Int32Type>(g, batch.iter().map(|r| r.key.node)),
                    "run" => column::required::<Int32Type>(g, batch.iter().map(|r| r.key.run)),
                    "stream" => {
                        column::required::<Int32Type>(g, batch.iter().map(|r| r.key.stream))
                    }
                    "version" => column::required::<Int32Type>(g, batch.iter().map(|r| r.version)),
                    "seq" => column::required::<Int64Type>(g, batch.iter().map(|r| r.key.seq)),
                    "time" => column::required::<Int64Type>(g, batch.iter().map(|r| r.key.time)),
                    "raw_message" => column::required::<ByteArrayType>(
                        g,
                        batch.iter().map(|r| r.raw.as_slice().into()),
                    ),
                    "level" | "msg" => column::optional::<ByteArrayType>(
                        g,
                        lines.iter().map(|l| {
                            let s = if name == "level" {
                                &l.level
                            } else {
                                &l.message
                            };
                            (!s.is_empty()).then(|| s.as_str().into())
                        }),
                    ),
                    _ => unreachable!(),
                },
                Source::Dense(key, t) => {
                    let values = lines
                        .iter()
                        .map(|l| l.fields.get(key).filter(|v| v.0 == t).map(|v| v.1.as_str()));
                    match t {
                        INT => column::optional::<Int64Type>(
                            g,
                            values.map(|v| v.map(|s| s.parse().unwrap())),
                        ),
                        FLOAT => column::optional::<DoubleType>(
                            g,
                            values.map(|v| v.map(|s| s.parse().unwrap())),
                        ),
                        BOOL => {
                            column::optional::<BoolType>(g, values.map(|v| v.map(|s| s == "true")))
                        }
                        STR => {
                            column::optional::<ByteArrayType>(g, values.map(|v| v.map(Into::into)))
                        }
                        _ => unreachable!(),
                    }
                }
                Source::Spill(t) => {
                    let mut entries = column::Entries::default();
                    for line in &lines {
                        entries.add(
                            line.fields
                                .iter()
                                .filter(|(k, (kind, _))| {
                                    *kind == t && !dense.contains(&(k.to_string(), t))
                                })
                                .map(|(k, (_, v))| (k.as_str(), v.as_str())),
                        );
                    }
                    entries
                        .column::<ByteArrayType>(g, |(key, _)| (*key).into())
                        .map_err(error)?;
                    match t {
                        INT => entries.column::<Int64Type>(g, |(_, s)| s.parse().unwrap()),
                        FLOAT => entries.column::<DoubleType>(g, |(_, s)| s.parse().unwrap()),
                        BOOL => entries.column::<BoolType>(g, |(_, s)| *s == "true"),
                        STR => entries.column::<ByteArrayType>(g, |(_, s)| (*s).into()),
                        _ => unreachable!(),
                    }
                }
            }
            .map_err(error)?;
        }
        group.close().map_err(error)?;
    }
    Ok(Output {
        size: column::finish(file).map_err(error)?,
        keys: tally.keys(dense),
        first: first.ok_or(io::ErrorKind::UnexpectedEof)?,
        last: last.unwrap(),
        count,
        summary,
    })
}
