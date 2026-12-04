type Node@3 root {
    id@1: u64 [key]
    status@2: enum NodeLifecycleStatus {
        reserve @0
        EnrollmentRequested@1
        EnrollmentCancelled@2
        EnrollmentRequestExpired@3
        MemberNormal@4
        MemberUnhealthy@5
        MemberDraining@6
        MemberMissing@7
        MemberEvicted@8
    }
    enrollment_requested_at@3: ?i64
    operator@4: type NodeOperator {
        name@1: string
        roles@2: []enum NodeRole {
            Primary@0
            Secondary@1
        }
        reserve @3
        enrolled_time@4: ?i64
    }
    reported@5: type NodeReported {
        identifier@1: string
        underlay_address@2: IPv4Address@1 | IPv6Address@2
        wg_public_key@3: string
        host_addresses@4: [](IPv4Address@1 | IPv6Address@2)
        host_addresses_unknown@5: bool
    }
    last_enrollment_requested_at@6: ?i64
}
