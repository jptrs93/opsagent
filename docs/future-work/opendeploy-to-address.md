General work todo:

- We need to develop 'sources' which are repositories / artifactories, where code or images are allowed to be pulled from. They would be resources that include the credentials to connect. One option is that the credentials live in the system space and their access is inherited by having access to the source. A user is allowed to deploy from a source (maybe in a given space) and then nodes are allowed to be deployed. The specifics on how the access relationship need to be worked out. Additionally the concept of a source should ideally be as generalised as posssible. Need to think about what it really is at its essence 'a verification of the trust of what is to be deployed' . Plausible a given source could just be some sort of signature trust root. We would likely refactor the deployments such that they reference a source as well as the repo / commit. Unclear if a source could be broader than a single repo or not.
- After above. The system secret github token probably houldn't be needd by the primary at all. Furthermore, the 'helper' validation connection endpoints , should not be done by the primary at all. They should be distributed to a worker that has permissions on the source. In a managed service arrangement, we don't want to be doing such IO and furthermore users may have restrictions such that their own nodes are the only ones that can talk.
- We should consider making nodes public key seperate NodeKey. But there is a tension between the larger whole objects that a prefer vs fragmented bits. But it would mean verifiers only need the NodeKey for building the trust tree.
- We should consider a trust mode where changes to the opendeploy version itself must be signed so a compromised primary can't simply as nodes to re-deploy.
- We should define what the range of 'correct' behaviour is for a primary . Such that a worker node can, within some loose constraints prevent the primary from overloading it. It and the custodian module should implement its own rate limiting and budgets. Such it cannot be resource exausted by a compromised primary. And a custodian even in fully trusted mode should have some sort of rate limit or detection of bad behaviour. Although, we need to be carefull about introducing complexity here. When we haven't finished the core product. Any controls should be minimal. A maximum amount of containers that can be run on one node. A maximum size per deployment config etc.. a maximum number of wiregaurd peers. etc...
- We should consider a much cleaner overal budget and throughput design. Perhaps each cluster has a quota of what can be written per day that is broken up into budgets per user and node. It could be different per core and reported maybe.
- We should consider how the FE pages. Perhaps domain polices belong under network. Unsure.
- For testing. We should think about producing a full exact

### Encoded entity views and patches

[Generated views](../engineering/encoded-entity-views.md) and the
[canonical patch codec](../../spec/index.html#canonical-entity-patches)
are implemented. [Production patch storage](encoded-entity-views.md)
remains deferred. The first candidate is Reported-only updates.

### Spec doc:

```
And what about a alterntive for

Verification of the log cannot establish whether workers ran what was assigned or reported their observations truthfully.

Like:

Verification of the log cannot does not prove workers ran what was assigned or reported their observations truthfully.
```
