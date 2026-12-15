type PlainValue@R5 {
    id@1: u64 [key]
    fs@2: type PlainValueFs@C28 {
        key@1: FileName
        directory_id@2: ?VaultDirectory.id
    }
    space_id@3: Space.id
    value@4: string
    laws value {
        reserve @4
    }
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        plain_value_sibling_key@2 {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
        delete_needs_unused@5 on delete {
            prose "A PlainValue cannot be deleted while a Deployment version in use pins it or the SystemConfig names it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing a PlainValue requires plain_value.view. Creating one requires plain_value.write. Updating one requires plain_value.view and plain_value.write. Deleting one requires plain_value.view and plain_value.delete."
        }
    }
}
