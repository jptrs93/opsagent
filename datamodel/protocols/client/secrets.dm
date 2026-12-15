import "entities/core"
import "wire"

type GeneratePassword {
    key@1: string
    /// SystemSpace: a system secret, which has no space
    space@2: oneof {
        type SystemSpace {
        }@1
        type NamedSpace {
            id@1: u64
        }@2
    }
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

        laws access {
            create@1 {
                prose "Generating a Secret requires what the access laws of Secret require for creating one. A service account generates none."
            }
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

        laws access {
            reveal@1 {
                prose "Revealing a Secret requires secret.reveal on it. Revealing a system secret that is not internal requires cluster.configure. An internal secret is revealed to no author."
            }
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

        laws access {
            reveal@1 {
                prose "Checking the certificate in a Secret requires secret.reveal on it. Checking that of a system secret that is not internal requires cluster.configure. An internal secret is read for no author."
            }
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

        laws access {
            root_key@1 {
                prose "The author is a root key that is not revoked."
            }
        }
    }
}
