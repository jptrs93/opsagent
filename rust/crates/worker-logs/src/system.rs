//! The node and reconciler append complete v2 frames to deployment zero.
//! Both use stdout, version zero and run one, even for error messages.
use super::*;
use crc_fast::{CrcAlgorithm, checksum};
use log::{Level, Log, Metadata, Record};
use std::{fs::File, io::Write, os::unix::fs::OpenOptionsExt, sync::OnceLock};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

static AGENT: OnceLock<Agent> = OnceLock::new();
struct Agent(Mutex<Writer>);
struct Writer {
    dir: PathBuf,
    node: u32,
    seq: u64,
}

pub fn start(data: &Path) -> io::Result<()> {
    let mut root = data.as_os_str().to_owned();
    root.push("-run-logs");
    let dir = PathBuf::from(root).join("0");
    disk::mkdir(&dir)?;
    let agent = AGENT.get_or_init(|| {
        Agent(Mutex::new(Writer {
            dir,
            node: 0,
            seq: 0,
        }))
    });
    log::set_logger(agent).map_err(|e| io::Error::other(e.to_string()))?;
    log::set_max_level(log::LevelFilter::Info);
    Ok(())
}

pub fn set_node(node: u64) -> io::Result<()> {
    if let Some(agent) = AGENT.get() {
        agent.0.lock().unwrap().node = node.try_into().map_err(error)?
    }
    Ok(())
}

impl Log for Agent {
    fn enabled(&self, m: &Metadata<'_>) -> bool {
        m.target() == "opendeploy"
    }
    fn log(&self, r: &Record<'_>) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let msg = r.args().to_string();
        if r.level() <= Level::Warn {
            eprintln!("{msg}")
        } else {
            println!("{msg}")
        }
        let mut writer = self.0.lock().unwrap();
        if let Err(e) = writer.append(OffsetDateTime::now_utc(), r.level(), &msg) {
            eprintln!("Writing the node log failed: {e}");
        }
    }
    fn flush(&self) {}
}

impl Writer {
    fn append(&mut self, t: OffsetDateTime, level: Level, msg: &str) -> io::Result<()> {
        #[derive(serde::Serialize)]
        struct Line<'a> {
            time: String,
            level: &'a str,
            msg: &'a str,
        }
        let mut line = serde_json::to_vec(&Line {
            time: t.format(&Rfc3339).map_err(error)?,
            level: level.as_str(),
            msg,
        })?;
        line.push(b'\n');
        let name = format!(
            "{:04}{:02}{:02}_{:02}{:02}.wal",
            t.year(),
            t.month() as u8,
            t.day(),
            t.hour(),
            t.minute() / 30 * 30
        );
        let mut file = File::options()
            .create(true)
            .append(true)
            .mode(0o640)
            .open(self.dir.join(name))?;
        for bytes in line.chunks(65536) {
            let size = (38 + bytes.len() as u32).to_be_bytes();
            let mut frame = Vec::with_capacity(51 + bytes.len());
            frame.push(0xfd);
            frame.extend(size);
            frame.push(1);
            frame.extend((t.unix_timestamp_nanos() as i64).to_be_bytes());
            for value in [0, 1, 0, self.node, 0] {
                frame.extend(value.to_be_bytes())
            }
            frame.push(0);
            frame.extend(self.seq.to_be_bytes());
            frame.extend(bytes);
            let crc = checksum(CrcAlgorithm::Crc32Iscsi, &frame[5..]) as u32;
            frame.extend(crc.to_be_bytes());
            frame.extend(size);
            self.seq += 1;
            file.write_all(&frame)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk::DAY;
    #[test]
    fn agent_records_rotate_and_remain_local() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("node");
        std::fs::create_dir(&data)?;
        let store = Store::open(&data, 7)?;
        let dir = store.logs.join("0");
        disk::mkdir(&dir)?;
        let mut writer = Writer {
            dir,
            node: 0,
            seq: 0,
        };
        let t = OffsetDateTime::from_unix_timestamp(1799).unwrap();
        writer.append(t, Level::Info, "early")?;
        writer.node = 7;
        writer.append(t + time::Duration::SECOND, Level::Warn, "ready")?;
        assert!(writer.dir.join("19700101_0000.wal").is_file());
        assert!(writer.dir.join("19700101_0030.wal").is_file());
        let q = LogQuery {
            scope: WorkloadFilter {
                component: Some(NodeComponent::Agent),
                node_id: Some(7),
                instance_id: None,
                deployment_id: None,
                version: None,
                run: None,
            },
            time: TimeRange {
                start: Some(0),
                end: Some(DAY),
            },
            newest_first: false,
            accept_compression: None,
            limit: 10,
            histogram_buckets: 0,
            include_raw: true,
            filters: vec![],
        };
        let before = logs::query(&store, q.clone())?.records;
        assert_eq!(before.len(), 2);
        assert_eq!(before[0].node_id, 0);
        let r = &before[1];
        assert_eq!(
            (r.node_id, r.version, r.run, r.stream, r.ordinal, r.seq),
            (7, 0, 1, 0, 0, 1)
        );
        assert_eq!((r.level.as_str(), r.message.as_str()), ("WARN", "ready"));
        assert_eq!(r.raw.as_ref().unwrap().last(), Some(&b'\n'));
        archive::maintain(&store, DAY * 2)?;
        assert_eq!(logs::query(&store, q)?.records, before);
        assert!(archive::inventory(&store)?.days.is_empty());
        Ok(())
    }
}
