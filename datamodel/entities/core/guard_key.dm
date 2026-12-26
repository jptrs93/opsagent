/// One version of the symmetric key that seals every wrapped data key. The
/// leader and each standby hold every retained version in their local
/// stores. The highest established version is current.
type GuardKey@R51 {
    id@1: u64 [key]
    version@2: PositiveU32
    /// SHA-256 of "OpenDeploy/guard-key/v1" and the key. A receiver checks
    /// the material against it. Absent on a version that RotateGuardKey
    /// reserved and the leader has not generated yet.
    commitment@3: ?[32]u8
    laws instance {
        fixed_version@1 on update {
            assert after.version == before.version
        }
        established_once@2 on update {
            assert before.commitment is absent && after.commitment is present
        }
        retained@3 on delete {
            forbid true
        }
    }
    laws entity {
        one_per_version@4 {
            unique (version)
        }
    }
    laws global {
        next_version@5 on create {
            prose "The first version is 1 and is established in the founding block. Each later version is one above the highest and is created pending. No version is created while another is pending."
        }
        recovery@6 on update {
            prose "The write that establishes a version creates one GuardKeyRecovery of it, for the guard recipient of RecoveryPolicy at its current version."
        }
    }
    laws access {
        rotation@1 {
            prose "A user or an agent with custody.rotate for the cluster creates the next version through RotateGuardKey. System.ApplyControl creates it for a decision after which a leader or standby principal holds neither assignment. Only the leader establishes a version, as a consequence."
        }
    }
}
