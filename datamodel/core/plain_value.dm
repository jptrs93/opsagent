type PlainValue@R5 {
    id@1: u64 [key]
    fs@2: type PlainValueFs@C28 {
        key@1: FileName
        directory_id@2: ?VaultDirectory.id
    }
    space_id@3: Space.id
    value@4: string
    laws value {
        not_in_system_space@4 {
            prose "space_id is not the system space (0)"
        }
    }
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        plain_value_sibling_key@2 {
            unique (space_id, fs.directory_id, fs.key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert fs.directory_id is absent || fs.directory_id->space_id == space_id
        }
    }
}
