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
        no_host_bits@2 {
            prose "Every bit of the address beyond prefix_length is zero."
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
        no_host_bits@2 {
            prose "Every bit of the address beyond prefix_length is zero."
        }
        not_ipv4_mapped@3 {
            prose "The address is not an IPv4-mapped IPv6 address."
        }
    }
}

type SecretRef@C34 {
    secret_id@1: Secret.id
    version@2: PositiveU32
    laws global {
        version_exists@1 {
            prose "version is a version the secret holds."
        }
    }
}

type PlainValueRef@C35 {
    plain_value_id@1: PlainValue.id
    version@2: PositiveU32
    laws global {
        version_exists@1 {
            prose "version is a version the plain value holds."
        }
    }
}

type AssetRef@C36 {
    asset_id@1: Asset.id
    version@2: PositiveU32
    laws global {
        version_exists@1 {
            prose "version is a version the asset holds."
        }
    }
}

enum FilePermission {
    ReadWrite@1
    ReadOnly@2
    ReadExecute@3
}

// A kind of device of a node that a deployment may ask for.
enum DeviceKind {
    reserve @0
    NvidiaGpu@1
}
