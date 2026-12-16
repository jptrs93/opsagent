use super::*;
use std::collections::BTreeSet;

/// Self-hosted participant. Only durable publications enqueue work. A local
/// exchange takes the same offer and proof path without a network round trip.
#[derive(Default, Debug)]
pub(crate) struct LocalCustodian {
    assignment: Option<CustodyAssignment>,
    pending: BTreeSet<u64>,
}
impl LocalCustodian {
    pub(crate) fn resume(&mut self, engine: &Engine, node: u64) -> Result<()> {
        self.assignment = engine.assignment(node)?;
        self.pending.clear();
        if let Some(a) = &self.assignment {
            for k in engine.records::<CustodialKey>()? {
                if a.covers(k.space_id) && k.public_key().is_none() {
                    self.pending.insert(k.id);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn ready(&self) -> bool {
        !self.pending.is_empty()
    }
    pub(crate) fn published(
        &mut self,
        engine: &Engine,
        changes: &crate::EntityChanges,
    ) -> Result<()> {
        let Some(a) = &self.assignment else {
            return Ok(());
        };
        if changes
            .get(&engine::series::CUSTODY_ASSIGNMENT)
            .is_some_and(|v| v.contains_key(&a.id))
        {
            return self.resume(engine, engine.leader());
        }
        if let Some(keys) = changes.get(&engine::series::CUSTODIAL_KEY) {
            for &id in keys.keys() {
                let k = engine.latest::<CustodialKey>(id)?.and_then(|v| v.value);
                if k.is_some_and(|k| a.covers(k.space_id) && k.public_key().is_none()) {
                    self.pending.insert(id);
                } else {
                    self.pending.remove(&id);
                }
            }
        }
        Ok(())
    }
    pub(crate) fn run(
        &mut self,
        engine: &mut Engine,
        context: &Context<'_, impl Host>,
        server: &mut Acquisitions,
    ) -> Result<()> {
        let assignment = self.assignment.as_ref().unwrap().id;
        let vault = master(context.host, context.tenant)?;
        let id = self.pending.pop_first().unwrap();
        let request = custody::Recipient::new()
            .and_then(|r| r.join(assignment, id, vault.suite))
            .ok_or(Error::Unavailable)?;
        let Reply::MintOffer(offer) = server.acquire(
            engine,
            context,
            &BTreeMap::new(),
            Session::Local,
            engine.leader(),
            request,
        )?
        else {
            return Err(Error::Unavailable);
        };
        let (holder, _, proof) = auth::vault::accept_mint(
            &offer,
            &engine
                .latest::<RootKey>(offer.terms.root_id)?
                .unwrap()
                .value
                .unwrap(),
            engine.leader(),
            context.now,
            &vault.signer(),
        )
        .ok_or(Error::Unavailable)?;
        vault.keep(holder)?;
        server.confirm(
            engine,
            Session::Local,
            engine.leader(),
            context.now,
            &vault,
            messages::AcquireCustody::ConfirmMint(proof),
        )?;
        Ok(())
    }
}
