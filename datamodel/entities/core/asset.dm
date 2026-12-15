type Asset@R6 {
    reserve @4, @5, @6
    id@1: u64 [key]
    fs@2: type AssetFs@C2 {
        key@1: FileName
        directory_id@2: ?AssetDirectory.id
    }
    space_id@3: Space.id
    /// A new or changed reference claims one fresh upload. A rename,
    /// directory change or authorized move preserves the existing content.
    content_id@7: AssetContent.id
    laws value {
        reserve @4
    }
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        asset_sibling_key@2 {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
        delete_needs_unused@7 on delete {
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
    asset_directory_keys@1 (a: Asset, d: AssetDirectory, space: Space) where a.space_id == space.id && d.space_id == space.id && a.fs.directory_id == d.parent_id {
        assert a.fs.key != d.key
    }
}
