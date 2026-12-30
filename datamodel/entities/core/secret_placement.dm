type SecretPlacement@R63 {
    secret_id@1: Secret.id [key]
    space_id@2: ?Space.id
    key@3: FileName [redact]
    directory_id@4: ?VaultDirectory.id
    laws instance {
        fixed_after_creation@1 on update {
            immutable (space_id)
        }
    }
    laws entity {
        secret_sibling_key@2 {
            unique (space_id, directory_id, key)
        }
    }
    laws global {
        directory_in_space@3 {
            assert directory_id is absent || directory_id->space_id == space_id
        }
        paired@4 {
            prose "Every secret in a space and every system secret with purpose Administrator or SourceCredential has exactly one placement in its own scope. Internal secrets have none. System placements have no directory. Create the placement immediately after creating or cloning the resource, using its assigned ID. Delete it immediately before deleting the resource. Placement changes leave content versions unchanged."
        }
    }
    laws access {
        permissions@1 {
            prose "The placement uses the access rules of its Secret for each action."
        }
    }
}
