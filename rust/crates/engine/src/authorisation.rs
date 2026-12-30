//! Materialise the public authority facts independently of operational indexes.
//! A batch forks the published snapshot. Only a committed batch replaces it.
use crate::{Engine, EntityView, Error, Result, series::*};
use datamodel::{
    Record,
    authorisation::{self as auth, Facts, Hash},
    entities::core::{NodeLifecycleStatus, UserStatus},
    materialised::{Acceptance, WriteMetadata},
    operations::CoreView,
    protocols::AuthorisationHead,
    views::Buffer,
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

type Key = (u32, u64);

#[derive(Clone, Debug, Default)]
pub(crate) struct History {
    entries: Arc<BTreeMap<Key, (u64, Hash)>>,
    credentials: Arc<BTreeMap<u64, (u64, Hash)>>,
    sets: Arc<BTreeMap<u64, Arc<Facts>>>,
    heads: Arc<BTreeMap<u64, AuthorisationHead>>,
}

pub(crate) fn relevant(tag: u32) -> bool {
    matches!(
        tag,
        SPACE
            | USER
            | USER_KEY
            | NODE
            | SYSTEM_CONFIG
            | CLUSTER_GRANT
            | CLUSTER_GRANT_TEMPLATE
            | SPACE_GRANT
            | SPACE_GRANT_TEMPLATE
            | SPACE_SERVICE_ACCOUNT
            | CLUSTER_SERVICE_ACCOUNT
    )
}

pub(crate) struct Change {
    key: Key,
    version: u32,
    value: Option<CoreView>,
}

impl Change {
    pub(crate) fn new(tag: u32, id: u64, version: u32, value: Option<CoreView>) -> Self {
        Self {
            key: (tag, id),
            version,
            value,
        }
    }
}

impl History {
    pub(crate) fn head(&self, scope: u64) -> AuthorisationHead {
        self.heads
            .get(&scope)
            .cloned()
            .unwrap_or_else(|| auth::initial(scope))
    }

    fn directory(&self) -> Vec<Hash> {
        std::iter::once(auth::commitment(&self.head(0)))
            .chain(self.heads.range(1..).map(|(_, h)| auth::commitment(h)))
            .collect()
    }

    pub(crate) fn root(&self, retained: Hash) -> Hash {
        auth::core_root(&retained, &self.directory())
    }

    fn put(&mut self, key: Key, next: Option<(u64, Hash)>, changed: &mut BTreeSet<u64>) {
        let previous = self.entries.get(&key).copied();
        if previous == next {
            return;
        }
        let entries = Arc::make_mut(&mut self.entries);
        let sets = Arc::make_mut(&mut self.sets);
        if let Some((scope, _)) = entries.remove(&key) {
            Arc::make_mut(sets.get_mut(&scope).unwrap()).remove(&key);
            changed.insert(scope);
        }
        if let Some((scope, hash)) = next {
            entries.insert(key, (scope, hash));
            Arc::make_mut(sets.entry(scope).or_default()).insert(key, hash);
            changed.insert(scope);
        }
    }

    fn update(&mut self, change: Change, changed: &mut BTreeSet<u64>) {
        let Change {
            key,
            version,
            value,
        } = change;
        let mut scope = 0;
        let mut hash = Sha256::new();
        let mut present = value.is_some();
        match value {
            Some(CoreView::User(u)) => {
                present = matches!(
                    u.status(),
                    UserStatus::Active | UserStatus::RecoveringLocked
                );
                hash.update((u.status() as u32).to_be_bytes());
            }
            Some(CoreView::Node(n)) => {
                present = matches!(
                    n.status(),
                    NodeLifecycleStatus::MemberActive | NodeLifecycleStatus::MemberDraining
                );
                hash.update((n.status() as u32).to_be_bytes());
                hash.update(n.signing_key().as_bytes());
                hash.update(n.reported().wg_public_key());
                hash.update(n.reported().tls_key_fingerprint());
            }
            Some(CoreView::SystemConfig(c)) => {
                if let Some(origin) = c.settings().auth().public_origin() {
                    hash.update(origin.as_bytes());
                } else {
                    present = false;
                }
            }
            Some(CoreView::Whole(v)) => {
                hash.update(version.to_be_bytes());
                hash.update(v.as_bytes());
                match &v {
                    EntityView::SpaceGrant(g) => scope = g.space_id().0,
                    EntityView::SpaceGrantTemplate(g) => scope = g.space_id().map_or(0, |s| s.0),
                    EntityView::SpaceServiceAccount(a) => scope = a.space_id().0,
                    EntityView::UserKey(k) => {
                        let owner = k.user_id();
                        Arc::make_mut(&mut self.credentials)
                            .insert(key.1, (owner, hash.clone().finalize().into()));
                        present = self.entries.contains_key(&(USER, owner));
                    }
                    _ => {}
                }
            }
            None => {
                if key.0 == USER_KEY {
                    Arc::make_mut(&mut self.credentials).remove(&key.1);
                }
            }
            _ => unreachable!("only public authority inputs reach derivation"),
        }
        let was_present = self.entries.contains_key(&key);
        self.put(
            key,
            present.then(|| (scope, hash.finalize().into())),
            changed,
        );
        if key.0 == USER && was_present != present {
            let credentials = self.credentials.clone();
            for (&id, &(owner, digest)) in credentials.iter() {
                if owner == key.1 {
                    self.put((USER_KEY, id), present.then_some((0, digest)), changed);
                }
            }
        }
    }

    pub(crate) fn apply(
        &mut self,
        cluster: &Hash,
        at: &Acceptance,
        changes: impl IntoIterator<Item = Change>,
    ) -> Option<Hash> {
        let mut changed = BTreeSet::new();
        let mut retired = BTreeSet::new();
        for change in changes {
            if change.key.0 == SPACE {
                let space = change.key.1;
                if change.value.is_none() {
                    retired.insert(space);
                } else if !self.heads.contains_key(&space) {
                    Arc::make_mut(&mut self.heads).insert(space, auth::initial(space));
                }
            } else {
                self.update(change, &mut changed);
            }
        }
        let mut previous = BTreeMap::new();
        for scope in changed {
            let old = self.head(scope);
            let state = auth::state(scope, &self.sets[&scope]);
            if state == old.state {
                continue;
            }
            let head = auth::advance(cluster, &old, at.block_seq, at.write_seq, at.time, state);
            previous.insert(scope, old.history);
            Arc::make_mut(&mut self.heads).insert(scope, head);
        }
        for scope in retired {
            Arc::make_mut(&mut self.heads).remove(&scope);
        }
        auth::predecessors(cluster, &previous)
    }

    /// The retained versions contain acceptance metadata, including the original
    /// position within the block. Rebuild in write order, never series order.
    pub(crate) fn restore(engine: &Engine, cluster: &Hash) -> Result<Self> {
        let mut changes = BTreeMap::<u64, (Acceptance, Vec<Change>)>::new();
        for (&(tag, id), &last) in &engine.indexes().entities.versions {
            if !relevant(tag) {
                continue;
            }
            for version in 1..=last {
                let r = engine.db.indexes.keys[&tag]
                    .get(&engine.db.state, &crate::key(id, version))?
                    .ok_or(Error::Chain("missing retained authority input"))?;
                let (meta, payload) = crate::store::element(&r.bytes)?;
                let at = WriteMetadata::decode(meta)?.acceptance;
                let value = payload
                    .map(|bytes| {
                        EntityView::validated(tag, Buffer::from(bytes.to_vec()))
                            .map(|(v, _)| v.core().unwrap())
                    })
                    .transpose()?;
                changes
                    .entry(at.write_seq)
                    .or_insert_with(|| (at, Vec::new()))
                    .1
                    .push(Change::new(tag, id, version, value));
            }
        }
        let mut history = Self::default();
        for (at, batch) in changes.into_values() {
            history.apply(cluster, &at, batch);
        }
        Ok(history)
    }
}

impl Engine {
    pub fn authorisation_head(&self, scope: u64) -> AuthorisationHead {
        self.authorisation.head(scope)
    }

    pub fn authorisation_anchor(&self) -> datamodel::protocols::AuthorisationAnchor {
        datamodel::protocols::AuthorisationAnchor {
            core_history: self.stream(false).hash,
            retained: self.retained_root(false, &BTreeMap::new()),
            directory: self.authorisation.directory(),
            block_seq: self.head().map_or(0, |h| h.block_seq.0),
        }
    }

    pub fn authorisation_evidence(&self, scope: u64) -> Option<auth::Evidence> {
        if self.head().is_none() || (scope != 0 && !self.authorisation.heads.contains_key(&scope)) {
            return None;
        }
        Some(auth::Evidence {
            head: self.authorisation_head(scope),
            anchor: self.authorisation_anchor(),
        })
    }
}

impl crate::verifier::CoreVerifier {
    pub fn authorisation_head(&self, scope: u64) -> AuthorisationHead {
        self.authorisation.head(scope)
    }
}

/// The projection layer checks the viewer's access before supplying any facts.
/// Keep hashes here so changes to unrelated scopes require no record copies.
impl Engine {
    pub fn authorisation_facts(&self, scope: u64) -> Arc<Facts> {
        self.authorisation
            .sets
            .get(&scope)
            .cloned()
            .unwrap_or_default()
    }
}
