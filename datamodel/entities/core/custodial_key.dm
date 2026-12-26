import "control"

/// A scope key belongs to a scope and an epoch, not to a node. Custodians
/// hold copies of it under Standard and shares of it under TDH2a.
///
/// - A space scope protects the secrets of one space. It states the number
/// of the space.
/// - The ingress scope protects the certificate keys issued through ACME.
/// - The leader scope protects the credentials of the cluster itself: the
/// cluster CA, the workload CA, the leader's certificate and the
/// credentials in the settings. The leader and every standby hold it.
/// No entitlement names it.
///
/// Control states who may hold a key: a principal whose live
/// CustodyEntitlement has a selector that covers the scope, where AllSpaces
/// covers every space scope and not the ingress scope. This record states
/// which keys exist.
///
/// Reserve the ID and epoch before any exchange. The highest epoch
/// is the only write target. While pending it accepts no encrypted values.
/// Older established epochs remain usable for retained ciphertext.
type CustodialKey@R37 {
    id@1: u64 [key]
    scope@2: control.CustodyScopeId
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
            immutable (scope, epoch)
        }
    }
    laws entity {
        reserve @2
        space_epoch@8 where scope.kind is control.CustodyScopeId.SpaceScope s {
            unique (s.id, epoch)
        }
        ingress_epoch@9 where scope.kind is control.CustodyScopeId.IngressScope {
            unique (epoch)
        }
        leader_epoch@10 where scope.kind is control.CustodyScopeId.LeaderScope {
            unique (epoch)
        }
    }
    laws global {
        atomic_establishment@7 on update {
            prose "The leader establishes the key, its recovery copy and the initial TDH2a pair in one event immediately after the signed CustodianContribution for this pending key. Both events commit together. Loss of all holders requires recovery. The leader mints a key of the leader scope itself, at genesis in the block that founds the cluster."
        }
        rotation@3 on create {
            prose "Each new key has a higher epoch than every earlier key in its scope."
        }
        retention@4 on delete {
            prose "Keep the current key of each existing scope and every key referenced by a retained Secret version, including a pinned version. Retire remaining pairs and remove recovery records and mint evidence when deleting the key."
        }
        space_exists@11 on create where after.scope.kind is control.CustodyScopeId.SpaceScope {
            prose "Creating a CustodialKey of a space scope requires the Space of that number to exist."
        }
    }
    laws access {
        rotate@1 {
            prose "RotateCustodialKeys requires custody.rotate for the target scope. Only a cluster-wide grant covers the ingress scope and the leader scope. The permission confers no access to key material or secret values."
        }
    }
}
