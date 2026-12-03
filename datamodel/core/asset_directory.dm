type AssetDirectory@11 root {
    id@1: u64 [key]
    space_id@2: Space.id [mutable = false]
    key@3: string [max_length = 255, min_length = 1]
    parent_id@4: ?AssetDirectory.id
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
        asset_directory_sibling_key {
            unique (space_id, parent_id, key)
        }
    }
}
