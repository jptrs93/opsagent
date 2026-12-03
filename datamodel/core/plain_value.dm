type PlainValue@5 root {
    id@1: u64 [key]
    fs@2: type PlainValueFs {
        key@1: string [max_length = 255, min_length = 1]
        directory_id@2: ?VaultDirectory.id
        laws {
            file_name {
                forbid key in [".", ".."]
                forbid key.contains("/") || key.contains("\\") || key.contains("\u0000")
            }
        }
    }
    space_id@3: Space.id [mutable = false]
    value@4: string
    laws {
        directory_in_space {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
        plain_value_sibling_key {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
}
