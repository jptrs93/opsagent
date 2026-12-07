type Space@R8 {
    id@1: SpaceNumber [key]
    name@2: Label
    laws instance {
        builtin_space_not_updated@2 on update {
            prose "the system space (0) and the default space (1) are not updated"
        }
        builtin_space_undeletable@3 on delete {
            prose "the system space (0) and the default space (1) are not deleted"
        }
    }
    laws entity {
        space_name@1 {
            unique (name)
        }
    }
}
