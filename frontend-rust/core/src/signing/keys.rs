//! Temporary signing keys and read sessions have independent lifetimes.
//! Listing keys and signing out must never prompt to create a key.
use super::*;
use datamodel::entities::core::AgentSigningKeyStatus;

impl Browser {
    pub(super) async fn inventory(&self, s: &p::SessionInfo) -> Result<Option<p::SigningContext>> {
        let ctx = self.client.account().await.map_err(failure)?.signing;
        if let Some(c) = &ctx {
            if c.tenant != s.cluster || c.write_trust != s.write_trust {
                return Err(bad(
                    "Cluster identity or trust mode changed. Sign in again.",
                ));
            }
            if c.signing_keys.len() != c.signing_key_times.len()
                || c.agent_keys.len() != c.agent_key_times.len()
            {
                return Err(bad("Missing signing key acceptance times"));
            }
        }
        Ok(ctx)
    }

    pub(crate) async fn signing_keys(&self) -> Result<JsValue> {
        let s = self.identity()?;
        let rows = Array::new();
        if let Some(ctx) = self.inventory(&s).await? {
            let local = current(&ctx, &s).map(|k| k.id);
            let push = |row: JsValue, accepted: i64, agent: bool, this_tab: bool| {
                set(&row, "agent", agent.into());
                set(&row, "current", this_tab.into());
                set(&row, "acceptedAt", Date::new(&accepted.js()).into());
                rows.push(&row);
            };
            for (key, &time) in ctx.signing_keys.iter().zip(&ctx.signing_key_times) {
                push(key.js(), time, false, Some(key.id) == local);
            }
            for (key, &time) in ctx.agent_keys.iter().zip(&ctx.agent_key_times) {
                push(key.js(), time, true, false);
            }
        }
        Ok(rows.into())
    }

    pub(crate) async fn revoke_signing_key(
        &self,
        id: u64,
        agent: bool,
        assertion: &Function,
    ) -> Result<()> {
        let s = self.identity()?;
        let ctx = self.context(&s, assertion).await?;
        self.revoke_key(&s, &ctx, id, agent).await
    }

    async fn revoke_key(
        &self,
        s: &p::SessionInfo,
        ctx: &p::SigningContext,
        id: u64,
        agent: bool,
    ) -> Result<()> {
        let unavailable = || bad("Signing key is no longer active");
        let (op, entity, version) = if agent {
            let mut k = ctx
                .agent_keys
                .iter()
                .find(|k| k.id == id && k.user_id == s.principal_id)
                .cloned()
                .ok_or_else(unavailable)?;
            let version = match k.status {
                AgentSigningKeyStatus::AwaitingCollection => 2,
                AgentSigningKeyStatus::Active => 3,
                AgentSigningKeyStatus::Revoked => return Err(unavailable()),
            };
            k.status = AgentSigningKeyStatus::Revoked;
            (op::REVOKE_AGENT_SIGNING_KEY, k.into(), version)
        } else {
            let mut k = ctx
                .signing_keys
                .iter()
                .find(|k| {
                    k.id == id
                        && k.user_id == s.principal_id
                        && k.status == UserSigningKeyStatus::Active
                })
                .cloned()
                .ok_or_else(unavailable)?;
            k.status = UserSigningKeyStatus::Revoked;
            (op::REVOKE_USER_SIGNING_KEY, k.into(), 2)
        };
        let mut write = s.write(op, ctx.issued_at, [Mutation::Update { entity, version }]);
        sign(&mut write, None, ctx, s)?;
        let frame = if agent {
            self.client.revoke_agent_signing_key(write).await
        } else {
            self.client.revoke_user_signing_key(write).await
        }
        .map_err(failure)?;
        if !agent && current(ctx, s).is_some_and(|k| k.id == id) {
            clear();
        }
        self.received(frame)?;
        Ok(())
    }

    pub(crate) async fn revoke_session(&self, kind: p::SessionKind, target: u64) -> Result<bool> {
        let s = self.identity()?;
        let mut key_ok = true;
        if kind == p::SessionKind::User
            && target == s.session_id
            && LOCAL.with_borrow(Option::is_some)
        {
            key_ok = self.revoke_local(&s).await.is_ok();
            clear();
        }
        let proposal = |viewer: &Viewer| {
            viewer
                .session_revocation(&s, kind, target, Date::now() as i64)
                .map_err(|_| bad("Session cannot be revoked"))
        };
        let held = proposal(&self.viewer.borrow())?;
        let write = match held {
            Some(write) => write,
            None => {
                // A sign-out can arrive before the subscription starts.
                // Keep its snapshot separate from the advancing viewer.
                let state = self.client.state_snapshot().await.map_err(failure)?;
                let snapshot = Viewer::snapshot(state).map_err(|e| failure(e.into()))?;
                proposal(&snapshot)?.ok_or_else(|| bad("Session is no longer visible"))?
            }
        };
        let frame = match kind {
            p::SessionKind::User => self.client.revoke_session(write).await,
            p::SessionKind::Agent => self.client.revoke_agent_session(write).await,
            p::SessionKind::Instance | p::SessionKind::ClusterInstance => unreachable!(),
        }
        .map_err(failure)?;
        self.received(frame)?;
        Ok(key_ok)
    }

    async fn revoke_local(&self, s: &p::SessionInfo) -> Result<()> {
        if let Some(ctx) = self.inventory(s).await?
            && let Some(k) = current(&ctx, s)
        {
            self.revoke_key(s, &ctx, k.id, false).await?;
        }
        Ok(())
    }
}
