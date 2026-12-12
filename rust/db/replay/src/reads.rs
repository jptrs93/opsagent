use std::collections::BTreeSet;
use std::error::Error;
use std::time::{Duration, Instant};

use matstate::{Compacted, Database, DeadShare};

use crate::entity::{self, Element, ElementKey};
use crate::log::Log;
use crate::retention::Pruned;

const LOOKUPS: u64 = 1000;
const LONGEST: usize = 10;
const SCAN_SHARES: [u64; 3] = [10, 100, 1000];
const PRUNED_VERSIONS: u64 = 1000;
const PRUNED_ENTITIES: u64 = 200;

pub(crate) trait Store {
    fn by_key(&mut self, entity_type: u32, key: &ElementKey) -> Answer<Option<Element>>;
    fn newest(&mut self, entity_type: u32, entity_id: u64) -> Answer<Option<Element>>;
    fn history(&mut self, entity_type: u32, entity_id: u64) -> Answer<Vec<Element>>;
    fn numbered_from(&mut self, entity_type: u32, number: u64) -> Answer<Vec<Element>>;
    fn every(&mut self, entity_type: u32, each: &mut Each<'_>) -> Answer<()>;
    fn prune_version(&mut self, entity_type: u32, key: &ElementKey) -> Answer<()>;
    fn prune_entity(&mut self, entity_type: u32, entity_id: u64) -> Answer<()>;
}

pub(crate) type Answer<T> = Result<T, Box<dyn Error>>;
pub(crate) type Each<'a> = dyn FnMut(Vec<Element>) -> Answer<()> + 'a;

#[derive(Debug)]
struct Asked {
    entity_type: u32,
    position: u64,
    element: Element,
}

pub(crate) fn run(
    name: &str,
    store: &mut dyn Store,
    log: &Log,
    mut pruned: Pruned,
    retains: bool,
) -> Result<(), Box<dyn Error>> {
    let chosen = chosen(&pruned, true, 11, LOOKUPS);
    let asked = chosen.iter().map(|&(entity_type, position)| {
        Ok(Asked {
            entity_type,
            position,
            element: log.element(entity_type, position)?,
        })
    });
    let asked: Vec<Asked> = asked.collect::<Answer<_>>()?;
    let held_versions = |asked: &Asked| {
        let mut versions = log.version_keys(asked.entity_type, asked.position);
        versions.retain(|&(position, _)| pruned.holds(asked.entity_type, position));
        versions
    };
    let written_once = |asked: &&Asked| {
        let same_key = |(_, key): &&(u64, ElementKey)| *key == asked.element.key;
        held_versions(asked).iter().filter(same_key).count() == 1
    };

    let by_key: Vec<&Asked> = asked.iter().filter(written_once).collect();
    let started = Instant::now();
    let mut found = Vec::with_capacity(by_key.len());
    for asked in &by_key {
        found.push(store.by_key(asked.entity_type, &asked.element.key)?);
    }
    let time = started.elapsed();
    for (asked, found) in by_key.iter().zip(&found) {
        assert!(
            found.as_ref() == Some(&asked.element),
            "{:?}",
            asked.element.key
        );
    }
    report(name, "lookups by key", by_key.len(), by_key.len(), time);

    let started = Instant::now();
    let mut found = Vec::with_capacity(asked.len());
    for asked in &asked {
        found.push(store.newest(asked.entity_type, asked.element.key.entity_id)?);
    }
    let time = started.elapsed();
    for (asked, found) in asked.iter().zip(&found) {
        let versions = held_versions(asked);
        let newest = versions.iter().max_by_key(|(_, key)| key.version);
        let (newest, _) = newest.expect("a version of an entity that was written");
        let newest = log.element(asked.entity_type, *newest)?;
        assert!(
            found.as_ref() == Some(&newest),
            "the newest of {:?}",
            asked.element.key
        );
    }
    report(
        name,
        "lookups of the newest version of an entity",
        asked.len(),
        asked.len(),
        time,
    );

    let (time, read, _) = histories(store, log, &pruned, &chosen)?;
    report(
        name,
        "reads of every version of an entity",
        chosen.len(),
        read,
        time,
    );

    let longest = log.longest(LONGEST, |entity_type, position| {
        pruned.holds(entity_type, position)
    });
    let (time, read, most) = histories(store, log, &pruned, &longest)?;
    report(
        name,
        &format!(
            "reads of every version of the entities with the longest histories (the longest {most})"
        ),
        longest.len(),
        read,
        time,
    );

    scan(name, store, log, &pruned)?;
    if retains {
        println!("{name}: no prunes after the writes, the retention rule made them in the writes");
        absent(name, store, log, &pruned)?;
    } else {
        prune(name, store, log, &mut pruned)?;
    }
    compare(name, store, log, &pruned)
}

fn scan(
    name: &str,
    store: &mut dyn Store,
    log: &Log,
    pruned: &Pruned,
) -> Result<(), Box<dyn Error>> {
    let mut scans = Vec::new();
    for entity_type in log.entity_types() {
        let elements = log.elements(entity_type);
        for share in SCAN_SHARES {
            let from = elements - elements / share;
            if from < elements {
                scans.push((entity_type, from));
            }
        }
    }
    let (mut time, mut read) = (Duration::ZERO, 0);
    for &(entity_type, from) in &scans {
        let started = Instant::now();
        let found = store.numbered_from(entity_type, from + 1)?;
        time += started.elapsed();
        let mut ahead = log.ahead(entity_type);
        let mut held = pruned.held_from(entity_type, from);
        for element in &found {
            let position = held.next().expect("an element past the last");
            let expected = ahead.element(position)?;
            assert!(*element == expected, "{:?}", expected.key);
        }
        assert!(held.next().is_none(), "the scan of {entity_type}");
        read += found.len();
    }
    report(
        name,
        "scans of a series from a record number",
        scans.len(),
        read,
        time,
    );
    Ok(())
}

fn absent(
    name: &str,
    store: &mut dyn Store,
    log: &Log,
    pruned: &Pruned,
) -> Result<(), Box<dyn Error>> {
    let mut absent = 0;
    for (entity_type, position) in chosen(pruned, false, 53, LOOKUPS) {
        let key = log.key(entity_type, position);
        let mut of_key = log.positions_of_key(entity_type, &key);
        if of_key.any(|position| pruned.holds(entity_type, position)) {
            continue;
        }
        assert!(store.by_key(entity_type, &key)?.is_none(), "{key:?}");
        absent += 1;
    }
    println!("{name}: {absent} keys of pruned elements looked up, none found");
    Ok(())
}

fn prune(
    name: &str,
    store: &mut dyn Store,
    log: &Log,
    pruned: &mut Pruned,
) -> Result<(), Box<dyn Error>> {
    let of_entity = |(entity_type, position): (u32, u64)| {
        let entity_id = log.key(entity_type, position).entity_id;
        (entity_type, entity_id)
    };
    let entities = chosen(pruned, true, 131, PRUNED_ENTITIES);
    let entities: BTreeSet<(u32, u64)> = entities.into_iter().map(of_entity).collect();
    let mut versions = BTreeSet::new();
    for (entity_type, position) in chosen(pruned, true, 97, PRUNED_VERSIONS) {
        let key = log.key(entity_type, position);
        if !entities.contains(&(entity_type, key.entity_id)) {
            versions.insert((entity_type, key.entity_id, key.version));
        }
    }
    let mut pruned_of_versions = 0;
    let mut pruned_of_entities = 0;
    for entity_type in log.entity_types() {
        for position in 0..log.elements(entity_type) {
            let key = log.key(entity_type, position);
            if entities.contains(&(entity_type, key.entity_id)) {
                pruned_of_entities += 1;
            } else if versions.contains(&(entity_type, key.entity_id, key.version)) {
                pruned_of_versions += 1;
            } else {
                continue;
            }
            pruned.mark(entity_type, position);
        }
    }

    let started = Instant::now();
    for (entity_type, entity_id, version) in &versions {
        let key = ElementKey {
            entity_id: *entity_id,
            version: *version,
        };
        store.prune_version(*entity_type, &key)?;
    }
    report(
        name,
        "prunes of a version",
        versions.len(),
        pruned_of_versions,
        started.elapsed(),
    );
    let started = Instant::now();
    for &(entity_type, entity_id) in &entities {
        store.prune_entity(entity_type, entity_id)?;
    }
    report(
        name,
        "prunes of an entity with its versions",
        entities.len(),
        pruned_of_entities,
        started.elapsed(),
    );
    for (entity_type, entity_id, version) in &versions {
        let key = ElementKey {
            entity_id: *entity_id,
            version: *version,
        };
        assert!(store.by_key(*entity_type, &key)?.is_none(), "{key:?}");
    }
    for &(entity_type, entity_id) in &entities {
        assert!(store.newest(entity_type, entity_id)?.is_none());
        assert!(store.history(entity_type, entity_id)?.is_empty());
    }
    Ok(())
}

fn compare(
    name: &str,
    store: &mut dyn Store,
    log: &Log,
    pruned: &Pruned,
) -> Result<(), Box<dyn Error>> {
    let (started, mut compared) = (Instant::now(), Duration::ZERO);
    let mut read = 0;
    for entity_type in log.entity_types() {
        let mut ahead = log.ahead(entity_type);
        let mut held = pruned.held_from(entity_type, 0);
        store.every(entity_type, &mut |found| {
            let comparing = Instant::now();
            for element in &found {
                let position = held.next().expect("an element past the last");
                let expected = ahead.element(position)?;
                assert!(*element == expected, "{:?}", expected.key);
            }
            read += found.len();
            compared += comparing.elapsed();
            Ok(())
        })?;
        let comparing = Instant::now();
        assert!(
            held.next().is_none(),
            "an element of {entity_type} not read"
        );
        compared += comparing.elapsed();
    }
    println!(
        "{name}: every element read after the prunes and compared in {:.2?}, {read} elements",
        started.elapsed() - compared
    );
    Ok(())
}

fn chosen(pruned: &Pruned, held: bool, seed: u64, count: u64) -> Vec<(u32, u64)> {
    let total = pruned.count(held);
    if total == 0 {
        return Vec::new();
    }
    let mut random: u64 = seed;
    let chosen = (0..count).map(|_| {
        random = random
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        pruned.nth(held, (random >> 11) % total)
    });
    chosen.collect()
}

fn histories(
    store: &mut dyn Store,
    log: &Log,
    pruned: &Pruned,
    chosen: &[(u32, u64)],
) -> Answer<(Duration, usize, usize)> {
    let (mut time, mut read, mut most) = (Duration::ZERO, 0, 0);
    for &(entity_type, position) in chosen {
        let versions = log.version_keys(entity_type, position).into_iter();
        let held = versions.filter(|&(position, _)| pruned.holds(entity_type, position));
        let versions = held.map(|(position, _)| log.element(entity_type, position));
        let versions: Vec<Element> = versions.collect::<std::io::Result<_>>()?;
        let entity_id = log.key(entity_type, position).entity_id;
        let started = Instant::now();
        let found = store.history(entity_type, entity_id)?;
        time += started.elapsed();
        assert!(
            found == versions,
            "the versions of {entity_type} {entity_id}"
        );
        read += found.len();
        most = most.max(found.len());
    }
    Ok((time, read, most))
}

fn report(name: &str, what: &str, asked: usize, read: usize, time: Duration) {
    let each = time / asked.max(1) as u32;
    println!("{name}: {asked} {what} in {time:.2?}, {each:.2?} each, {read} elements");
}

#[derive(Debug)]
pub(crate) struct Compacting {
    strategy: DeadShare,
    done: Compacted,
    time: Duration,
}

impl Compacting {
    pub(crate) fn new() -> Self {
        Self {
            strategy: DeadShare::default(),
            done: Compacted::default(),
            time: Duration::ZERO,
        }
    }

