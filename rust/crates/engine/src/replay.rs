//! Reproduce accepted events without re-running producers or appending to
//! the log. Signature verification belongs to the owner of the tenant log.
use crate::{Engine, EntityView, Error, Result, WriteContext, delta::Delta, operations::system};
use datamodel::{
    block::{AuthorKind, Block, EventHeaderSession, Mutation, MutationKind, WriteEvent},
    block_codec::decode_block,
    control::WriteTrust,
    entities::core::{Node, User, UserStatus},
    operation_id::client,
    views::core::SchedulingPlacementView,
};

impl Engine {
    /// Rebuild a new state file from an authenticated log starting at
    /// genesis. The returned file has a durable root at the end of the log.
    pub fn rebuild<'a>(
        path: impl AsRef<std::path::Path>,
        page: matstate::PageSize,
        log: impl IntoIterator<Item = &'a Block>,
    ) -> Result<Self> {
        let mut engine = Self::create(path, page)?;
        engine.catch_up(log)?;
        engine.sync()?;
        Ok(engine)
    }

    /// Check the next block against this state without publishing it.
    pub fn verify_next(&mut self, block: &Block) -> Result<()> {
        self.reproduce(block, false)
    }

    /// Apply one authenticated block to this materialisation.
    pub fn replay(&mut self, block: &Block) -> Result<()> {
        self.reproduce(block, true)
    }

    pub fn replay_encoded(&mut self, bytes: &[u8]) -> Result<()> {
        self.replay(&decode_block(bytes)?)
    }

    /// A log starting at the durable head (inclusive), or at genesis for
    /// an empty store. Check the anchor before advancing past it.
    pub fn catch_up<'a>(&mut self, log: impl IntoIterator<Item = &'a Block>) -> Result<usize> {
        let mut blocks = log.into_iter();
        if let Some(head) = self.head() {
            let anchor = blocks.next().ok_or(Error::Chain("missing log anchor"))?;
            if (anchor.block_seq, anchor.epoch, anchor.time, &anchor.seal)
                != (head.block_seq, head.epoch, head.time, &head.seal)
            {
                return Err(Error::Chain("log diverges from materialised head"));
            }
        }
        let mut count = 0;
        for block in blocks {
            self.replay(block)?;
            count += 1;
        }
        Ok(count)
    }

    /// Seal events as the next block of this materialisation, as the
    /// converter of another history states them. The authors and the laws
    /// of the events are not checked, and the block has no signature. A
    /// control decision among them advances the control state by the laws
    /// of its changes, without its authority.
    pub fn restate(&mut self, epoch: u64, time: i64, writes: &[WriteEvent]) -> Result<Block> {
        assert!(
            !self.has_pending_writes(),
            "restate a block between blocks of this writer"
        );
        let mut open = self.open_block(epoch, time)?;
        open.replay_writes(writes, false)?;
        open.finish_restated()
    }

    fn reproduce(&mut self, block: &Block, apply: bool) -> Result<()> {
        assert!(
            !self.has_pending_writes(),
            "replay a block between blocks of this writer"
        );
        self.replay.check_block(block)?;
        let mut open = self.open_block(block.epoch, block.time)?;
        if open.seq != block.block_seq.0 {
            return Err(Error::Chain("unexpected block sequence"));
        }
        open.replay_writes(&block.writes, true)?;
        open.finish_replay(block, apply)
    }
}

