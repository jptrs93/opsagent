OWNER_VIEW = "Decide whether an agent session sees the {rows} of its own user. Approve: it does not, as the law says, and I change the Rust viewer, which shows them today. Decline with a comment: it does, and I change the law so that viewing includes the agent. The same answer applies to AgentSession, AgentSessionInvite and UserSession."

NOT_READ = "Nothing to decide in substance. I left this open because I wrote the sentence without reading the code that decides it. Approve if the sentence is the rule you intend. I then check the code against it and tell you if they differ."


ASKS = {
    "open.rust-behind-spec": "Decide whether these two differences should be removed now. Agreed: they stay until the refusals carry information. Decline: I change the Rust primary now to check the value laws before access and to refuse a built-in grant in the validation. No write is accepted or refused differently either way.",
    "Client.RotateRootKey.cluster_admin": "Decide who may rotate the root key. Approve: a cluster admin, so a user in person who holds access.write. The other choices are cluster.configure or a permission of its own.",
    "Client.ValidateRepository.may_deploy": "Decide who may ask the primary to check a repository with the GitHub token of the cluster. Approve: anyone who may write a deployment in at least one space. The concern is that such an author learns which private repositories the token can read.",
    "AssetContent.lifecycle": "Decide whether this stays one law. It states three things: who may claim uploaded content, that the claim and the write of the asset are one block, and when content is deleted and its key retired. The code holds the first two. The deletion of content is not built. Approve: it stays one law, and the last part is not enforced until content deletion is built. Decline: I split it into three laws so each can be approved and built apart.",
}
