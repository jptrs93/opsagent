//! Each column below has one tag in api-contract/model/metrics.proto.
//! A missing scalar and a present zero must remain distinct in both formats.
use super::*;
use crate::column::{self, Kind::*};
use parquet::{
    basic::Repetition,
    data_type::*,
    record::{Field, Row},
    schema::types::Type,
};
use prost::{Message, encoding};
use serde_json::Number;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Table {
    Run,
    Node,
}

#[derive(Clone, PartialEq, Message, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub(super) struct Usage {
    #[prost(int64, tag = "1")]
    total_bytes: i64,
    #[prost(int64, tag = "2")]
    free_bytes: i64,
    #[prost(int64, tag = "3")]
    avail_bytes: i64,
    #[prost(int64, tag = "4")]
    inodes_total: i64,
    #[prost(int64, tag = "5")]
    inodes_free: i64,
}
#[derive(Clone, PartialEq, Message)]
struct Extra {
    #[prost(btree_map = "string,message", tag = "120")]
    mounts: BTreeMap<String, Usage>,
}
#[derive(Default, Debug, PartialEq)]
pub(crate) struct Metric {
    pub time: i64,
    pub node: i32,
    pub deployment: i32,
    pub(super) key: Key,
    pub terminal: bool,
    pub values: BTreeMap<String, Number>,
    pub(super) mounts: BTreeMap<String, Usage>,
}
const FS: [&str; 5] = [
    "total_bytes",
    "free_bytes",
    "avail_bytes",
    "inodes_total",
    "inodes_free",
];
type Column = (u32, &'static str, column::Kind);
const RUN: &[Column] = &[
    (1, "time", Time),
    (2, "deployment_id", Int),
    (3, "scheduled_instance_id", Int),
    (4, "ordinal", Int),
    (5, "spec_version", Int),
    (6, "run", Int),
    (7, "node_id", Int),
    (8, "terminal", Bool),
    (10, "cpu_usage_usec", Long),
    (11, "cpu_user_usec", Long),
    (12, "cpu_system_usec", Long),
    (13, "cpu_throttled_usec", Long),
    (14, "cpu_nr_throttled", Long),
    (20, "mem_current", Long),
    (21, "mem_peak", Long),
    (22, "mem_anon", Long),
    (23, "mem_file", Long),
    (24, "mem_kernel", Long),
    (25, "mem_shmem", Long),
    (26, "mem_oom", Long),
    (27, "mem_oom_kill", Long),
    (30, "io_read_bytes", Long),
    (31, "io_write_bytes", Long),
    (32, "io_read_ops", Long),
    (33, "io_write_ops", Long),
    (40, "pids", Long),
    (50, "psi_cpu_some_avg10", Double),
    (51, "psi_cpu_some_avg60", Double),
    (52, "psi_cpu_some_avg300", Double),
    (53, "psi_cpu_some_total_usec", Long),
    (54, "psi_cpu_full_avg10", Double),
    (55, "psi_cpu_full_avg60", Double),
    (56, "psi_cpu_full_avg300", Double),
    (57, "psi_cpu_full_total_usec", Long),
    (60, "psi_mem_some_avg10", Double),
    (61, "psi_mem_some_avg60", Double),
    (62, "psi_mem_some_avg300", Double),
    (63, "psi_mem_some_total_usec", Long),
    (64, "psi_mem_full_avg10", Double),
    (65, "psi_mem_full_avg60", Double),
    (66, "psi_mem_full_avg300", Double),
    (67, "psi_mem_full_total_usec", Long),
    (70, "psi_io_some_avg10", Double),
    (71, "psi_io_some_avg60", Double),
    (72, "psi_io_some_avg300", Double),
    (73, "psi_io_some_total_usec", Long),
    (74, "psi_io_full_avg10", Double),
    (75, "psi_io_full_avg60", Double),
    (76, "psi_io_full_avg300", Double),
    (77, "psi_io_full_total_usec", Long),
    (80, "net_rx_bytes", Long),
    (81, "net_rx_packets", Long),
    (82, "net_rx_dropped", Long),
    (83, "net_tx_bytes", Long),
    (84, "net_tx_packets", Long),
    (85, "net_tx_dropped", Long),
    (90, "tcp_established", Long),
    (91, "tcp_listen", Long),
    (92, "tcp_time_wait", Long),
    (93, "tcp_close_wait", Long),
    (94, "tcp_other", Long),
    (100, "open_fds", Long),
    (110, "volume_bytes", Long),
    (111, "volume_inodes", Long),
];
const NODE: &[Column] = &[
    (1, "time", Time),
    (2, "node_id", Int),
    (10, "cpu_usage_usec", Long),
    (11, "cpu_user_usec", Long),
    (12, "cpu_system_usec", Long),
    (13, "cpu_iowait_usec", Long),
    (14, "cpu_steal_usec", Long),
    (15, "cpu_count", Long),
    (20, "load1", Double),
    (21, "load5", Double),
    (22, "load15", Double),
    (30, "mem_total", Long),
    (31, "mem_available", Long),
    (32, "mem_free", Long),
    (33, "mem_cached", Long),
    (34, "swap_total", Long),
    (35, "swap_free", Long),
    (50, "psi_cpu_some_avg10", Double),
    (51, "psi_cpu_some_avg60", Double),
    (52, "psi_cpu_some_avg300", Double),
    (53, "psi_cpu_some_total_usec", Long),
    (54, "psi_cpu_full_avg10", Double),
    (55, "psi_cpu_full_avg60", Double),
    (56, "psi_cpu_full_avg300", Double),
    (57, "psi_cpu_full_total_usec", Long),
    (60, "psi_mem_some_avg10", Double),
    (61, "psi_mem_some_avg60", Double),
    (62, "psi_mem_some_avg300", Double),
    (63, "psi_mem_some_total_usec", Long),
    (64, "psi_mem_full_avg10", Double),
    (65, "psi_mem_full_avg60", Double),
    (66, "psi_mem_full_avg300", Double),
    (67, "psi_mem_full_total_usec", Long),
    (70, "psi_io_some_avg10", Double),
    (71, "psi_io_some_avg60", Double),
    (72, "psi_io_some_avg300", Double),
    (73, "psi_io_some_total_usec", Long),
    (74, "psi_io_full_avg10", Double),
    (75, "psi_io_full_avg60", Double),
    (76, "psi_io_full_avg300", Double),
    (77, "psi_io_full_total_usec", Long),
    (80, "net_rx_bytes", Long),
    (81, "net_rx_packets", Long),
    (82, "net_rx_dropped", Long),
    (83, "net_tx_bytes", Long),
    (84, "net_tx_packets", Long),
    (85, "net_tx_dropped", Long),
    (90, "io_read_bytes", Long),
    (91, "io_write_bytes", Long),
    (92, "io_read_ops", Long),
    (93, "io_write_ops", Long),
    (100, "fs_data_total_bytes", Long),
    (101, "fs_data_free_bytes", Long),
    (102, "fs_data_avail_bytes", Long),
    (103, "fs_data_inodes_total", Long),
    (104, "fs_data_inodes_free", Long),
];

impl Table {
    fn columns(self) -> &'static [Column] {
        match self {
            Self::Run => RUN,
            Self::Node => NODE,
        }
    }

    pub(super) fn encode(self, m: &Metric) -> io::Result<Vec<u8>> {
        let mut buf = vec![];
        for &(tag, name, kind) in self.columns() {
            match kind {
                Time if m.time != 0 => encoding::int64::encode(tag, &m.time, &mut buf),
                Int => {
                    let n = m.id(name)?;
                    if n != 0 {
                        encoding::int32::encode(tag, &n, &mut buf)
                    }
                }
                Bool if m.terminal => encoding::bool::encode(tag, &true, &mut buf),
                Long | Double => {
                    if let Some(n) = m.values.get(name) {
                        if matches!(kind, Long) {
                            encoding::int64::encode(tag, &n.as_i64().ok_or_else(invalid)?, &mut buf)
                        } else {
                            encoding::double::encode(
                                tag,
                                &n.as_f64().ok_or_else(invalid)?,
                                &mut buf,
                            )
                        }
                    }
                }
                _ => {}
            }
        }
        if !m.mounts.is_empty() {
            Extra {
                mounts: m.mounts.clone(),
            }
            .encode(&mut buf)
            .map_err(error)?
        }
        Ok(buf)
    }

    // Both encoders write tags in order. Decode only the key while
    // planning a WAL scan or sorting a day of frames for compaction.
    pub(super) fn header(self, mut bytes: &[u8]) -> io::Result<(u64, Key, i64)> {
        let mut m = Metric::default();
        while !bytes.is_empty() {
            let (tag, wire) = encoding::decode_key(&mut bytes).map_err(error)?;
            let ctx = encoding::DecodeContext::default();
            if tag == 1 {
                encoding::int64::merge(wire, &mut m.time, &mut bytes, ctx).map_err(error)?;
            } else if self == Table::Run && tag <= 6 {
                let mut n = 0;
                encoding::int32::merge(wire, &mut n, &mut bytes, ctx).map_err(error)?;
                m.set_id(RUN[tag as usize - 1].1, n)?;
            } else {
                break;
            }
        }
        Ok((m.deployment as u64, m.key, m.time))
    }
    pub(super) fn decode(self, mut bytes: &[u8]) -> io::Result<Metric> {
        let mut m = Metric::default();
        let mut extra = Extra::default();
        let cols = self.columns();
        while !bytes.is_empty() {
            let (tag, wire) = encoding::decode_key(&mut bytes).map_err(error)?;
            let ctx = encoding::DecodeContext::default();
            if tag == 120 && self == Self::Node {
                extra
                    .merge_field(tag, wire, &mut bytes, ctx)
                    .map_err(error)?;
                continue;
            }
            let Ok(i) = cols.binary_search_by_key(&tag, |c| c.0) else {
                encoding::skip_field(wire, tag, &mut bytes, ctx).map_err(error)?;
                continue;
            };
            let (_, name, kind) = cols[i];
            macro_rules! read {
                ($ty:ident) => {{
                    let mut x = Default::default();
                    encoding::$ty::merge(wire, &mut x, &mut bytes, ctx).map_err(error)?;
                    x
                }};
            }
            match kind {
                Time => m.time = read!(int64),
                Int => m.set_id(name, read!(int32))?,
                Bool => m.terminal = read!(bool),
                Long => {
                    m.values.insert(name.into(), read!(int64).into());
                }
                Double => {
                    m.values.insert(
                        name.into(),
                        Number::from_f64(read!(double)).ok_or_else(invalid)?,
                    );
                }
                _ => unreachable!(),
            }
        }
        m.mounts = extra.mounts;
        Ok(m)
    }

    pub(super) fn write(self, path: &Path, rows: &[(Key, i64, &[u8])]) -> io::Result<u64> {
        let mut fields = vec![];
        for &(_, name, kind) in self.columns() {
            fields.push(column::leaf(name, kind, matches!(kind, Long | Double)).map_err(error)?);
        }
        let (name, sort): (&str, &[i32]) = match self {
            Self::Run => ("row", &[1, 2, 3, 4, 5, 0]),
            Self::Node => {
                let parts = FS
                    .iter()
                    .map(|s| column::leaf(s, Long, false))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(error)?;
                let value = Type::group_type_builder("value")
                    .with_repetition(Repetition::REQUIRED)
                    .with_fields(parts)
                    .build()
                    .map_err(error)?;
                fields.push(column::map("extra_filesystems", value.into()).map_err(error)?);
                ("nodeRow", &[0])
            }
        };
        let mut file = column::create(path, name, fields, sort, vec![]).map_err(error)?;
        for frames in rows.chunks(16 * 1024) {
            let batch = frames
                .iter()
                .map(|(_, _, p)| self.decode(p))
                .collect::<io::Result<Vec<_>>>()?;
            let mut group = file.next_row_group().map_err(error)?;
            for &(_, name, kind) in self.columns() {
                match kind {
                    Time => column::required::<Int64Type>(&mut group, batch.iter().map(|m| m.time)),
                    Int => column::required::<Int32Type>(
                        &mut group,
                        batch
                            .iter()
                            .map(|m| m.id(name))
                            .collect::<io::Result<Vec<_>>>()?
                            .into_iter(),
                    ),
                    Bool => {
                        column::required::<BoolType>(&mut group, batch.iter().map(|m| m.terminal))
                    }
                    Long => column::optional::<Int64Type>(
                        &mut group,
                        batch
                            .iter()
                            .map(|m| m.values.get(name).and_then(Number::as_i64)),
                    ),
                    Double => column::optional::<DoubleType>(
                        &mut group,
                        batch
                            .iter()
                            .map(|m| m.values.get(name).and_then(Number::as_f64)),
                    ),
                    _ => unreachable!(),
                }
                .map_err(error)?;
            }
            if self == Self::Node {
                let mut entries = column::Entries::default();
                for m in &batch {
                    entries.add(m.mounts.iter());
                }
                entries
                    .column::<ByteArrayType>(&mut group, |(k, _)| k.as_str().into())
                    .map_err(error)?;
                for i in 0..FS.len() {
                    entries
                        .column::<Int64Type>(&mut group, |(_, u)| {
                            [
                                u.total_bytes,
                                u.free_bytes,
                                u.avail_bytes,
                                u.inodes_total,
                                u.inodes_free,
                            ][i]
                        })
                        .map_err(error)?;
                }
            }
            group.close().map_err(error)?;
        }
        column::finish(file).map_err(error)
    }
}

