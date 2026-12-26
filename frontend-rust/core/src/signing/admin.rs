//! What the holder of a root phrase does in this tab. The browser verifies
//! the control sequence from the cluster ID before the phrase signs.
use super::*;
use auth::vault::{Phrase, RootKeys};
use client::root::{
    self, Inventory, Operator, Purpose, SignerFile, Verified,
    report::{self, Stated},
};
use datamodel::control::{ControlEntityType, EntityVersion};
use js_sys::Object;
use zeroize::Zeroizing;

fn told(e: anyhow::Error) -> JsValue {
    match e.downcast::<Error>() {
        Ok(e) => failure(e),
        Err(e) => bad(&e.to_string()),
    }
}

fn position(at: &Verified) -> JsValue {
    let out = pair("clusterId", at.cluster_id.js());
    set(&out, "controlSeq", at.control_seq.js());
    set(&out, "controlHead", at.control_head.js());
    set(&out, "state", at.state.js());
    out
}

fn file(input: &JsValue) -> Result<SignerFile> {
    root::read_file(&read::<String>(&get(input, "file"))?).map_err(told)
}

fn changes_ca(submission: &p::ControlSubmission) -> bool {
    let mutations = &submission.write.changes.mutations;
    mutations
        .iter()
        .any(|m| m.header.entity_type == ControlEntityType::Identity)
}

fn lines(lines: Vec<String>) -> JsValue {
    lines.iter().map(Model::js).collect::<Array>().into()
}

fn file_status(at: &Verified, file: &SignerFile, stated: &Stated) -> Result<JsValue> {
    let out = match file {
        SignerFile::Decision(submission) => {
            let status = root::decision_status(at, submission).map_err(told)?;
            let out = pair("file", root::decision_file(submission).js());
            set(&out, "kind", "decision".into());
            set(&out, "controlSeq", status.candidate.control_seq.js());
            set(&out, "controlHead", status.candidate.control_head.js());
            let changes = report::decision_changes(at, submission).map_err(told)?;
            set(&out, "changes", lines(changes));
            set(&out, "signatures", submission.write.signatures.js());
            let lacks = &status.outstanding;
            let outstanding = pair("root", lacks.root.js());
            set(&outstanding, "rootSigners", lacks.root_signers.js());
            set(&outstanding, "incoming", lacks.incoming.js());
            set(&outstanding, "incomingSigners", lacks.incoming_signers.js());
            set(&outstanding, "grantees", lacks.grantees.js());
            set(&out, "outstanding", outstanding);
            set(&out, "clusterCa", changes_ca(submission).into());
            set(&out, "ready", status.authorised.into());
            out
        }
        SignerFile::Writes(writes) => {
            let status = root::writes_status(at, writes).map_err(told)?;
            let out = pair("file", root::write_file(writes).js());
            set(&out, "kind", "write".into());
            set(&out, "operationId", status.operation_id.js());
            let operation = datamodel::operation_id::name(status.operation_id);
            set(&out, "operation", operation.into());
            set(
                &out,
                "changes",
                lines(report::write_changes(at, writes, stated)),
            );
            set(&out, "writes", (writes.len() as u32).js());
            set(&out, "signed", status.signed.js());
            set(&out, "missing", status.missing.js());
            set(&out, "unsigned", status.unsigned.js());
            set(&out, "ready", (status.missing == 0).into());
            out
        }
    };
    set(&out, "position", position(at));
    Ok(out)
}

/// What a file shows, with the names that the leader states to a signer.
async fn shown(operator: &Operator, inventory: &Inventory, file: &SignerFile) -> Result<JsValue> {
    let stated = match file {
        SignerFile::Decision(_) => Stated::default(),
        SignerFile::Writes(writes) => operator.stated(inventory, writes).await.map_err(told)?,
    };
    file_status(&inventory.position, file, &stated)
}

fn recipient_key(
    input: &JsValue,
    name: &str,
    purpose: Purpose,
) -> Result<Option<Zeroizing<[u8; 32]>>> {
    let kept = get(input, name);
    if kept.is_undefined() || kept.is_null() {
        return Ok(None);
    }
    let kept = Zeroizing::new(read::<Vec<u8>>(&kept)?);
    let key = root::recovery_key(purpose, &kept).ok_or_else(|| {
        bad("A recipient key file holds neither a 32-byte key nor a phrase of 24 words")
    });
    key.map(Some)
}

async fn pause() {
    let promise = Promise::new(&mut |resolve, _| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 1_000)
            .unwrap();
    });
    let _ = JsFuture::from(promise).await;
}

