/// References.
///
/// A field whose type is the key of a root, as in Node.id, holds a key of
/// that root. The type says no more. It is not a foreign key: the value may
/// name what has been deleted, or what existed only in the past. Whether it
/// may is part of the meaning of the field, and a field says so where it
/// differs from the two rules below.
///
/// - The delete law of a root says what stops its delete: delete_needs_unused
/// and its like, on Space, Deployment, Secret, PlainValue, Asset,
/// VaultDirectory, AssetDirectory, ServiceAccount, NodeProfile and
/// AuthzGrantTemplate. What such a law does not list does not hold the
/// root. An Instance does not hold its Deployment, and a UserInvite holds
/// nothing that its suggested grants name.
/// - named_exists_when_written, below, is the rule for the write that names
/// a root.
///
/// A Node, a User, an Instance and a link are never deleted, so nothing that
/// names one is left without it.
///
/// Outside the core entities a reference is a type alone. A message, a
/// projection and a report may name what is no longer there.
laws global references@G5 {
    named_exists_when_written@1 {
        prose "Writing a core entity as an author requires every root that the entity names to exist. Two fields differ: the deployment of an Instance is checked at the create of the instance, and the grants of a UserInvite are checked at the write that states them."
    }
}
