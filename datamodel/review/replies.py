"""Claude's replies to the Codex review of 15 December. Keyed like codex.py. A reply is a recommendation, never a vote."""

AGREE, PARTLY, DISAGREE = "agree", "partly", "disagree"

SIBLING = (AGREE,
    "The fact was right when written: the spec language skipped an absent value in a unique tuple, and the Rust index treats no directory as the top of the space. "
    "The user settled it in the language on 2026-12-15: an absent value in a unique tuple is a value, and two absent values are equal. The law as written now covers the top of a space. Nothing changes in the law or in the code.")


PROJECTION = (AGREE,
    "The same answer as my Decline on this card: the branch is named by a plain id and ends with the last instance that needs it. "
    "Codex adds the end condition for this branch, which the replacing law should state. I had said one answer covers nine cards. It covers eight: LiveDeployment is the exception.")

REPLIES = {
    "open.rust-behind-spec": (AGREE,
        "Checked. A second node access policy marked Default is still accepted on create, and nothing in the validation refuses a built-in marker on a new grant or template. "
        "I would refuse a built-in marker on create in the validation now, and leave the order of the refusals deferred as you said. That changes my recommendation on this card from leaving both."),
    "Space.permissions": (PARTLY,
        "Accurate for the law as it was written then. The user changed it on 2026-12-15: visibility is what is left after the denies, so a deny that leaves nothing in a space hides it. "
        "The last sentence is the Node.permissions point: see my reply there."),
    "Client.CollectAgentSession.pickup": (AGREE, "Taken on 2026-12-15: the law states reading the outcome and collecting the token apart, as proposed here. No behaviour changes."),
    "Client.RotateRootKey.cluster_admin": (AGREE, "Same as my recommendation: a cluster admin in person."),
    "Client.EnrollmentStatus.key": (AGREE,
        "Checked: the certificate request is verified against its own key and its subject before it names a node (application/src/pki.rs). That was the part I had not read. "
        "The rule stands: a request for the key reads that enrolment alone."),
    "Client.ArchiveStatus.node_logs": (AGREE, "Done on 2026-12-15: the archive status is under cluster.view in the spec and in the Rust primary."),
    "Client.ValidateRepository.may_deploy": (PARTLY,
        "The concern is the one on this card. The proposed fix, a catalogue of approved repositories, is a new feature. The cluster has one GitHub token and a build already uses it for any deployer's source. "
        "So the check shows a deployer nothing a deployment would not. I would keep the rule and state plainly that every deployer is trusted with what the token reads, which Codex gives as the fallback."),
    "Client.StateSnapshot.scope": (AGREE, "Done on 2026-12-15: the Rust primary sends the backup status by cluster.view, and the law says that the secrets status goes to every author."),
    "Client.SubscribeState.scope": (AGREE, "The same finding as on StateSnapshot. The sentence that the stream equals a fresh snapshot at each head is worth stating."),
    "Client.ResumeSession.credential": (AGREE, "Codex read the code I had not, and the rule holds. Since 2026-12-15 the operation has no access law: it establishes the author, which is authentication."),
    "Client.Logout.session": (AGREE, "Codex read the code I had not. Logout unbinds the connection and the session stays resumable. Since 2026-12-15 the operation has no access law: it drops the author and asks nothing of one."),
    "Client.Subscribe.session": (PARTLY, "The fact is right: a filter by series tells an author when some entity of that kind changed, with no row shown. You accepted that on 2026-12-15. The operation has no access law now: every user and every service account may follow commits."),
    "Client.DeploymentMove.both_spaces": (AGREE, "Both points are closed since 2026-12-15. A move asks for a cluster admin, so the comment at the top of writes.dm is true again, and the rewrite of a network policy is made by an author who may manage policies."),
    "Cluster.Connect.member": (AGREE, "Codex read the code I had not. The rule holds, with the two cases of an evicted node stated apart."),
    "Cluster.FollowProjection.member": (AGREE, "Codex read the code I had not. The node comes from the connection, so the rule holds."),
    "Cluster.NetworkStatus.member": (AGREE, "Codex read the code I had not. What a report may release belongs to the drain tracker, which another session built."),
    "Asset.asset_sibling_key": SIBLING,
    "AssetDirectory.asset_directory_sibling_key": SIBLING,
    "PlainValue.plain_value_sibling_key": SIBLING,
    "Secret.secret_sibling_key": SIBLING,
    "VaultDirectory.vault_directory_sibling_key": SIBLING,
    "Deployment.version_cleared_on_source_change": (AGREE, "You dropped the law on 2026-12-15: the server cannot tell a stale version from a chosen one, and checking a source is help for the client and not a law. The Rust primary never had it. The Go primary still clears the version."),
    "ContainerRuntime.command_args_normal": (AGREE, "Done on 2026-12-15: the law checks the executable alone. An empty argument is a legal input of a program."),
    "AssetContent.lifecycle": (AGREE, "The same as Decline on this card: split it, with the deletion of content as its own law when it is built."),
    "LiveDeployment.deployment_id@1.exists": (AGREE,
        "Codex is right and I was wrong to put this card with the other eight. Checked: the list is built from live deployments alone (projection/src/node/topology.rs). The law holds as written. Approve is the answer here."),
    "IngressPeers.deployment_id@1.exists": PROJECTION,
    "DeploymentRoutes.deployment_id@1.exists": PROJECTION,
    "SpaceRoutes.space_id@1.exists": PROJECTION,
    "DnsService.deployment_id@1.exists": PROJECTION,
    "SpaceDns.space_id@1.exists": PROJECTION,
    "DeploymentState.id@1.exists": PROJECTION,
    "ReportedDeployment.deployment_id@1.exists": PROJECTION,
    "ReportedSpace.space_id@1.exists": PROJECTION,

    "AgentSessionInvite.owner": (DISAGREE,
        "The last sentence is backwards. You decided on 2026-12-07 that a link holds its key in the clear and that whoever is sent the entity reads the link again. "
        "The Rust viewer clears link_key on all four links (projection/src/render.rs). The code is what differs from your decision, not the header. I have not changed the viewer: it is another session's code."),
    "NodeInvite.permissions": (DISAGREE,
        "The comment about reading the link again is your decision of 2026-12-07 and is current. The Rust viewer clears the key and differs from it. The rest of the comment is fine."),
    "AuthzGrant.write": (PARTLY,
        "The fact is right. A grant write asks access.write and not a cluster admin, so a custom rule with delegation gives it to an agent session, and a grant that selects a service account gives it to that account. "
        "Whoever writes grants can give itself everything. An invite and an approval already ask a cluster admin in person, so grant writes are the weaker door. "
        "I would take the change: a write of a grant or of a template asks a cluster admin. You approved this card, so it is yours to reopen."),
    "AuthzGrantTemplate.write": (PARTLY, "The same as AuthzGrant.write. One rule for both: a cluster admin in person."),
    "AuthzGrant.view": (PARTLY,
        "Accurate: the law lets a user view each grant that selects it, and the grant shows every other user it selects. In a cluster of one organisation I would leave it. It is a product decision and not a defect."),
    "Deployment.new_pins": (PARTLY,
        "The facts are right: the check is by file and not by version, and an author who changes the image changes what reads the secrets the deployment already pins. "
        "With secret.use merged into secret.view today, the proposal becomes: a write of a deployment asks the view permission of every file the new spec pins, and removing a pin is free. "
        "That is a simpler law and simpler code than comparing with the stored pins. Its cost: someone who edits a deployment must be able to view each secret it pins. I would take it. You approved this card, so it is yours to reopen."),
    "Node.permissions": (PARTLY,
        "The fact is right: any allow rule in a space, logs alone included, shows the space, then every node that may run it, with its reports. The law says so and you approved it. "
        "The proposed placement summary is a new shape in the viewer. A smaller step with most of the effect: a node is visible through a space where the author holds deployment.view. I would not build the summary now."),
    "NodeObservedStatus.permissions": (PARTLY, "The same as Node.permissions. The status follows the visibility of its node."),
    "NodeReportedStatus.permissions": (PARTLY, "The same as Node.permissions. The status follows the visibility of its node."),
    "Node.changes": (AGREE, "Accurate: an eviction that also renames the node asks node.evict alone. I would state that a change of status changes nothing else."),
    "Client.GenerateSecret.create": (PARTLY,
        "The refusal of a service account comes from the code and not from a decision of yours. I see no harm in allowing it and nothing that asks for it. Low priority."),
    "Client.SecretMove.both_spaces": (AGREE, "Checked, and it was a real path: an author without secret.reveal at the source could move a secret and read it at the destination. Closed since 2026-12-15: a move asks for a cluster admin."),
    "Cluster.GithubCredentials.needs_token": (PARTLY, "Fair, and small: a public source needs no token. Tying the token to a list of approved sources is the catalogue again, which is not built."),
    "deployment_and_scheduling.deployment_identity": (AGREE,
        "The form is fine. The finding matters more: checked, web_api and web-api in one space both become the DNS label web-api (projection/src/node.rs), and so do names that differ in case. "
        "Two deployments then answer under one name. A law is missing. I would make the rendered label unique in a space for deployments on the virtual network."),
    "InstanceSession.never_deleted": (PARTLY, "A fair question with no urgency. The rows are small. I would decide it with retention as a whole, which is not designed."),
    "Deployment.mount_sources_in_reach": (AGREE,
        "Checked. A mount of another deployment's volume asks nothing of the source: the source is in the same space or in the default space, on the same node. "
        "So whoever may write one deployment reads and writes the data of any deployment in the default space on that node. A pin asks the view permission of what it pins. A mount should ask at least as much. "
        "I would ask deployment.write on the source for a new mount."),
    "Deployment.stopped_after_write_on_draining_node": (PARTLY,
        "A reasonable reading. The law as written is the simple one that Go has. I have not checked whether every edit of a running deployment starts a replacement. Until that is known I would keep the law."),
    "DedicatedNodesScheduling.exactly_one_node": (DISAGREE, "You said node groups are probably coming. A list of nodes is the shape they need. I would keep the list."),
    "Scheduling.restart_needs_running": (AGREE, "Accurate and small: the law reads the stored state alone, so a restart in the write that stops the deployment passes. Ask running before and after."),
    "IpFilter.deny_not_supported": (PARTLY, "Right that a mode which is always refused is redundant. It is a change of the stored format for a tidy-up. Leave it for the next change of that type."),
    "NodePermissionSelector.one_or_the_other": (PARTLY,
        "Accurate: there is one permission, so the selector has nothing to select. It follows the simplification you made to the space selector. "
        "It changes the stored form of a node access policy. I would take it when that entity is next changed, and not for itself."),
    "NodePermissionSelector.max_256_values": (PARTLY, "Goes with the selector: see one_or_the_other."),
    "NodePermissionSelector.sorted_unique": (PARTLY, "Goes with the selector: see one_or_the_other."),
    "NodeAccessSelector.spaces_max_256_values": (DISAGREE, "A bound on a list is cheap, and all spaces covers the large case. Keep it."),
    "NodeAccessPolicy.fixed_after_creation": (AGREE, "The same finding as the open point: a new policy must not carry the built-in marker. I would add it."),
    "ClusterSettings.listen_addresses_valid": (AGREE,
        "Checked. The check asks only that the port is not empty (engine/src/validation.rs), so :not-a-port, :65536 and :0 pass. "
        "The same file already has the right parse, used for the ports a workload may not take. I would use it here."),
    "ClusterSettings.web_listeners_differ": (AGREE,
        "Checked. The two web listeners are compared as text, so :8080 and 0.0.0.0:8080 pass, and the cluster listener is not compared at all. Compare the parsed listeners of all three."),
    "Name.max_length": (AGREE,
        "Checked. The spec language counts characters and the Rust code counts bytes, so a name of 33 two-byte letters is refused under a law that allows 64. One of the two has to change. I would count characters for a name."),
    "FileName.max_length": (AGREE, "The same finding. For a file name a byte limit is the useful one, and the law should say bytes."),
    "AuthzTemplateGrant.every_binding_declared": (AGREE, "Accurate: binding_types_match already requires a declared argument for every binding. Removing it changes nothing that is accepted."),
    "UserInvite.never_deleted": (AGREE,
        "Checked, and this is a defect. The rules an invite suggests are counted as references (engine/src/references.rs), revoked or not, and an invite is never deleted. "
        "A deployment named in a suggestion can then never be deleted. You agreed on 2026-12-15, keeping the shape of a reference: what a suggestion names exists when the invite is created, and the invite does not hold it afterwards. Built in the Rust engine and stated in two laws of UserInvite."),
    "AgentSession.approved_at_follows_status": (AGREE, "Accurate and small: a rejected request comes from Pending alone, so it has no approval time."),
    "AcmeIssuanceAttempt.answering_nodes_not_empty": (AGREE, "Accurate: the initiator must be in the list, so the list is not empty. Removing it changes nothing that is accepted."),
}
