type VaultDirectory@R10 {
    id@1: u64 [key]
    space_id@2: Space.id
    key@3: FileName [redact]
    parent_id@4: ?VaultDirectory.id
    laws value {
        not_own_parent@1 {
            forbid parent_id == id
        }
    }
    laws instance {
        fixed_after_creation@2 on update {
            immutable (space_id)
        }
    }
    laws entity {
        parent_in_space@3 {
            assert parent_id is absent || parent_id->space_id == space_id
        }
        vault_directory_sibling_key@4 {
            unique (space_id, parent_id, key)
        }
        no_parent_cycle@5 {
            prose "Following parent_id from a directory never reaches the directory again."
        }
    }
    laws global {
        delete_needs_empty@6 on delete {
            prose "Deleting a VaultDirectory requires it to be empty: no Secret, no PlainValue and no VaultDirectory is in it."
        }
    }
    laws access {
        permissions@1 {
            prose "A VaultDirectory takes the secret permissions or the plain value permissions of its space. Viewing one requires secret.view or plain_value.view. Creating one requires secret.write or plain_value.write. Updating one requires secret.view and secret.write, or plain_value.view and plain_value.write. Deleting one requires secret.view and secret.delete, or plain_value.view and plain_value.delete."
        }
    }
}

laws global filesystem_keys@G3 {
    secret_plain_value_keys@1 (s: SecretPlacement, c: PlainValuePlacement, space: Space) where s.space_id == space.id && c.space_id == space.id && s.directory_id == c.directory_id {
        assert s.key != c.key
    }
    secret_directory_keys@2 (s: SecretPlacement, d: VaultDirectory, space: Space) where s.space_id == space.id && d.space_id == space.id && s.directory_id == d.parent_id {
        assert s.key != d.key
    }
    plain_value_directory_keys@3 (c: PlainValuePlacement, d: VaultDirectory, space: Space) where c.space_id == space.id && d.space_id == space.id && c.directory_id == d.parent_id {
        assert c.key != d.key
    }
}
