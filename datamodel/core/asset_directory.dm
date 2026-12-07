type AssetDirectory@R11 {
    id@1: u64 [key]
    space_id@2: Space.id
    key@3: FileName
    parent_id@4: ?AssetDirectory.id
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
        asset_directory_sibling_key@4 {
            unique (space_id, parent_id, key)
        }
        no_parent_cycle@6 {
            prose "following parent_id from a directory never reaches the directory again"
        }
    }
}
