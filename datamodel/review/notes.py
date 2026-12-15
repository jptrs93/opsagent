ENGINE = "rust/crates/engine/src/"
RUNTIME = "rust/crates/runtime/src/"

READ = "read"
PARTLY = "partly"
NOT_READ = "not read"

BASIS = [
    (r"^Secret\.internal$", [ENGINE + "submission.rs", ENGINE + "validation.rs", ENGINE + "permissions.rs"], READ),
    (r"^Asset\.content_claim$", [ENGINE + "assets.rs", ENGINE + "submission.rs"], PARTLY),
    (r"^User\.rename$", [ENGINE + "submission/users.rs", ENGINE + "permissions/writes.rs"], READ),
    (r"^(UserSession\.owner|AgentSession\.owner|AgentSessionInvite\.owner|UserInvite\.|UserRecovery\.)", [ENGINE + "submission/users.rs", ENGINE + "permissions/writes.rs", "rust/crates/projection/src/viewer.rs"], READ),
    (r"^(AcmeIssuanceAttempt|Instance|InstanceStatus|NodeObservedStatus|NodeReportedStatus)\.permissions$", ["rust/crates/projection/src/viewer.rs", ENGINE + "permissions/rules.rs"], READ),
    (r"^[A-Z][A-Za-z]*\.view$", ["rust/crates/projection/src/viewer.rs", ENGINE + "permissions/rules.rs"], READ),
    (r"^NixStoreReset\.permissions$", [RUNTIME + "dispatch.rs", "rust/crates/projection/src/viewer.rs"], PARTLY),
    (r"^[A-Z][A-Za-z]*\.permissions$", [ENGINE + "permissions/writes.rs", ENGINE + "permissions/rules.rs", "rust/crates/projection/src/viewer.rs"], READ),
    (r"^[A-Z][A-Za-z]*\.[a-z_]+$", [ENGINE + "permissions/writes.rs", ENGINE + "permissions/rules.rs"], READ),
    (r"^Client\.(Head|Releases)\.", [RUNTIME + "dispatch.rs", ENGINE + "permissions.rs"], READ),
    (r"^Client\.Subscribe\.", [RUNTIME + "dispatch.rs", RUNTIME + "subscriptions.rs"], PARTLY),
    (r"^Client\.AuthMethods\.", [RUNTIME + "exchange.rs"], PARTLY),
    (r"^Client\.(PasskeyLogin|PasswordLogin|RevokeSession|Account|RenameAccount|ChangePassword|PasskeyRegister|DeletePasskey|CreateAgentSession|RevokeAgentSession)\.", [ENGINE + "permissions/account.rs"], READ),
    (r"^Client\.CollectAgentSession\.", [ENGINE + "permissions/account.rs"], PARTLY),
    (r"^Client\.(RootAdmins|CreateRootAdmin|RecoverRootAdmin|RotateRootKey|UnlockSecrets)\.", [ENGINE + "permissions/root.rs", RUNTIME + "root.rs"], READ),
    (r"^Client\.(LinkInfo|AcceptInvite|RedeemRecovery|RequestAgentSession)\.", [RUNTIME + "access.rs", ENGINE + "submission/invites.rs", ENGINE + "permissions.rs"], READ),
    (r"^Client\.(StateSnapshot|SubscribeState)\.scope$", ["rust/crates/projection/src/viewer.rs"], READ),
    (r"^Client\.(StateSnapshot|SubscribeState)\.session$", [RUNTIME + "subscriptions.rs"], PARTLY),
    (r"^Client\.(DeploymentLogs|RunReport|PrepareOutput|Metrics)\.", [ENGINE + "observability.rs", RUNTIME + "observability.rs"], PARTLY),
    (r"^Client\.ArchiveStatus\.", [RUNTIME + "archive.rs"], PARTLY),
    (r"^Client\.UploadAsset\.", [ENGINE + "assets.rs", RUNTIME + "dispatch.rs"], READ),
    (r"^Client\.(ClusterCaFingerprint|EnrollmentRequest|EnrollmentStatus)\.", [RUNTIME + "enrollment.rs", ENGINE + "cluster.rs", "rust/crates/application/src/pki.rs"], READ),
    (r"^Client\.(RecentlyDeleted|DeploymentHistory|DeploymentVersions|ValidateRepository|DownloadAsset|RevealSecret|CheckCertificate|ResetNixStore)\.", [ENGINE + "permissions.rs", RUNTIME + "dispatch.rs"], READ),
    (r"^Client\.", [ENGINE + "permissions/writes.rs", ENGINE + "permissions.rs", ENGINE + "submission/users.rs"], READ),
    (r"^Cluster\.(Connect|FollowProjection|NetworkStatus)\.", [RUNTIME + "services.rs", RUNTIME + "node.rs"], NOT_READ),
    (r"^Cluster\.(QueryLogs|QueryMetrics|PrepareOutput)\.", [RUNTIME + "observability.rs"], PARTLY),
    (r"^Cluster\.(GithubCredentials|Asset|RuntimeInputs)\.", [ENGINE + "resources.rs", RUNTIME + "node.rs"], READ),
    (r"^Cluster\.RenewCertificate\.", [RUNTIME + "enrollment.rs", ENGINE + "cluster.rs"], READ),
    (r"^Cluster\.Chunks", [ENGINE + "archive.rs"], PARTLY),
    (r"^Cluster\.AcmeAttempt", [ENGINE + "operators/certificates/reports.rs"], READ),
    (r"^Cluster\.", [ENGINE + "submission.rs", ENGINE + "permissions.rs"], READ),
]