impl Browser {
    async fn root(&self, request: &JsValue) -> Result<(p::AdminContext, Operator)> {
        let words = Zeroizing::new(read::<String>(&get(request, "rootKey"))?);
        let phrase =
            Phrase::parse(&words).ok_or_else(|| bad("Enter the 24 words of the root phrase"))?;
        let ctx = self
            .client
            .auth_methods()
            .await
            .map_err(failure)?
            .admin
            .ok_or_else(|| bad("The cluster has no control state"))?;
        let pinned = get(request, "tenant");
        let cluster = if !pinned.is_undefined() && !pinned.is_null() {
            read(&pinned)?
        } else if let Some(session) = self.session.borrow().as_ref() {
            session.cluster
        } else {
            ctx.tenant
        };
        if cluster != ctx.tenant {
            return Err(bad(
                "Cluster identity has changed. Enter the root phrase again.",
            ));
        }
        let mut operator = Operator {
            client: self.client.clone(),
            cluster,
            checkpoint: None,
            keys: RootKeys::of(&phrase),
        };
        if let Some(secret) = recipient_key(request, "custodyKey", Purpose::Custody)? {
            operator.hold(Purpose::Custody, secret);
        }
        if let Some(secret) = recipient_key(request, "guardKey", Purpose::Guard)? {
            operator.hold(Purpose::Guard, secret);
        }
        Ok((ctx, operator))
    }

    async fn verified(&self, request: &JsValue) -> Result<(Operator, Inventory)> {
        let (_, operator) = self.root(request).await?;
        let inventory = operator.inventory().await.map_err(told)?;
        Ok((operator, inventory))
    }

    pub(crate) async fn root_admins(&self, input: JsValue) -> Result<JsValue> {
        let (_, operator) = self.root(&input).await?;
        let admins = operator.root_admins().await.map_err(told)?;
        let result = pair("items", admins.js());
        set(&result, "tenant", operator.cluster.js());
        Ok(result)
    }

    pub(crate) async fn admit_admin(
        &self,
        input: JsValue,
        interact: &Function,
        recovery: bool,
    ) -> Result<JsValue> {
        let (ctx, operator) = self.root(&input).await?;
        let rng = SystemRandom::new();
        let mut challenge = [0; 32];
        rng.fill(&mut challenge)
            .map_err(|_| bad("Cannot generate a challenge"))?;
        let target = if recovery {
            Some(read::<p::RootAdmin>(&get(&input, "admin"))?)
        } else {
            None
        };
        let (name, handle) = if let Some(admin) = &target {
            (admin.name.clone(), admin.user.redacted.web_authn_id.clone())
        } else {
            let mut handle = vec![0; 32];
            rng.fill(&mut handle)
                .map_err(|_| bad("Cannot generate a user handle"))?;
            (read(&get(&input, "name"))?, handle)
        };
        let request = p::RegistrationOptions {
            options: p::PasskeyOptions {
                challenge,
                relying_party_id: ctx.relying_party_id,
                require_user_verification: true,
            },
            relying_party_name: "OpenDeploy".into(),
            user_handle: handle.clone(),
            user_name: name.clone(),
            display_name: name.clone(),
            algorithms: vec![-7],
            excluded_credential_ids: vec![],
            require_resident_key: true,
        };
        let material = enroll(&input, interact, &ctx.tenant, request).await?;
        let inventory = operator.inventory().await.map_err(told)?;
        let at = &inventory.position;
        if at.state.root_signing.value.threshold == 1 {
            match &target {
                Some(admin) => operator.recover_admin(admin, &material).await,
                None => operator.admit_admin(&name, &handle, &material).await,
            }
            .map_err(told)?;
            return Ok(JsValue::UNDEFINED);
        }
        let mut write = match &target {
            Some(admin) => inventory.recover_admin(admin, material).map_err(told)?,
            None => inventory.admit_admin(name, handle, material),
        };
        root::sign_write(at, &mut write, &operator.keys.signing).map_err(told)?;
        shown(&operator, &inventory, &SignerFile::Writes(vec![write])).await
    }

    pub(crate) async fn verify_control(&self, input: JsValue) -> Result<JsValue> {
        let (_, inventory) = self.verified(&input).await?;
        let at = &inventory.position;
        if self.session.borrow().is_some() {
            match self.client.control_status().await {
                Ok(stated) => root::check_status(at, &stated).map_err(told)?,
                Err(Error::Refused(f)) if f.reason == p::Reason::Denied => {}
                Err(e) => return Err(failure(e)),
            }
        }
        let out = p::ControlStatusReport {
            control_seq: EntityVersion(at.control_seq),
            control_head: at.control_head,
            state: at.state.clone(),
            coverage: inventory.coverage,
            work: inventory.work,
        }
        .js();
        set(&out, "clusterId", at.cluster_id.js());
        Ok(out)
    }

