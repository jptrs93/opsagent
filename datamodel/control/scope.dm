/// The scope of a custodial key. It is derived from the resource and has
/// no entity of its own.
type CustodyScopeId {
    kind@1: oneof {
        type SpaceScope@C7 {
            id@1: u32
            laws value {
                space_number@1 {
                    assert id >= 1 && id <= 65535
                }
            }
        }@1
        type IngressScope {
        }@2
        type LeaderScope {
        }@3
    }
}