KEEP, CHANGE, REMOVE, ADD, DECIDE = "keep", "change", "remove", "add", "decide"

ACCESS_NOTES = {
    "Client.StateSnapshot.scope": (KEEP, "Decided by you on 2026-12-15. cluster.view shows the counts, the backup status and the size of the log. The counts are totals of the cluster and are not cut to what the author views, and the law now says so. The Rust primary sent the backup status by the cluster admin check and now sends it by cluster.view. That the secrets status goes to every author is my choice: it is what the code does, and you have not confirmed it."),
    "Client.SubscribeState.scope": (KEEP, "Decided by you on 2026-12-15. cluster.view shows the counts, the backup status and the size of the log. The counts are totals of the cluster and are not cut to what the author views, and the law now says so. The Rust primary sent the backup status by the cluster admin check and now sends it by cluster.view. That the secrets status goes to every author is my choice: it is what the code does, and you have not confirmed it."),
    "AgentSession.owner": (KEEP, "One law of ownership in place of a law per action, in your wording of 2026-12-14. The law stands as you approved it: the user themselves and not their agent, for viewing too. The Rust viewer now hides these rows from an agent session of the same user."),
    "AgentSessionInvite.owner": (KEEP, "One law of ownership in place of the three laws, in your wording of 2026-12-14. The law stands as you approved it: the user themselves and not their agent, for viewing too. The Rust viewer now hides these rows from an agent session of the same user."),
    "UserSession.owner": (KEEP, "The same form as the two agent roots. The law stands as you approved it: the user themselves and not their agent, for viewing too. The Rust viewer now hides these rows from an agent session of the same user. You approved the two agent roots; this one follows them."),
    "Space.permissions": (KEEP, "Your wording of 2026-12-15. A space is visible when the user holds, after the denies, any permission on anything in it, present or future, or holds space.manage. A deny that leaves nothing in a space hides it, and a deny of a part hides nothing. A deny of space.manage takes it away, as for any permission. A rule on exact deployments shows the space of each deployment it names. The sentence on the system space is gone with space 0. The Rust primary follows this. One permission for every write of a space, held for the cluster, is unchanged."),
    "Deployment.permissions": (KEEP, "Create and update are one permission, as you decided. A rule that names exact deployments covers no create, so a grant on one deployment lets its holder write that deployment and add none. The state of the deployment is now a law of its own: delete_needs_stopped refuses a delete while the deployment is set to run."),
    "Deployment.host_features": (KEEP, "The permission is asked for the stored deployment too. This is what stops an author without it from changing the image of a deployment that already has host access. It also means such an author cannot remove the mount. The law holds at the write only: a grant taken away later leaves the deployment as it is. See the open point on rights that are checked once."),
    "Deployment.runs_as": (KEEP, "Same form as host_features. An author without service_account.run_as cannot edit a deployment that names a service account, and cannot remove the account from it."),
    "Deployment.new_pins": (KEEP, "A pin asks the view permission of its kind. secret.use is gone, on your word of 2026-12-15: secret.view now covers seeing a secret and pinning it, as for a plain value and an asset. An author who may view a secret may hand its value to a workload and does not read it. The check is by file and not by version: a file the stored deployment already pins asks nothing, at any version. A pin of a file that no longer exists is refused. No deployment pins a system secret: a pin is of the space of the deployment or of the default space."),
    "Asset.content_claim": (DECIDE, "This reads who uploaded the content, so I wrote it as access. It could also be a law of AssetContent. I read the registration of an upload and not every line of the claim."),
    "Secret.system": (KEEP, "Your decision of 2026-12-15: there is no space 0, and a secret of the cluster is a secret with no space. Viewing asks cluster.view and writing asks cluster.configure, as before. Revealing changed: a system secret that is not internal is revealed with cluster.configure, as you agreed, and the Rust primary no longer refuses it. Two details are my choice. A system secret is in no directory. And only the settings of the cluster pin one: no deployment does, since it is in neither the space of the deployment nor the default space."),
    "Secret.permissions": (KEEP, "Four permissions, on your answers of 2026-12-15: view, reveal, write, delete. secret.write replaces secret.create and secret.update: a value of a secret is never changed, a write adds the next version. secret.use is gone: secret.view covers pinning a secret into a deployment. I read your answer on this card as yes to the question whether an agent session holds secret.write, so the agent rules of the two built-in templates give view and write. An agent then adds a secret and a new value of any secret in its spaces, and reveals and deletes none. Say if you meant the other."),
    "VaultDirectory.permissions": (KEEP, "For an update and for a delete both permissions come from one kind: secret.view with plain_value.write does not pass."),
    "AuthzGrant.write": (KEEP, "An update and a delete ask access.view as well, on your decision of 2026-12-15: one rule for every root. A create asks access.write alone. The Rust permission code also refuses a built-in grant at this place, which the instance laws builtin_grant_read_only and builtin_undeletable state. That refusal stays there until the refusals carry information."),
    "AuthzGrantTemplate.write": (KEEP, "Every session views every template, so there is no view permission to ask with a write. The law follows the one rule for every root and stays as it was. The Rust permission code also refuses a built-in template here, which the instance laws state."),
    "AuthzGrantTemplate.view": (KEEP, "Every session sees every template, as you confirmed on 2026-12-14. An instance session of a service account sees them too."),
    "SystemConfig.permissions": (KEEP, "An update asks cluster.view as well, on your decision of 2026-12-15: one rule for every root."),
    "NodeAccessPolicy.permissions": (KEEP, "A kind of its own with view and manage, as you decided. An update and a delete ask both."),
    "SpaceDomainPolicy.permissions": (KEEP, "A kind of its own with view and manage, as you decided. An update and a delete ask both."),
    "ServiceAccount.permissions": (KEEP, "One manage permission for every write of a service account. A rule that names exact accounts covers no create."),
    "NodeInvite.permissions": (KEEP, "Every write of a node invite asks node.enrol. A revocation goes through ViewedUpdates and asks node.view too."),
    "Node.permissions": (DECIDE, "Through a visible space, an author with no permission on nodes passes this law. The law named changes still asks a permission of node. An author with any allow rule in a space that may run on the node sees the node, with its addresses, software and profile."),
    "Node.changes": (KEEP, "Three named steps: node.enrol to accept or reject a request, node.evict to evict, node.update for the rest. node.upgrade is asked beside the permission of the step. A change of the profile of a node asks cluster.configure."),
    "NetworkPolicy.permissions": (KEEP, "Held for the cluster with view and manage, as you decided on 2026-12-14, like the two other policy kinds. A policy always joins two spaces, so it belongs to neither. Nobody sees a policy through a space, and the law on the source space is gone. A space admin and an agent session hold no permission of a network policy: opening one space to another is for a cluster admin."),
    "User.rename": (KEEP, "The rule sits in the code of the viewed updates. The account operation RenameAccount does the same through another path."),
    "Client.RotateRootKey.cluster_admin": (KEEP, "The rotation of the root key is under access.write, so the law asks a cluster admin: a user in person."),
    "Client.LinkInfo.link": (KEEP, "The read states whether the link is live, so that is in the sentence. For the three writes by a link, whether the link is live is a law of the link, the same for everyone who holds it."),
    "Client.AcceptInvite.link": (KEEP, "That the invite is not revoked, not expired and has uses left is a law of UserInvite. I left it out of the access law."),
    "Client.CollectAgentSession.pickup": (KEEP, "Decided by you on 2026-12-15. You took my recommendation and asked for a clear and short wording. The law now states the two things apart, as Codex proposed: what reading the outcome requires, and what collecting the token requires as well. No behaviour changes. The time limits stay on this operation."),
    "Client.CreateInvite.cluster_admin": (KEEP, "The operation adds nothing to what the access law of UserInvite requires for creating one. The same holds for CreateRecovery."),
    "Client.EntityWrites.mutations": (KEEP, "An entity kind with no access law of its own is refused for every author with a session."),
    "Client.ValidateRepository.may_deploy": (DECIDE, "An author who may write a deployment in one space can ask the primary to check a repository with the GitHub token of the cluster."),
    "Client.UploadAsset.may_write_assets": (KEEP, "An upload belongs to no space until an asset claims it. That is why the law asks for one space, any space."),
    "Client.ArchiveStatus.cluster_view": (KEEP, "Decided by you on 2026-12-15. The state of the archive is under cluster.view, in the spec and in the Rust primary (engine/src/archive.rs). It was node.view_logs."),
    "Client.DeploymentMove.cluster_admin": (KEEP, "Decided by you on 2026-12-15. A move asks for a cluster admin and nothing else. This replaces your earlier decision, permissions in both spaces. A cluster admin is a user who holds access.write, in person or through an agent session with a delegated allow of it, so an agent moves only where a grant says so. The edits of grants at the head of a deployment move need no law of their own now. The same holds for the three other moves. The Rust primary follows, with a test."),
    "Client.EnrollmentStatus.key": (KEEP, "Reworded on 2026-12-15, on your word: an access law starts from the author and does not say how the author is known. The author is the machine of the node asked about. I have now read how it is known: the Rust primary takes the key from a certificate request and verifies the signature of the request with that key, so the request was made by the holder of the private key. A copy of the request can be shown again by someone else. They learn the status and receive the certificate, which is of no use without the private key. That is written in the auth doc and is not a law."),
    "Cluster.Connect.member": (KEEP, "Reworded on 2026-12-15, on your word: an access law starts from the author and does not say how the author is known. The certificate left the law: the author is a member node. Codex read the code path that I had not, and confirms the rule with the two cases of an evicted node."),
    "Cluster.FollowProjection.member": (KEEP, "Reworded on 2026-12-15, on your word: an access law starts from the author and does not say how the author is known. The author is a member node. Codex read the code path that I had not: the node comes from the connection, so a node follows its own projection and no other."),
    "Cluster.NetworkStatus.member": (KEEP, "Reworded on 2026-12-15, on your word: an access law starts from the author and does not say how the author is known. The author is a member node. Codex read the code path that I had not: the node comes from the connection, so a node reports its own network status."),
    "Cluster.ChunksSync.member": (KEEP, "I saw the check that the node is a member. I did not read how the chunks are tied to the node."),
}

