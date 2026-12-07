type VaultDirectory@R10 {
    id@1: u64 [key]
    space_id@2: Space.id
    key@3: FileName
    parent_id@4: ?VaultDirectory.id
    laws value {
        not_own_parent@1 {
            forbid parent_id == id
        }
        not_in_system_space@5 {
            prose "space_id is not the system space (0)"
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
        no_parent_cycle@6 {
            prose "following parent_id from a directory never reaches the directory again"
        }
    }
}

laws global filesystem_keys@G3 {
    secret_plain_value_keys@1 (s: Secret, c: PlainValue, space: Space) where s.space_id == space.id && c.space_id == space.id && s.fs.directory_id == c.fs.directory_id {
        assert s.fs.key != c.fs.key
    }
    secret_directory_keys@2 (s: Secret, d: VaultDirectory, space: Space) where s.space_id == space.id && d.space_id == space.id && s.fs.directory_id == d.parent_id {
        assert s.fs.key != d.key
    }
    plain_value_directory_keys@3 (c: PlainValue, d: VaultDirectory, space: Space) where c.space_id == space.id && d.space_id == space.id && c.fs.directory_id == d.parent_id {
        assert c.fs.key != d.key
    }
}
