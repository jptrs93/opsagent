//! Local and VM test probe. Inspect a copy while a worker is running.
//! The VM harness stops the service before writing fixture samples.
use crc_fast::{CrcAlgorithm, checksum};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::{env, fs, path::PathBuf};
use time::OffsetDateTime;
use worker_store::{Shared, series::*};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let action = args.next().ok_or("missing command")?;
    let dir = PathBuf::from(args.next().ok_or("missing data directory")?);
    let id = dir.join("member/node.id");
    let node = if id.try_exists()? {
        fs::read_to_string(id)?.trim().parse()?
    } else {
        1
    };
    let name = format!("worker-{node}.matdb");
    let copy = tempfile::tempdir()?;
    let path = dir.join(&name);
    if !path.try_exists()? {
        return Err("worker database not created yet".into());
    }
    let metrics = dir.with_file_name(format!(
        "{}-metrics",
        dir.file_name().unwrap().to_string_lossy()
    ));
    let table = |host| {
        if host {
            metrics.join("node")
        } else {
            metrics.clone()
        }
    };
    match action.as_str() {
        "head" => {
            fs::copy(path, copy.path().join(name))?;
            let db = Shared::open(copy.path(), node)?;
            let needle = hex::decode(args.next().unwrap_or_default())?;
            let mut count = 0;
            let mut head = 0;
            db.scan(CORE, |key, frame| -> std::io::Result<()> {
                head = u64::from_be_bytes(key.try_into().unwrap());
                if !needle.is_empty() && frame.windows(needle.len()).any(|w| w == needle) {
                    count += 1;
                }
                Ok(())
            })?;
            println!("{}", serde_json::json!({"head":head,"matches":count}));
        }
        "chunks" => {
            for (kind, root) in [(2, table(false)), (3, table(true))] {
                for entry in fs::read_dir(root)? {
                    let day = entry?.path();
                    if !day.is_dir() || day.ends_with("node") {
                        continue;
                    }
                    for entry in fs::read_dir(&day)? {
                        let manifest = entry?.path();
                        if manifest.extension().is_none_or(|e| e != "manifest") {
                            continue;
                        }
                        let m: serde_json::Value = serde_json::from_slice(&fs::read(manifest)?)?;
                        if m["node_id"] != node {
                            continue;
                        }
                        for f in m["files"].as_array().ok_or("missing files")? {
                            let file = day.join(f["name"].as_str().ok_or("missing name")?);
                            let actual = hex::encode(Sha256::digest(fs::read(&file)?));
                            if f["sha256"] != actual {
                                return Err("archive digest mismatch".into());
                            }
                            println!("{kind} {actual}");
                        }
                    }
                }
            }
        }
        "seed" | "ready" => {
            let _lock = if action == "seed" {
                Some(Shared::open(&dir, node)?)
            } else {
                None
            };
            let today = OffsetDateTime::now_utc().date();
            let day =
                |d: time::Date| format!("{:04}{:02}{:02}.wal", d.year(), d.month() as u8, d.day());
            for name in args {
                let dir = table(match name.as_str() {
                    "run" => false,
                    "node" => true,
                    _ => return Err("unknown metric table".into()),
                });
                let bytes = fs::read(dir.join(day(today)))?;
                let n = u32::from_be_bytes(bytes.get(..4).ok_or("empty WAL")?.try_into()?) as usize;
                let mut payload = bytes.get(4..4 + n).ok_or("partial frame")?;
                if prost::encoding::decode_varint(&mut payload)? != 8 {
                    return Err("expected metric time".into());
                }
                let stamp = prost::encoding::decode_varint(&mut payload)?;
                if action == "ready" {
                    continue;
                }
                // Only change field 1 (time). Keep all sample fields intact.
                let mut body = vec![8];
                prost::encoding::encode_varint(stamp - 2 * 86_400_000, &mut body);
                body.extend(payload);
                let crc = checksum(CrcAlgorithm::Crc32Iscsi, &body) as u32;
                let mut file = fs::File::options()
                    .append(true)
                    .create(true)
                    .open(dir.join(day(today - time::Duration::days(2))))?;
                file.write_all(&(body.len() as u32).to_be_bytes())?;
                file.write_all(&body)?;
                file.write_all(&crc.to_be_bytes())?;
            }
        }
        _ => return Err("expected head, chunks, ready or seed".into()),
    }
    Ok(())
}
