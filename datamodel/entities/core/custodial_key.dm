/// Reserve the ID and epoch before any exchange. The highest epoch
/// is the only write target. While pending it accepts no encrypted values.
/// Older established epochs remain usable for retained ciphertext.
/// An absent space_id denotes the system scope for ingress certificates.
type CustodialKey@R37 {
    id@1: u64 [key]
    space_id@2: ?Space.id
    epoch@3: PositiveU64
    state@4: oneof {
        type Pending {
        }@1
        type Established {
            public_key@1: [32]u8
        }@2
    }
    laws instance {
        establish_once@1 on update {
            assert before.state is Pending && after.state is Established
        }
        pending_on_create@5 on create {
            assert after.state is Pending
        }
        fixed_scope@6 on update {
            immutable (space_id, epoch)
        }
    }
    laws entity {
        scope_epoch@2 {
            unique (space_id, epoch)
        }
    }
    laws global {
        atomic_establishment@7 on update {
            prose "The leader establishes the key, its recovery and the initial TDH2a pair in one event immediately after the signed CustodianContribution for this pending key. Both events commit together. Loss of all holders requires recovery."
        }
        rotation@3 on create {
            prose "Each new key has a higher epoch than every earlier key in its scope."
        }
        retention@4 on delete {
            prose "Keep the current key of each existing scope and every key referenced by a retained Secret version, including a pinned version. Retire remaining pairs and remove recovery records and mint evidence when deleting the key."
        }
    }
}