    pub(crate) async fn signer_file(&self, input: JsValue, sign: bool) -> Result<JsValue> {
        let (operator, inventory) = self.verified(&input).await?;
        let at = &inventory.position;
        let mut file = file(&input)?;
        if sign {
            let key = &operator.keys.signing;
            match &mut file {
                SignerFile::Decision(submission) => {
                    root::sign_decision(at, submission, key).map_err(told)?;
                }
                SignerFile::Writes(writes) => {
                    root::sign_writes(at, writes, key).map_err(told)?;
                }
            }
        }
        shown(&operator, &inventory, &file).await
    }

    pub(crate) async fn submit_control(&self, input: JsValue) -> Result<JsValue> {
        match file(&input)? {
            SignerFile::Decision(submission) if changes_ca(&submission) => {
                let (operator, inventory) = self.verified(&input).await?;
                let fingerprint = operator
                    .submit_cluster_ca(&inventory, submission)
                    .await
                    .map_err(told)?;
                return Ok(pair("fingerprint", fingerprint.js()));
            }
            SignerFile::Decision(submission) => {
                root::submit_decision(&self.client, submission).await
            }
            SignerFile::Writes(writes) => {
                let sent = root::submit_writes(&self.client, writes, pause).await;
                let sent = sent.map_err(told)?;
                let out = pair("accepted", (sent.accepted as u32).js());
                set(&out, "repeated", (sent.repeated as u32).js());
                return Ok(out);
            }
        }
        .map_err(told)?;
        Ok(JsValue::UNDEFINED)
    }

    pub(crate) async fn rotate_cluster_ca(&self, input: JsValue) -> Result<JsValue> {
        let (operator, inventory) = self.verified(&input).await?;
        let at = &inventory.position;
        if at.state.root_signing.value.threshold == 1 {
            let fingerprint = operator.rotate_cluster_ca().await.map_err(told)?;
            return Ok(pair("fingerprint", fingerprint.js()));
        }
        let rotation = operator.begin_cluster_ca(&inventory).await.map_err(told)?;
        let mut submission = rotation.submission;
        root::sign_decision(at, &mut submission, &operator.keys.signing).map_err(told)?;
        let out = file_status(at, &SignerFile::Decision(submission), &Stated::default())?;
        set(&out, "fingerprint", rotation.fingerprint.js());
        Ok(out)
    }

    pub(crate) async fn check_recovery(&self, input: JsValue) -> Result<JsValue> {
        let (operator, inventory) = self.verified(&input).await?;
        let checks = operator.check_recovery(&inventory).await.map_err(told)?;
        let rows = checks.iter().map(|check| {
            let row = pair("recipient", check.recipient.js());
            set(&row, "current", check.current.into());
            set(&row, "keys", check.keys.js());
            set(&row, "keysUnopened", check.keys_unopened.js());
            set(&row, "guardKeys", check.guard_keys.js());
            set(&row, "guardKeysUnopened", check.guard_keys_unopened.js());
            row
        });
        let out = pair("items", rows.collect::<Array>().into());
        let lost = root::unrecovered(&inventory, &checks);
        set(&out, "lost", lost.to_string().js());
        Ok(out)
    }

    pub(crate) async fn rotate_recipient(&self, input: JsValue) -> Result<JsValue> {
        let purpose = match read::<String>(&get(&input, "purpose"))?.as_str() {
            "custody" => Purpose::Custody,
            "guard" => Purpose::Guard,
            _ => return Err(bad("Choose the custody or the guard recipient")),
        };
        let (operator, inventory) = self.verified(&input).await?;
        let at = &inventory.position;
        let mut proposal = root::Proposal::new(at);
        let secret = proposal.rotate_recipient(purpose).map_err(told)?;
        let mut submission = proposal.finish().map_err(told)?;
        root::sign_decision(at, &mut submission, &operator.keys.signing).map_err(told)?;
        let out = file_status(at, &SignerFile::Decision(submission), &Stated::default())?;
        set(&out, "key", secret.js());
        Ok(out)
    }

    pub(crate) async fn rewrap_recovery(&self, input: JsValue) -> Result<JsValue> {
        let (operator, inventory) = self.verified(&input).await?;
        let at = &inventory.position;
        let made = operator.rewrap(&inventory).await.map_err(told)?;
        let mut writes = made.writes;
        let out = if writes.is_empty() {
            Object::new().into()
        } else {
            root::sign_writes(at, &mut writes, &operator.keys.signing).map_err(told)?;
            file_status(at, &SignerFile::Writes(writes), &Stated::default())?
        };
        set(&out, "keys", made.keys.js());
        set(&out, "guardKeys", made.guard_keys.js());
        set(&out, "keysLeft", made.keys_left.js());
        set(&out, "guardKeysLeft", made.guard_keys_left.js());
        Ok(out)
    }
}
