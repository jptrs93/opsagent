/// A link that whoever holds it follows to create a user. The user is locked
/// until a cluster admin approves it. Built on 2026-12-03 without keys. See
/// docs/engineering/auth.md.
///
/// - An invite is created by a cluster admin, as an ordinary write.
/// - The create of a user who follows the invite is authored by the invite,
/// and counts the use in the same write.
/// - max_uses and expires_at are checked by the rule that accepts the create
/// of a user, so every holder of core enforces them.
/// - grants is what the approver is offered for a user of the invite. It
/// gives nothing: the approval is the write that gives a grant. A
/// suggestion has the shape of a grant, with the same references. On an
/// invite a reference means less than on a grant: what it names exists
/// when the grants are written, and the invite does not hold it. A space,
/// a deployment, a service account or a grant template that a suggestion
/// names may be deleted or changed later, and no delete law lists an
/// invite. The suggestion is then not offered.
/// - link_key is the key of the link, in the clear. The token of the link
/// is the kind, the id, a dot and the key, so whoever is sent the entity
/// reads the link again. Stated by the user on 2026-12-07: a link is made
/// to be shared, the log is held by the primary alone, and whoever made a
/// link revokes it when they want another. Field 3 held the SHA-256 of the
/// secret of the token up to v0.0.644. An entity of such a release holds
/// no key, cannot be followed, and was revoked by v0.0.645.
/// - A create states a max_uses of 1 to 1000.
/// - The fields are choices made while building and are not confirmed.
type UserInvite@R28 {
    id@1: u64 [key]
    label@2: string
    /// absent on an invite of a release up to v0.0.644
    max_uses@4: ?PositiveU32
    /// the users created with the invite
    uses@5: u32
    expires_at@6: i64
    revoked_at@7: ?i64
    grants@8: []oneof { AuthzRules@1 | AuthzGrant.AuthzTemplateGrant@2 }
    link_key@9: string
    laws value {
        uses_within_limit@1 {
            assert max_uses is absent || uses <= max_uses ?? 0
        }
    }
    laws instance {
        uses_only_grow@2 on update {
            assert before.uses <= after.uses
        }
        revoked_once@3 on update {
            assert before.revoked_at is absent || before.revoked_at == after.revoked_at
        }
        never_deleted@4 on delete {
            forbid true
        }
        fixed_after_creation@5 on update {
            immutable (link_key, max_uses, expires_at)
        }
    }
    laws access {
        permissions@1 {
            prose "Only a cluster admin views, creates or revokes a UserInvite."
        }
    }
}
