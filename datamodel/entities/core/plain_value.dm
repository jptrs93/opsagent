type PlainValue@R5 {
    id@1: u64 [key]
    space_id@3: Space.id
    value@4: string [redact]
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws global {
        delete_needs_unused@4 on delete {
            prose "A PlainValue cannot be deleted while a Deployment version in use pins it or the SystemConfig names it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a PlainValue requires plain_value.view. Creating one requires plain_value.write. Updating one requires plain_value.view and plain_value.write. Deleting one requires plain_value.view and plain_value.delete."
        }
    }
}
