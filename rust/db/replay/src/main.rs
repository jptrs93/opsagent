mod entity;
mod log;
mod reads;
mod retention;
mod sqlite;

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use datamodel::storage::StateFacts;
use matstate::{Database, PageSize, SeriesSpec};

use crate::entity::Element;
use crate::log::{Block, Log};
use crate::reads::Compacting;
use crate::retention::{Prune, Rule};
use crate::sqlite::{Case, Table};

const USAGE: &str = "usage: replay <primary.db or file.blocks> <directory for the files> <page size in bytes> <times the log is written> [--retention-days=<days>] [--compact] [<run>...]";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().collect();
    let [_, database, out_dir, page_bytes, repeats, rest @ ..] = &args[..] else {
        return Err(USAGE.into());
    };
    let (options, only): (Vec<&String>, Vec<&String>) =
        rest.iter().partition(|argument| argument.starts_with("--"));
    let (mut retention_days, mut compact) = (None, false);
    for option in options {
        if option == "--compact" {
            compact = true;
        } else {
            let days = option.strip_prefix("--retention-days=").ok_or(USAGE)?;
            retention_days = Some(days.parse::<f64>()?);
        }
    }
    let after_writes = match retention_days {
        Some(_) => "after the writes and their prunes",
        None => "before the prunes",
    };
    let runs = |name: &str| only.is_empty() || only.iter().any(|run| *run == name);
    let page_bytes: u32 = page_bytes.parse()?;
    let out_dir = Path::new(out_dir);
    let log = Log::read(database, repeats.parse()?)?;
    println!(
        "log: {} blocks, {} elements of {} entity types, {} bytes of metadata and values",
        log.block_count(),
        log.element_count(),
        log.series(),
        log.payload_bytes * log.repeats
    );

    let matstate_runs = [
        ("matstate", 1, 1),
        ("matstate-10", 10, 1),
        ("matstate-100", 100, 1),
        ("matstate-sync-100", 1, 100),
        ("matstate-sync-200", 1, 200),
    ];
    for (name, blocks_a_write, writes_a_sync) in matstate_runs {
        if !runs(name) {
            continue;
        }
        let state_file = out_dir.join(format!("state-{name}.mat"));
        let (time, bytes) = replay_matstate(
            &state_file,
            page_bytes,
            blocks_a_write,
            writes_a_sync,
            retention_days,
            compact,
            &log,
        )?;
        let cadence = if writes_a_sync == 1 {
            "a sync a write".to_string()
        } else {
            format!("a sync every {writes_a_sync} writes")
        };
        println!(
            "matstate, a write of {blocks_a_write} blocks and {cadence}: wrote in {time:.2?}, file of {bytes} bytes {after_writes}"
        );
    }
    let sqlite_runs = [
        ("sqlite-fullfsync", "FULL", true, Table::RowId, 1),
        ("sqlite-fsync", "FULL", false, Table::RowId, 1),
        ("sqlite-normal", "NORMAL", true, Table::RowId, 1),
        ("sqlite-fullfsync-keyed", "FULL", true, Table::Keyed, 1),
        ("sqlite-normal-keyed", "NORMAL", true, Table::Keyed, 1),
        ("sqlite-fullfsync-10", "FULL", true, Table::RowId, 10),
        ("sqlite-fullfsync-100", "FULL", true, Table::RowId, 100),
        ("sqlite-fullfsync-keyed-10", "FULL", true, Table::Keyed, 10),
        (
            "sqlite-fullfsync-keyed-100",
            "FULL",
            true,
            Table::Keyed,
            100,
        ),
    ];
    for (name, synchronous, full_sync, table, blocks_a_write) in sqlite_runs {
        if !runs(name) {
            continue;
        }
        let file = out_dir.join(format!("state-{name}.sqlite"));
        let case = Case {
            synchronous,
            full_sync,
            table,
            blocks_a_write,
        };
        let (time, bytes) = sqlite::replay(&file, page_bytes, &case, retention_days, &log)?;
        let sync = if full_sync { "F_FULLFSYNC" } else { "fsync" };
        let form = match table {
            Table::RowId => "a table by rowid",
            Table::Keyed => "a table by key without rowid",
        };
        let pooled = match blocks_a_write {
            1 => String::new(),
            blocks => format!(", a transaction of {blocks} blocks"),
        };
        let after_writes = match (retention_days, table) {
            (None, _) => "before its indexes",
            (Some(_), Table::RowId) => "after the writes and their prunes, with its index by key",
            (Some(_), Table::Keyed) => {
                "after the writes and their prunes, before its index by number"
            }
        };
        println!(
            "sqlite, {form}, WAL, checksums, synchronous {synchronous}, {sync}{pooled}: wrote in {time:.2?}, file of {bytes} bytes {after_writes}"
        );
    }
    Ok(())
}

