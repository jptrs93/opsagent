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
Next I want to look at 2 topics together. The first is to do with how we represent the data model class structs within the rust implmentation. There should be an md future work document that covers the idea of using view only wrappers directly ontop of the encoded bytes instead of conventional rust structs. Can you see that? What do you think of this proposal?

The second thing is to address patch vs full updates within a mutation. In terms of the logic and the meaning nothing would change its more about what data the mutation itself carries. And the stored vs proposed mutations do not have to be the same in this regard. The signatures etc.. will all stil work on the result of the mutation. I think what I would like is that the the stored mutations in the log carry only patches. And for this I see two options:

- We can represent a patch logical within the encoding scheme itself. I'm not sure if the current scheme already fully supports this but we can tweak if not.
- We could define a lower level patch scheme. Like for example: take both full byte blobs of the prior and resultant versions and do some sort of byte level diff that you represent concisely. Or something like you just encode and where a tag and all under it is identical to the prior version you omit it.

I think a difference of the second approach is that the scheme would work given 2 things , a prior full version and the patch representation. Whether as the first is a generalised way to represent a patch without a prrior version being the context. So perhaps the second can ultimately be more concise.

Either way I would favour that we basically have a single way of doing things. So every stored mutation is always a patch. Rather than supporting being patches or full representations. And the same for the proposed if proposed is also patches.


What do you think?
```
