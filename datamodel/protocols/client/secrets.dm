import "entities/core"
import "wire"

type GeneratePassword {
    key@1: string
    space@2: type SystemSpace {
    }@1 | type NamedSpace {
        id@1: u64
    }@2
    directory_id@3: ?u64
    length@4: u32
    include_symbols@5: bool
}

type CertificateQuery {
    secret@1: core.SecretRef
    hostname@2: string
}

type CertificateCheck {
    result@1: enum Result {
        Ok@1
        InvalidCertificateOrKey@2
        HostnameNotCovered@3
        Expired@4
    }
    not_after@2: ?i64
}

type SecretsStatus {
    unlocked@1: bool
    root_key_configured@2: bool
    root_key_rotation_due@3: bool
}

protocol Client@1 {
    /// Seal and commit the generated value. Return only the scoped receipt.
    operation GenerateSecret@48 {
        messages {
            Request@1: GeneratePassword
            Result@2: wire.BlockFrame
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Authorize reveal for the requested version before returning plaintext.
    operation RevealSecret@49 {
        messages {
            Request@1: core.SecretRef
            Result@2: bytes
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    /// Return findings without exposing the certificate key.
    operation CheckCertificate@50 {
        messages {
            Request@1: CertificateQuery
            Result@2: CertificateCheck
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }

    operation UnlockSecrets@51 {
        messages {
            Request@1: RootProof
            Result@2: SecretsStatus
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }
}