LAW_NOTES = [
    (r"^ContainerRuntime\.command_args_normal$", KEEP, "Decided by you on 2026-12-15. You asked for a strict law that allows every sensible command. The executable alone is checked. The Rust primary checks nothing of the command yet, as before."),
    (r"^UserSession\.user_active_at_creation$", KEEP, "Added on 2026-12-15 with the boundary between authentication and access. The sign-in operations lost their access laws, and this is the part of them that is state. The Rust primary starts a session from a sign-in, which checks that the user is Active, and from the create or the recovery of a root admin, which makes the user Active."),
    (r"_sibling_key$", KEEP, "Settled on 2026-12-15 in the language, on your word: an absent value in a unique tuple is a value, and two absent values are equal. The law as written covers two entries at the top of a space with one name. The Rust code already refuses the second. A law that leaves out the rows without a value says so in its where, as user_email does."),
    (r"^AuthzGrant(Template)?\.builtin", KEEP, "The Rust permission code refuses the same write again, as an access refusal. You agreed to remove that test. It is still in the code, because the Rust validation does not hold this law yet."),
    (r"referenced_value_is_bool", KEEP, "The law is right and the code does not check it at the write, as the audit says. The cost is higher than a wrong value: the code parses the value each time it reads the login policy and refuses when it is not true or false. From my reading that also stops a self-hosted primary at its next start. I did not run this. I would check the value when the settings are written."),
    (r"^AgentSessionStatus\.transitions$", KEEP, "The edge from Approved to Rejected is removed, on your answer of 2026-12-14. The conflict the audit states below is about the graph of before."),
    (r"admin_remains", KEEP, "The access laws use the same condition for a cluster admin: access.write."),
    (r"^Deployment\.delete_needs_stopped", KEEP, "Added on your answer of 2026-12-14: a deployment is deleted only when it is set to stop, and its instances need not have ended. The Rust primary deletes a deployment that is set to run. The Go primary refuses it."),
    (r"^Authz(Rule|TemplateRule)\.|^AuthzRules\.|^Authz(Deployment|ServiceAccount)Rule\.|^Authz(Deployment|ServiceAccount)Values\.|^AuthzGrantTemplateSpec\.arguments_|^AuthzTemplateGrant\.binding_types_match", KEEP, "Written for the union of rule shapes of 2026-12-14: a rule is an effect and the rule of one kind, with the permissions and the selectors of that kind. The Rust primary checks it in permissions/grants.rs. What the audit says, where it says something below, is about the form of before."),
]

CONFLICT_NOTE = (DECIDE, "One of the disagreements between the spec and the code that the audit lists. Sibling names at the top of a space is the one that is left as a decision.")

MISSING, NOT_ACCESS, TO_REMOVE, UNCLEAR = "missing", "not access", "remove", "unclear"

OPEN_POINTS = [
    dict(id="rust-behind-spec", category=MISSING, rec=KEEP,
         title="Two places where the Rust primary differs from the spec in which refusal it gives",
         text="The spec states the order of the refusals in wire/write.dm: the value laws of the request, then access, then the other laws. The Rust primary checks access first and every law after it. A request that breaks a value law and also lacks the permission is refused as access there. No law that reads the state runs before access, so nothing about the state is shown to an author without the permission. And the refusal of a write of a built-in grant or of a built-in grant template sits in the permission code and not in the validation.",
         comment="Neither changes which writes are accepted. Both change only which refusal a doubly wrong request gets. I would leave them until the refusals carry information, which you deferred.",
         refs=["datamodel/wire/write.dm", "rust/crates/engine/src/submission.rs", "rust/crates/engine/src/permissions/writes.rs"]),
]
