/// One explicit designation per holder. AllSpaces includes future spaces.
/// An empty ExactSpaces list with system set designates a system-only holder.
/// A designation survives disconnects. It confers no permission to reveal.
type CustodyAssignment@R39 {
    id@1: u64 [key]
    holder@2: oneof { Node.id@1 | User.id@2 }
    spaces@3: oneof {
        type AllSpaces {
        }@1
        type ExactSpaces {
            ids@1: []Space.id
        }@2
    }
    system@4: bool
    laws value {
        scope@1 where spaces is ExactSpaces s {
            assert system || s.ids.len() >= 1
            assert s.ids.distinct().len() == s.ids.len()
        }
    }
    laws instance {
        fixed_holder@2 on update {
            immutable (holder)
        }
    }
    laws entity {
        one_per_node@3 where holder is Node.id n {
            unique (n)
        }
        one_per_user@4 where holder is User.id u {
            unique (u)
        }
    }
    laws global {
        member_node@5 where holder is Node.id n {
            assert n->status in [MemberActive, MemberDraining]
        }
        active_user@6 where holder is User.id u {
            assert u->status == Active
        }
        removal@7 {
            prose "Remove the designation when a holder loses eligibility. For every scope removed, retire affected pairs in the same operation. For Standard, reserve a new pending epoch immediately and refuse new values until it is established. Existing ciphertexts keep their original key ID."
        }
    }
    laws access {
        designation@1 {
            prose "Custody requires explicit authenticated designation. A control change cannot create an assignment. Primary and keeper membership, voting rights, grants, profiles and placement confer no custody."
        }
    }
}
