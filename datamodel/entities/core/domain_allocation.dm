/// A cluster allocation reserves names for one space. It gives no
/// user permission to publish them and creates no listener.
type DomainAllocation@R60 {
    id@1: u64 [key]
    space_id@2: Space.id
    domains@3: []DomainPattern
    laws value {
        nonempty@1 {
            assert domains.len() >= 1
        }
        patterns@2 {
            prose "Patterns are distinct and sorted. An exact hostname matches itself. A leading *. matches one or more complete labels before the suffix and excludes the suffix itself."
        }
    }
    laws instance {
        fixed_space@3 on update {
            immutable (space_id)
        }
    }
    laws global {
        exclusive@4 {
            prose "No hostname may match allocations for different spaces. A wildcard and any covered exact name or nested wildcard overlap. No allocation means no publication."
        }
    }
    laws access {
        permissions@1 {
            prose "Creation requires domain_allocation.manage. Updates and deletes also require domain_allocation.view. A viewer with domain_allocation.view or deployment.manage_ingress in the allocated space can see the allocation."
        }
    }
}
