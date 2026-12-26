/// A stable identity in control. Assignments, entitlements, grants and
/// root signing name it by ID. An update replaces its signing key and
/// carries every reference to it over to the new key.
type ControlPrincipal@R1001 {
    id@1: u32 [key]
    signing_key@2: SigningKey
}

type SigningKey@C1 {
    scheme@1: enum SignatureScheme { Ed25519@1 | EcdsaP256@2 }
    public_key@2: bytes
    laws value {
        key_length@1 {
            assert scheme == Ed25519 && public_key.len() == 32 || scheme == EcdsaP256 && public_key.len() == 65
        }
        uncompressed_point@2 where scheme == EcdsaP256 {
            prose "The first byte of public_key is 4."
        }
    }
}
