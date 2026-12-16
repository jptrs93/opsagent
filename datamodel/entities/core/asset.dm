type Asset@R6 {
    id@1: u64 [key]
    key@2: FileName [redact]
    space_id@3: Space.id
    /// A new or changed reference claims one fresh upload. A rename,
    /// directory change or authorized move preserves the existing content.
    content_id@4: AssetContent.id
    directory_id@5: ?AssetDirectory.id
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        asset_sibling_key@2 {
            unique (space_id, directory_id, key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert directory_id is absent || directory_id->space_id == space_id
        }
        delete_needs_unused@4 on delete {
            prose "An Asset cannot be deleted while a Deployment version in use pins it."
        }
    }
    laws access {
        permissions@1 {
            prose "Viewing an Asset requires asset.view. Creating one requires asset.write. Updating one requires asset.view and asset.write. Deleting one requires asset.view and asset.delete."
        }
        content_claim@2 {
            prose "Content is attached to an Asset only by the session that uploaded it, before the upload expires and while no asset has claimed it."
        }
    }
}

laws global asset_names@G1 {
    asset_directory_keys@1 (a: Asset, d: AssetDirectory, space: Space) where a.space_id == space.id && d.space_id == space.id && a.directory_id == d.parent_id {
        assert a.key != d.key
    }
}