fn replay_matstate(
    file: &Path,
    page_bytes: u32,
    blocks_a_write: usize,
    writes_a_sync: usize,
    retention_days: Option<f64>,
    compact: bool,
    log: &Log,
) -> Result<(Duration, u64), Box<dyn Error>> {
    let page_size = PageSize::new(page_bytes).ok_or("a page size of 0")?;
    let table = log.entity_types().map(|id| SeriesSpec {
        id,
        key_length: entity::KEY_LENGTH + if log.repeated_versions(id) { 8 } else { 0 },
    });
    let table: Vec<SeriesSpec> = table.collect();
    let mut db = Database::create(file, page_size, &table)?;
    let mut rule = Rule::new(log, retention_days);
    let mut compacting = compact.then(Compacting::new);
    let mut positions = entity::Positions::default();
    let (mut time, mut pruning) = (Duration::ZERO, Duration::ZERO);
    let mut commits = 0;
    for repeat in 0..log.repeats {
        for batch in log.batches(repeat, blocks_a_write)? {
            let batch = batch?;
            let writes = batch.chunks(blocks_a_write);
            let writes = writes.map(|blocks| (blocks, rule.due(blocks)));
            let writes: Vec<(&[Block], Vec<Prune>)> = writes.collect();
            let started = Instant::now();
            for (blocks, due) in &writes {
                let mut write = db.begin_write();
                let started_batch = Instant::now();
                entity::apply(&mut write, blocks, due, &mut positions)?;
                if !due.is_empty() {
                    pruning += started_batch.elapsed();
                }
                let last = blocks.last().expect("a block of a write");
                write.commit(entity::state_facts(&last.meta))?;
                if let Some(compacting) = &mut compacting {
                    compacting.after_commit(&mut db)?;
                }
                commits += 1;
                if commits % writes_a_sync == 0 {
                    db.sync()?;
                }
            }
            time += started.elapsed();
        }
    }
    let started = Instant::now();
    db.sync()?;
    time += started.elapsed();
    let state = &db.state;
    println!(
        "matstate: {} pages of {page_bytes} bytes, {} free, root {}",
        state.file.page_count, state.free.free_count, state.root_seq
    );
    let retains = rule.retains();
    if retains {
        println!(
            "matstate: {} (timing includes adds in batches with prunes)",
            rule.report(pruning)
        );
    }
    if let Some(compacting) = &compacting {
        println!("matstate: {}", compacting.report("the writes"));
    }
    let pruned = rule.pruned;
    let last_root = (state.root_seq, state.facts.clone());
    drop(db);
    let bytes = std::fs::metadata(file)?.len();

    let started = Instant::now();
    let mut db = Database::open(file, page_size, &table)?;
    let state = &db.state;
    println!(
        "matstate: opened again, with an index of {} keys made in memory, in {:.2?}",
        db.indexes
            .values()
            .map(|index| index.entries.len())
            .sum::<usize>(),
        started.elapsed()
    );
    assert_eq!(
        (state.root_seq, &state.facts),
        (last_root.0, &last_root.1),
        "the root after the open"
    );
    let facts = StateFacts::decode(&state.facts).expect("the facts of the state");
    assert_eq!(facts.block, log.last_meta());
    assert_eq!(state.series.len(), log.series(), "the series");
    let roots = || state.series.keys().flat_map(|&id| state.chunks(id));
    let data_pages: usize = roots().map(|r| r.pages().len()).sum();
    let blob_bytes: u64 = roots().map(|r| r.byte_length()).sum();
    let inline: usize = roots().map(|r| r.inline().len()).sum();
    let metadata = state.cache.pages.len();
    let largest = state
        .series
        .keys()
        .map(|&id| state.chunks(id).count())
        .max()
        .unwrap();
    println!(
        "matstate: {} chunks ({largest} in largest series), {blob_bytes} bytes, {data_pages} data pages, {inline} inline bytes and {metadata} metadata pages",
        roots().count()
    );

    let (started, mut compared) = (Instant::now(), Duration::ZERO);
    for entity_type in log.entity_types() {
        let mut ahead = log.ahead(entity_type);
        let mut held = pruned.held_from(entity_type, 0);
        for records in db.scan(entity_type) {
            let records = records?;
            let elements: Vec<Element> = records.iter().map(entity::element).collect();
            let comparing = Instant::now();
            for (record, element) in records.iter().zip(&elements) {
                let position = held.next().expect("a record past the last element");
                let expected = ahead.element(position)?;
                let number = positions.number(entity_type, position);
                assert_eq!(record.number, number, "the number of {:?}", expected.key);
                assert!(*element == expected, "the element of {:?}", expected.key);
            }
            compared += comparing.elapsed();
        }
        assert!(
            held.next().is_none(),
            "an element of {entity_type} not read"
        );
        let held = pruned.count_of(entity_type, true);
        assert_eq!(state.series[&entity_type].records, held);
    }
    println!(
        "matstate: read every element back in {:.2?}",
        started.elapsed() - compared
    );

    let mut store = reads::MatStore {
        positions,
        db: &mut db,
        compacting: compact.then(Compacting::new),
    };
    reads::run("matstate", &mut store, log, pruned, retains)?;
    if let Some(compacting) = store.compacting.filter(|_| !retains) {
        let of = "the prunes after the writes";
        println!("matstate: {}", compacting.report(of));
    }
    let started = Instant::now();
    let state = &db.state;
    for entity_type in log.entity_types() {
        let mut hash = None;
        for records in db.scan(entity_type) {
            let records = records?;
            let elements: Vec<Element> = records.iter().map(entity::element).collect();
            hash = Some(entity::extend_group_hash(hash.as_ref(), &elements));
        }
        let facts = state.head(entity_type).facts_view();
        let stated = entity::series_facts(facts).group_hash;
        assert!(stated == hash, "the set hash of the series {entity_type}");
    }
    println!(
        "matstate: the set hash of every series is the hash of the elements it holds, computed in {:.2?}",
        started.elapsed()
    );
    let roots = state.series.keys().flat_map(|&id| state.chunks(id));
    let dead_bytes: u64 = roots.map(|c| c.dead_bytes()).sum();
    println!(
        "matstate: {} pages after the prunes, {} free, {dead_bytes} bytes of dead records",
        state.file.page_count, state.free.free_count
    );
    Ok((time, bytes))
}