impl WriteContext<'_> {
    // Historical trusted read revocations named a bearer on the header.
    // A legacy agent acted as the owner and could only close its own bearer.
    fn check_legacy_session_revoke(
        &self,
        event: &WriteEvent,
        session: &EventHeaderSession,
    ) -> Result<()> {
        let h = &event.header;
        let historical = match (h.operation_id, session) {
            (
                client::REVOKE_SESSION | client::REVOKE_AGENT_SESSION,
                EventHeaderSession::UserSessionId(_),
            ) => true,
            (client::REVOKE_AGENT_SESSION, EventHeaderSession::AgentSessionId(id)) => {
                *id == event.mutations[0].header.entity_id
            }
            _ => false,
        };
        if historical
            && h.author_kind == AuthorKind::User
            && event.signature.is_none()
            && self.write_trust() == WriteTrust::TrustedLeader
        {
            return Ok(());
        }
        Err(Error::Denied)
    }

    fn write_trust(&self) -> WriteTrust {
        self.verified().state.verification.value.write_trust
    }

    // Signed recovery only changes core credentials. The leader must include
    // every necessary cleanup mutation in the immediately following write.
    fn replay_recovery(&self, event: &WriteEvent, next: Option<&WriteEvent>) -> Result<()> {
        if event.signature.is_none() {
            return if self.write_trust() == WriteTrust::VerifiedWrites {
                Err(Error::Denied)
            } else {
                Ok(())
            };
        }
        let user = crate::verifier::recovery_user(&datamodel::wire::CoreEvent::from_full(event))?;
        if event.touches_reported() {
            return Err(Error::Denied);
        }
        let changes = self.recovery_cleanup(user)?;
        let cleanup = next.filter(|e| e.header.operation_id == system::END_SESSIONS);
        if changes.is_empty() && cleanup.is_none() {
            return Ok(());
        }
        let e = cleanup.ok_or(Error::Denied)?;
        self.require_leader_statement(&e.header, e.signature.is_some())?;
        if e.header.author_time != self.time()
            || e.header.nonce.is_some()
            || changes
                .into_iter()
                .map(Mutation::from)
                .ne(e.mutations.iter().cloned())
        {
            return Err(Error::Denied);
        }
        Ok(())
    }

    fn replay_account_changes(
        &self,
        event: &WriteEvent,
        delta: &Delta,
        next: Option<&WriteEvent>,
    ) -> Result<()> {
        use crate::series::{USER, USER_PROFILE};
        let h = &event.header;
        match h.operation_id {
            client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN => {
                self.replay_recovery(event, next)?
            }
            system::END_SESSIONS if self.write_trust() == WriteTrust::VerifiedWrites => {
                if !self.prepared_writes().last().is_some_and(|e| {
                    e.signature.is_some()
                        && matches!(
                            e.header.operation_id,
                            client::REDEEM_RECOVERY | client::RECOVER_ROOT_ADMIN
                        )
                }) {
                    return Err(Error::Denied);
                }
                // replay_recovery checked this complete write against the preceding state.
                return Ok(());
            }
            _ => {}
        }
        if h.operation_id == client::REDEEM_RECOVERY
            && let Some(EntityView::UserRecovery(r)) = &delta.items[0].value
        {
            let user = self.view().require_view::<User>(r.user_id())?;
            if event.signature.is_some()
                || user.unredacted().status() != UserStatus::RecoveringLocked
            {
                return Err(Error::Denied);
            }
        }
        for item in &delta.items {
            if let Some(EntityView::UserProfile(profile)) = &item.value {
                if item.header.kind == MutationKind::Update {
                    if h.operation_id != client::ENTITY_WRITES {
                        return Err(Error::Denied);
                    }
                    let Some(EntityView::UserProfile(old)) =
                        self.current_view(USER_PROFILE, item.header.entity_id)?
                    else {
                        return Err(Error::Denied);
                    };
                    self.check_rename(h, &old, profile)?;
                }
                crate::validation::validate_change(item)?;
            }
        }
        if !matches!(
            h.operation_id,
            client::ENTITY_WRITES | client::USER_APPROVAL | client::REDEEM_RECOVERY
        ) && !(h.operation_id == client::RECOVER_ROOT_ADMIN && event.signature.is_some())
        {
            return Ok(());
        }
        for item in delta
            .items
            .iter()
            .filter(|item| item.header.entity_type == USER)
        {
            let Some(EntityView::User(new)) = item.value.as_ref() else {
                return Err(Error::Denied);
            };
            let Some(EntityView::User(old)) = self.current_view(USER, item.header.entity_id)?
            else {
                return Err(Error::Denied);
            };
            if h.operation_id == client::ENTITY_WRITES
                || old.redacted() != new.redacted()
                || old.unredacted().invite() != new.unredacted().invite()
            {
                return Err(Error::Denied);
            }
        }
        Ok(())
    }

    fn replay_node_profiles(&self, event: &WriteEvent, delta: &Delta) -> Result<()> {
        use crate::series::NODE;
        if event.header.operation_id == client::ENTITY_WRITES {
            return Ok(());
        }
        for item in &delta.items {
            if item.header.entity_type == NODE
                && let Some(EntityView::Node(new)) = &item.value
                && let Some(EntityView::Node(old)) =
                    self.current_view(NODE, item.header.entity_id)?
            {
                crate::hold(
                    old.redacted().profile() == new.redacted().profile(),
                    &crate::law::NODE_PROFILE_FROM_ENTITY_WRITE,
                )?;
            }
        }
        Ok(())
    }

    // bound_node answers with a node of this block first, so the holder of
    // a principal is read before the write is staged.
    fn replay_node_laws(&self, delta: &Delta, control: bool) -> Result<()> {
        use crate::{law, series::NODE};
        let state = &self.verified().state;
        let mut bound = std::collections::BTreeSet::new();
        for (&(_, id), &at) in delta.last.range((NODE, 0)..=(NODE, u64::MAX)) {
            let Some(EntityView::Node(node)) = &delta.items[at].value else {
                continue;
            };
            let node = node.unredacted();
            if let Some(principal) = crate::validation::node_principal(state, &node) {
                let holder = self.bound_node(principal);
                crate::hold(
                    bound.insert(principal)
                        && holder.is_none_or(|held| delta.last.contains_key(&(NODE, held))),
                    &law::NODE_ONE_NODE_PER_PRINCIPAL,
                )?;
            }
            let before = self.current_view(NODE, id)?;
            let before = match &before {
                Some(EntityView::Node(old)) => Some(old.unredacted()),
                _ => None,
            };
            if !control && let Some(prior) = &before {
                crate::hold(
                    prior.signing_key() == node.signing_key()
                        && prior.reported().tls_key_fingerprint()
                            == node.reported().tls_key_fingerprint()
                        && prior.reported().wg_public_key() == node.reported().wg_public_key(),
                    &law::NODE_SIGNING_IDENTITY,
                )?;
            }
            crate::validation::node_laws(state, &node, before.as_ref())?;
        }
        Ok(())
    }

    fn replay_control_nodes(&self) -> Result<()> {
        crate::validation::check_control_nodes(&self.verified().state, |principal| {
            let Some(id) = self.bound_node(principal) else {
                return Ok(None);
            };
            Ok(self
                .view()
                .latest_view::<Node>(id)?
                .map(|n| n.unredacted().status()))
        })
    }

    fn replay_inventory(&self, event: &WriteEvent, delta: &Delta) -> Result<()> {
        use crate::{series::PRINCIPAL_INVENTORY, verifier::proof::require};
        let h = &event.header;
        let report = h.operation_id == datamodel::operation_id::cluster::REPORT_INVENTORY;
        let mut rows = delta
            .items
            .iter()
            .filter(|i| i.header.entity_type == PRINCIPAL_INVENTORY);
        let Some(item) = rows.next() else {
            return require(!report);
        };
        require(
            rows.next().is_none()
                && h.author_kind == AuthorKind::ControlPrincipal
                && h.session.is_none(),
        )?;
        let Some(EntityView::PrincipalInventory(v)) = &item.value else {
            return Err(Error::Denied);
        };
        let v = v.unredacted();
        let state = &self.verified().state;
        let p = ::control::principal(state, v.principal_id()).ok_or(Error::Denied)?;
        require(
            h.author == u64::from(p.id) && v.signing_key().to_owned_record()? == p.keys.signing_key,
        )?;
        if report {
            require(
                delta.items.len() == 1
                    && (::control::is_member(state, p.id)
                        || ::control::entitlement(state, p.id).is_some()),
            )?;
            self.check_write_signature(h, event.signature.as_ref(), delta, None)?;
        } else {
            require(h.operation_id == system::ACQUIRE_CUSTODY)?;
        }
        for id in self.live_ids(PRINCIPAL_INVENTORY) {
            let old = self
                .view()
                .require_view::<datamodel::entities::core::PrincipalInventory>(id)?;
            require((id == v.id()) == (old.unredacted().principal_id() == p.id))?;
        }
        Ok(())
    }

    fn replay_writes(&mut self, writes: &[WriteEvent], verify: bool) -> Result<()> {
        let seq = self.engine.head().map_or(0, |b| b.seal.write_seq);
        if writes.is_empty() || seq.checked_add(writes.len() as u64).is_none() {
            return Err(Error::Malformed);
        }
        for (i, event) in writes.iter().enumerate() {
            if event.mutations.is_empty() {
                return Err(Error::Malformed);
            }
            let mut delta = Delta::default();
            for m in &event.mutations {
                use crate::series::{ASSET_DIRECTORY, VAULT_DIRECTORY, is_placement, placement};
                let item = self.push(&mut delta, m.header.clone(), decode(m)?)?;
                let series = item.header.entity_type;
                if verify
                    && (is_placement(series)
                        || placement(series).is_some()
                        || matches!(series, VAULT_DIRECTORY | ASSET_DIRECTORY))
                {
                    if matches!(
                        item.header.kind,
                        MutationKind::Update | MutationKind::Delete
                    ) {
                        item.before = self.current_view(series, item.header.entity_id)?;
                    }
                    crate::validation::validate_change(item)?;
                }
            }
            self.replay_control(i, writes, verify)?;
            let (history, previous) = self.next_authorisation(&delta);
            if verify {
                crate::validation::paired_delta(&delta)?;
                self.replay_inventory(event, &delta)?;
                if event.header.operation_id
                    == datamodel::operation_id::cluster::PUBLISH_CONNECTIVITY
                {
                    let [item] = delta.items.as_slice() else {
                        return Err(Error::Denied);
                    };
                    let Some(EntityView::ParticipantConnectivity(v)) = &item.value else {
                        return Err(Error::Denied);
                    };
                    let principal = v.principal_id();
                    crate::verifier::proof::require(
                        event.header.author_kind == AuthorKind::ControlPrincipal
                            && event.header.session.is_none()
                            && event.header.author == u64::from(principal)
                            && crate::hosting::publisher(&self.verified().state, principal),
                    )?;
                    crate::validation::validate_change(item)?;
                    for id in self.live_ids(crate::series::PARTICIPANT_CONNECTIVITY) {
                        let old = self
                            .view()
                            .require_view::<datamodel::entities::core::ParticipantConnectivity>(
                                id,
                            )?;
                        crate::verifier::proof::require(
                            (id == v.id()) == (old.principal_id() == principal),
                        )?;
                    }
                    self.check_write_signature(
                        &event.header,
                        event.signature.as_ref(),
                        &delta,
                        previous,
                    )?;
                }
                self.check_guard_records(&delta)?;
                self.check_seal_versions(&delta)?;
                self.replay_custodial_keys(event, &delta, writes.get(i + 1))?;
                self.replay_guard_rotation(event, &delta)?;
                self.replay_recovery_copies(event, &delta)?;
                self.replay_root_write(event, previous)?;
                self.replay_account_changes(event, &delta, writes.get(i + 1))?;
                if matches!(
                    event.header.operation_id,
                    client::REVOKE_LINK
                        | client::REVOKE_SESSION
                        | client::REVOKE_AGENT_SESSION
                        | client::REVOKE_USER_KEY
                ) {
                    self.check_revocation(&event.header, &delta)?;
                    if let Some(session) = &event.header.session {
                        self.check_legacy_session_revoke(event, session)?;
                    } else if event.header.operation_id == client::REVOKE_USER_KEY {
                        // CoreVerifier checks the permanent credential against pre-write settings.
                        crate::verifier::proof::require(event.signature.is_some())?;
                    } else {
                        self.check_write_signature(
                            &event.header,
                            event.signature.as_ref(),
                            &delta,
                            previous,
                        )?;
                    }
                }
                self.replay_agent_key(event, &delta, writes.get(i + 1))?;
                self.replay_node_profiles(event, &delta)?;
                self.replay_node_laws(
                    &delta,
                    event.header.operation_id == crate::control::APPLY_CONTROL,
                )?;
                for item in &delta.items {
                    if item.header.entity_type == crate::series::SYSTEM_CONFIG {
                        crate::validation::discovery_change(item)?;
                    }
                }
            }
            self.replay_authorisation(history);
            self.replay_event(event, delta);
            if verify && event.header.operation_id == crate::control::APPLY_CONTROL {
                self.replay_control_nodes()?;
            }
        }
        Ok(())
    }
}

fn decode(m: &Mutation) -> Result<Option<EntityView>> {
    let h = &m.header;
    if (h.kind == MutationKind::Clone) != (h.source_id != 0)
        || (h.kind == MutationKind::Delete) != m.body.payload.is_none()
    {
        return Err(Error::Malformed);
    }
    let Some(bytes) = &m.body.payload else {
        return Ok(None);
    };
    let (v, _) = EntityView::validated(h.entity_type, bytes.clone().into())?;
    if v.id() != h.entity_id {
        return Err(Error::Malformed);
    }
    // Indexing needs one placement node. Stored secrets contain
    // ciphertext only, including on recovery.
    match &v {
        EntityView::Deployment(d) => {
            if let SchedulingPlacementView::DedicatedNodesScheduling(p) =
                d.unredacted().scheduling().placement()
                && p.nodes().len() != 1
            {
                return Err(Error::Malformed);
            }
        }
        EntityView::Ingress(i) => {
            crate::validation::ingress::change(i, None).map_err(|_| Error::Malformed)?;
        }
        EntityView::Secret(s) if s.redacted().sealed().is_none() => {
            return Err(Error::Malformed);
        }
        _ => {}
    }
    Ok(Some(v))
}
