type PlainValue@R5 {
    id@1: u64 [key]
    key@2: FileName [redact]
    space_id@3: Space.id
    value@4: string [redact]
    directory_id@5: ?VaultDirectory.id
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        plain_value_sibling_key@2 {
            unique (space_id, directory_id, key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert directory_id is absent || directory_id->space_id == space_id
        }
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
