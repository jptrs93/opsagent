type IPv4Address {
    octets@1: [4]u8
}

type IPv6Address {
    octets@1: [16]u8
}

type IPv4Prefix@C32 {
    address@1: IPv4Address
    prefix_length@2: u8
    laws value {
        prefix_length_max@1 {
            assert prefix_length <= 32
        }
    }
}

type IPv6Prefix@C33 {
    address@1: IPv6Address
    prefix_length@2: u8
    laws value {
        prefix_length_max@1 {
            assert prefix_length <= 128
        }
    }
}

type SecretRef@C34 {
    secret_id@1: Secret.id
    version@2: PositiveU32
}

type PlainValueRef@C35 {
    plain_value_id@1: PlainValue.id
    version@2: PositiveU32
}

type AssetRef@C36 {
    asset_id@1: Asset.id
    version@2: PositiveU32
}

enum FilePermission {
    ReadWrite@1
    ReadOnly@2
    ReadExecute@3
}