impl Metric {
    fn id(&self, name: &str) -> io::Result<i32> {
        Ok(match name {
            "deployment_id" => self.deployment,
            "node_id" => self.node,
            "scheduled_instance_id" => self.key.id.try_into().map_err(error)?,
            "ordinal" => self.key.ordinal.try_into().map_err(error)?,
            "spec_version" => self.key.version.try_into().map_err(error)?,
            "run" => self.key.run.try_into().map_err(error)?,
            _ => unreachable!(),
        })
    }
    fn set_id(&mut self, name: &str, n: i32) -> io::Result<()> {
        match name {
            "deployment_id" => self.deployment = n,
            "node_id" => self.node = n,
            "scheduled_instance_id" => self.key.id = n.try_into().map_err(error)?,
            "ordinal" => self.key.ordinal = n.try_into().map_err(error)?,
            "spec_version" => self.key.version = n.try_into().map_err(error)?,
            "run" => self.key.run = n.try_into().map_err(error)?,
            _ => return Err(invalid()),
        }
        Ok(())
    }
    pub(super) fn from_row(row: Row) -> io::Result<Self> {
        let mut m = Self::default();
        for (name, value) in row.into_columns() {
            match value {
                Field::TimestampMillis(t) => m.time = t,
                Field::Int(n) => m.set_id(&name, n)?,
                Field::Bool(b) => m.terminal = b,
                Field::Long(n) => {
                    m.values.insert(name, n.into());
                }
                Field::Double(n) => {
                    m.values
                        .insert(name, Number::from_f64(n).ok_or_else(invalid)?);
                }
                Field::MapInternal(fs) => {
                    for (k, v) in fs.entries() {
                        let (Field::Str(mount), Field::Group(u)) = (k, v) else {
                            return Err(invalid());
                        };
                        if mount.is_empty() {
                            continue;
                        }
                        let mut usage = Usage::default();
                        for (field, value) in u.get_column_iter() {
                            let Field::Long(n) = value else {
                                return Err(invalid());
                            };
                            match field.as_str() {
                                "total_bytes" => usage.total_bytes = *n,
                                "free_bytes" => usage.free_bytes = *n,
                                "avail_bytes" => usage.avail_bytes = *n,
                                "inodes_total" => usage.inodes_total = *n,
                                "inodes_free" => usage.inodes_free = *n,
                                _ => {}
                            }
                        }
                        m.mounts.insert(mount.clone(), usage);
                    }
                }
                Field::Null => {}
                _ => return Err(invalid()),
            }
        }
        Ok(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use parquet::file::reader::{FileReader, SerializedFileReader};

    #[test]
    fn every_measurement_survives_the_wal_and_parquet() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        for table in [Table::Run, Table::Node] {
            let mut sample = Metric {
                time: 123456789,
                node: 7,
                ..Default::default()
            };
            let name = if table == Table::Run {
                sample.deployment = 22;
                sample.key = Key {
                    id: 5,
                    ordinal: 4,
                    version: 3,
                    run: 8,
                };
                sample.terminal = true;
                "runs.parquet"
            } else {
                sample.mounts.insert(
                    "/disk".to_owned(),
                    Usage {
                        total_bytes: 500,
                        free_bytes: 400,
                        avail_bytes: 300,
                        inodes_total: 200,
                        inodes_free: 100,
                    },
                );
                "nodes.parquet"
            };
            for &(tag, name, kind) in table.columns() {
                match kind {
                    Long => {
                        sample
                            .values
                            .insert(name.into(), (i64::from(tag) << 48).into());
                    }
                    Double => {
                        sample
                            .values
                            .insert(name.into(), Number::from_f64(tag as f64 + 0.125).unwrap());
                    }
                    _ => {}
                }
            }
            let payload = table.encode(&sample)?;
            assert_eq!(table.decode(&payload)?, sample);
            assert_eq!(
                table.header(&payload)?,
                (sample.deployment as u64, sample.key, sample.time)
            );
            let file = root.path().join(name);
            table.write(&file, &[(sample.key, sample.time, &payload)])?;
            let reader = SerializedFileReader::new(std::fs::File::open(file)?).map_err(error)?;
            let mut rows = reader.get_row_iter(None).map_err(error)?;
            assert_eq!(
                Metric::from_row(rows.next().unwrap().map_err(error)?)?,
                sample
            );
            assert!(rows.next().is_none());
        }
        Ok(())
    }
}
