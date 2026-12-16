/// One encrypted copy of a symmetric key for one recipient. Versions
/// advance independently per purpose. The highest version is current.
/// Every primary hosts the keeper. For each purpose and retained version
/// each provisioned replica has its own machine slot. All replicas share
/// one recovery slot per root. A new standby acquires its copies privately.
type SecretKeyslot@R20 {
    id@1: u64 [key]
    purpose@2: enum KeyPurpose { PrimaryMaster@1 | Keeper@2 }
    key_version@3: PositiveU32
    recipient@4: oneof {
        type Machine {
            node_id@1: Node.id
            /// The node's local machine key protects this copy.
            wrap@2: SymmetricWrap [redact]
        }@1
        type Recovery {
            root_key_id@1: RootKey.id
            /// The root holder wraps with the purpose-specific derived
            /// key, or the key holder wraps to the root public key.
            wrap@2: oneof { SymmetricWrap@1 | AsymmetricWrap@2 } [redact]
        }@2
    }
    laws instance {
        never_updated@1 on update {
            forbid true
        }
    }
    laws entity {
        machine_slot@2 where recipient is Machine m {
            unique (purpose, key_version, m.node_id)
        }
        recovery_slot@3 where recipient is Recovery r {
            unique (purpose, key_version, r.root_key_id)
        }
    }
    laws global {
        same_key@4 {
            prose "All slots for one purpose and version wrap the same key. Authenticate cluster, recipient, purpose and version. A new version uses fresh material and a higher number. No slot holds a custodial share or seed."
        }
        machine_holder@5 where recipient is Machine {
            prose "Only the current leader and standbys can hold machine slots for either purpose. Remove a departing replica's slots in the control change. Swapping leader and standby preserves their slots."
        }
        active_recipient@6 on create where after.recipient is Recovery r {
            assert r.root_key_id->revoked_at is absent
        }
        retention@7 {
            prose "Keep machine access and active-root recovery for the current version of each purpose and all versions needed by retained secrets. PrimarySealed.master_key_version selects PrimaryMaster. KeeperSeal.keeper_key_version selects Keeper."
        }
        recovery_strategy@8 where recipient is Recovery r {
            assert r.root_key_id->smk_recovery == Symmetric && r.wrap is SymmetricWrap || r.root_key_id->smk_recovery == Asymmetric && r.wrap is AsymmetricWrap
        }
    }
}