    pub(crate) fn after_commit(&mut self, db: &mut Database) -> Result<(), matstate::Error> {
        let started = Instant::now();
        let done = db.compact(&mut self.strategy)?;
        self.time += started.elapsed();
        self.done.steps += done.steps;
        self.done.chunks_read += done.chunks_read;
        self.done.chunks_written += done.chunks_written;
        self.done.bytes_given_back += done.bytes_given_back;
        Ok(())
    }

    pub(crate) fn report(&self, of: &str) -> String {
        let Compacted {
            steps,
            chunks_read,
            chunks_written,
            bytes_given_back,
        } = self.done;
        format!(
            "{steps} steps of compaction in {:.2?} of {of}, {chunks_read} chunks read, {chunks_written} written, {bytes_given_back} bytes given back",
            self.time
        )
    }
}

#[derive(Debug)]
pub(crate) struct MatStore<'a> {
    pub(crate) positions: entity::Positions,
    pub(crate) db: &'a mut Database,
    pub(crate) compacting: Option<Compacting>,
}

impl MatStore<'_> {
    fn pruned(
        &mut self,
        prune: impl FnOnce(&mut matstate::Write<'_>) -> Result<(), matstate::Error>,
    ) -> Answer<()> {
        let facts = self.db.state.facts.clone();
        let mut write = self.db.begin_write();
        prune(&mut write)?;
        write.commit(facts)?;
        if let Some(compacting) = &mut self.compacting {
            compacting.after_commit(self.db)?;
        }
        self.db.sync()?;
        Ok(())
    }
}

