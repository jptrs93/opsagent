type Asset@R6 {
    id@1: u64 [key]
    fs@2: type AssetFs@C2 {
        key@1: FileName
        directory_id@2: ?AssetDirectory.id
    }
    space_id@3: Space.id
    size_bytes@4: u64
    sha256@5: [32]u8
    storage_key@6: NonEmptyString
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
    }
}

laws global asset_names@G1 {
    asset_directory_keys@1 (a: Asset, d: AssetDirectory, space: Space) where a.space_id == space.id && d.space_id == space.id && a.fs.directory_id == d.parent_id {
        assert a.fs.key != d.key
    }
}
