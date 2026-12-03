type VaultDirectory@10 root {
    id@1: u64 [key]
    space_id@2: Space.id [mutable = false]
    key@3: string [max_length = 255, min_length = 1]
    parent_id@4: ?VaultDirectory.id
    laws {
        file_name {
            forbid key in [".", ".."]
            forbid key.contains("/") || key.contains("\\") || key.contains("\u0000")
        }
        parent_in_space {
            assert parent_id is absent || parent_id->space_id == space_id
        }
        not_own_parent {
            forbid parent_id == id
        }
        vault_directory_sibling_key {
            unique (space_id, parent_id, key)
        }
    }
}

laws filesystem_keys {
    secret_plain_value_keys (s: Secret, c: PlainValue, space: Space) where s.space_id == space.id && c.space_id == space.id && s.fs.directory_id == c.fs.directory_id {
        assert s.fs.key != c.fs.key
    }
    secret_directory_keys (s: Secret, d: VaultDirectory, space: Space) where s.space_id == space.id && d.space_id == space.id && s.fs.directory_id == d.parent_id {
        assert s.fs.key != d.key
    }
    plain_value_directory_keys (c: PlainValue, d: VaultDirectory, space: Space) where c.space_id == space.id && d.space_id == space.id && c.fs.directory_id == d.parent_id {
        assert c.fs.key != d.key
    }
}