impl Store for MatStore<'_> {
    fn by_key(&mut self, entity_type: u32, key: &ElementKey) -> Answer<Option<Element>> {
        let record = self.db.indexes[&entity_type].last(&self.db.state, &key.bytes())?;
        Ok(record.as_ref().map(entity::element))
    }

    fn newest(&mut self, entity_type: u32, entity_id: u64) -> Answer<Option<Element>> {
        let record =
            self.db.indexes[&entity_type].last(&self.db.state, &entity_id.to_be_bytes())?;
        Ok(record.as_ref().map(entity::element))
    }

    fn history(&mut self, entity_type: u32, entity_id: u64) -> Answer<Vec<Element>> {
        let records =
            self.db.indexes[&entity_type].prefix(&self.db.state, &entity_id.to_be_bytes())?;
        Ok(records.iter().map(entity::element).collect())
    }

    fn numbered_from(&mut self, entity_type: u32, number: u64) -> Answer<Vec<Element>> {
        let first = self.positions.number(entity_type, number - 1);
        let records = self.db.indexes[&entity_type].range(&self.db.state, first, u64::MAX)?;
        Ok(records.iter().map(entity::element).collect())
    }

    fn every(&mut self, entity_type: u32, each: &mut Each<'_>) -> Answer<()> {
        for records in self.db.scan(entity_type) {
            each(records?.iter().map(entity::element).collect())?;
        }
        Ok(())
    }

    fn prune_version(&mut self, entity_type: u32, key: &ElementKey) -> Answer<()> {
        self.pruned(|write| entity::prune_version(write, entity_type, key))
    }

    fn prune_entity(&mut self, entity_type: u32, entity_id: u64) -> Answer<()> {
        self.pruned(|write| entity::prune_entity(write, entity_type, entity_id))
    }
}
