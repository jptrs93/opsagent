type Space@R8 {
    id@1: SpaceNumber [key]
    name@2: NonEmptyString
    laws entity {
        space_name@1 {
            unique (name)
        }
    }
}
