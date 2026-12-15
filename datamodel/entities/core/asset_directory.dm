type AssetDirectory@R11 {
    id@1: u64 [key]
    space_id@2: Space.id
    key@3: FileName
    parent_id@4: ?AssetDirectory.id
    laws value {
        not_own_parent@1 {
            forbid parent_id == id
        }
        reserve @5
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
            prose "Following parent_id from a directory never reaches the directory again."
        }
    }
    laws global {
        delete_needs_empty@7 on delete {
            prose "Deleting an AssetDirectory requires it to be empty: no Asset and no AssetDirectory is in it."
        }
    }
    laws access {
        permissions@1 {
            prose "An AssetDirectory takes the asset permissions of its space. Viewing one requires asset.view. Creating one requires asset.write. Updating one requires asset.view and asset.write. Deleting one requires asset.view and asset.delete."
        }
    }
}
