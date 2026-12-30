//! Publish replacement collections for the parts of the UI affected by a
//! block. All edits and tree changes are applied to the Rust Viewer first.
//! A removal may delete a whole prefix, so inspect its old leaves before
//! applying the update. A changed collection can legitimately be empty.
use crate::{
    change,
    model::{Model, pair, set},
};
use client::viewer::Viewer;
use datamodel::wire::{
    BlockFrame, CoreStateLeafValue as Core, ReportedStateLeafValue as Reported, ViewerMessage,
};
use js_sys::{Array, Object};
use std::collections::BTreeSet;
use wasm_bindgen::JsValue;

type Collection = &'static str;

fn core(leaf: &Core) -> Collection {
    use Core::*;
    match leaf {
        SystemConfigWrapper(_) => "systemConfig",
        NodeWrapper(_) => "nodes",
        NetworkPolicyWrapper(_) => "networkPolicies",
        DomainAllocationWrapper(_) => "domainAllocations",
        NodeAccessPolicyWrapper(_) => "nodeAccessPolicies",
        ClusterGrantTemplateWrapper(_) => "clusterGrantTemplates",
        SpaceGrantWrapper(_) => "spaceGrants",
        SpaceGrantTemplateWrapper(_) => "spaceGrantTemplates",
        SourceWrapper(_) => "sources",
        ClusterGrantWrapper(_) => "clusterGrants",
        AcmeIssuanceAttemptWrapper(_) => "acmeAttempts",
        IngressWrapper(_) => "ingresses",
        SpaceWrapper(_) => "spaces",
        OptionalDeploymentWrapper(_) | InstanceWrapper(_) => "deployments",
        // The browser joins each resource's content and latest placement.
        // A change on either path replaces both parts of the collection.
        SecretWrapper(_) | SecretPlacementWrapper(_) => "secrets",
        PlainValueWrapper(_) | PlainValuePlacementWrapper(_) => "plainValues",
        VaultDirectoryWrapper(_) => "vaultDirectories",
        AssetViewWrapper(_) | AssetPlacementWrapper(_) => "assets",
        AssetDirectoryWrapper(_) => "assetDirectories",
        UserWrapper(_) | UserProfileWrapper(_) => "users",
        AgentSessionWrapper(_) => "agentSessions",
        UserSessionWrapper(_) => "userSessions",
        UserInviteWrapper(_) => "userInvites",
        UserRecoveryWrapper(_) => "userRecoveries",
        NodeInviteWrapper(_) => "nodeInvites",
        NodeProfileWrapper(_) => "nodeProfiles",
        SpaceServiceAccountWrapper(_) => "spaceServiceAccounts",
        ClusterServiceAccountWrapper(_) => "clusterServiceAccounts",
        AgentSessionInviteWrapper(_) => "agentSessionInvites",
        CoreEntityCounts(_)
        | DeploymentCounts(_)
        | InstanceCounts(_)
        | NodeCounts(_)
        | ValueCounts(_)
        | ReconcilingEntityCounts(_) => "counts",
        ListDescriptor(_) | U64(_) | String(_) | NixStoreGenerationWrapper(_) => "",
    }
}

fn reported(leaf: &Reported) -> Collection {
    use Reported::*;
    match leaf {
        InstanceStatus(_) => "deployments",
        NodeObservedStatus(_) | NodeReportedStatus(_) => "nodes",
        ReportedEntityCounts(_) | InstanceStatusCounts(_) | NodeStatusCounts(_) => "counts",
        U64(_) | ListDescriptor(_) => "",
    }
}

#[derive(Default)]
pub struct Refresh {
    snapshot: bool,
    changed: BTreeSet<Collection>,
}

impl Refresh {
    pub fn snapshot() -> Self {
        Self {
            snapshot: true,
            ..Self::default()
        }
    }

    pub fn update(view: &Viewer, message: &ViewerMessage) -> Self {
        let mut refresh = Self::default();
        if message.node_access.is_some() {
            refresh.changed.insert("nodes");
        }
        if message.backup_status.is_some() {
            refresh.changed.insert("backupStatus");
        }
        if message.secrets_status.is_some() {
            refresh.changed.insert("secretsStatus");
        }
        if message.ingress_diagnostics.is_some() {
            refresh.changed.insert("ingressDiagnostics");
        }
        if let Some(block) = &message.block {
            refresh.block(view, block);
        }
        refresh
    }

    fn block(&mut self, view: &Viewer, block: &BlockFrame) {
        self.changed.insert("counts");
        for c in block.core.iter().flat_map(|frame| &frame.changes) {
            if c.leaf.is_none() && c.path.starts_with(&[5]) {
                self.changed.extend(["secretsStatus", "backupStatus"]);
            }
            match &c.leaf {
                Some(v) => {
                    self.changed.insert(core(&v.value));
                }
                None => self
                    .changed
                    .extend(view.core_leaves(&c.path).map(|(_, v)| core(v))),
            }
        }
        for c in block.reported.iter().flat_map(|frame| &frame.changes) {
            match &c.leaf {
                Some(v) => {
                    self.changed.insert(reported(&v.value));
                }
                None => self
                    .changed
                    .extend(view.reported_leaves(&c.path).map(|(_, v)| reported(v))),
            }
        }
        self.changed.remove("");
    }

    fn includes(&self, name: Collection) -> bool {
        !name.is_empty() && (self.snapshot || self.changed.contains(name))
    }

    pub fn render(&self, view: &Viewer) -> JsValue {
        let out = Object::new();
        if !self.snapshot {
            let names: Array = self
                .changed
                .iter()
                .map(|name| JsValue::from_str(name))
                .collect();
            set(&out, "changed", names.into());
        }
        if let Some(head) = &view.head {
            set(&out, "blockSeq", head.block_seq.js());
            if self.includes("counts") || self.includes("nodes") {
                let core: Array = view
                    .core_leaves(&[])
                    .filter(|(_, v)| self.includes(core(v)))
                    .map(|(p, v)| change(p, v))
                    .collect();
                let reported: Array = view
                    .reported_leaves(&[])
                    .filter(|(_, v)| self.includes(reported(v)))
                    .map(|(p, v)| change(p, v))
                    .collect();
                let block = pair("block", head.js());
                set(&block, "logSizeBytes", view.log_size_bytes.js());
                set(&block, "core", pair("changes", core.into()));
                set(&block, "reported", pair("changes", reported.into()));
                set(&out, "block", block);
            }
        }
        if self.includes("nodes") {
            set(&out, "nodeAccess", view.node_access.js());
        }
        if self.includes("backupStatus") {
            set(&out, "backupStatus", view.backup_status.js());
        }
        if self.includes("secretsStatus") {
            set(&out, "secretsStatus", view.secrets_status.js());
        }
        if self.includes("ingressDiagnostics") {
            set(&out, "ingressDiagnostics", view.ingress_diagnostics.js());
        }
        out.into()
    }
}
