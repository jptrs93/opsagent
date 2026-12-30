type Asset@R6 {
    id@1: u64 [key]
    space_id@3: Space.id
    /// A new or changed reference claims one fresh upload. An authorised
    /// move preserves the existing content.
    content_id@4: AssetContent.id
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws global {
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
    asset_directory_keys@1 (a: AssetPlacement, d: AssetDirectory, space: Space) where a.space_id == space.id && d.space_id == space.id && a.directory_id == d.parent_id {
        assert a.key != d.key
    }
}
