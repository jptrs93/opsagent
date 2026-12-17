//! Converts the Go worker state of a data directory and prints the statuses
//! the Rust worker now holds, one JSON object a line.
//! usage: go-worker <data directory> [<node id>]
use std::path::Path;
use worker_store::{Shared, series::REPORTS};

fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<String> = std::env::args().collect();
    let data = Path::new(
        args.get(1)
            .ok_or("usage: go-worker <data directory> [<node id>]")?,
    );
    let adopted = worker_migration::adopt_identity(data)?;
    let node = match args.get(2) {
        Some(node) => node.parse()?,
        None => adopted.ok_or("the directory names no node, give the node id")?,
    };
    let imported = worker_migration::import(data, node)?;
    eprintln!(
        "node {node}: identity adopted: {}, statuses imported: {}, log files imported: {}, log markers imported: {}",
        adopted.is_some(),
        imported.statuses,
        imported.log_files,
        imported.log_markers
    );
    let store = Shared::open(data, node)?;
    for record in store.records(REPORTS, &[])? {
        let status: serde_json::Value = serde_json::from_slice(&record.bytes)?;
        println!(
            "{}",
            serde_json::json!({
                "instance": u64::from_be_bytes(record.key[..8].try_into().unwrap()),
                "version": u32::from_be_bytes(record.key[8..].try_into().unwrap()),
                "status": status,
            })
        );
    }
    Ok(())
}
