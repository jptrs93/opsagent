import "entities/core"

type SourceCheck {
    space_id@2: core.Space.id
    definition@3: core.SourceRef
    source@1: oneof {
        type Repository {
            url@1: string
            branch@2: ?string
            commit@3: ?string
            flake_path@4: ?string
            list_branches@5: bool
            list_commits@6: bool
        }@1
        type Image {
            image@1: string
            list_tags@2: bool
        }@2
    }
}

type SourceFindings {
    checks@1: []type Finding {
        field@1: string
        ok@2: bool
        message@3: string
    }
    branches@2: ?[]string
    versions@3: ?[]Version
}

type Release {
    version@1: Version
    binaries@2: []type Binary {
        architecture@1: core.Node.NodeReported.CpuArchitecture
        sha256@2: [32]u8
        reconciler_sha256@3: [32]u8
    }
}

protocol Client@1 {
    /// Check selections against the named definition. No credential is returned.
    operation ValidateRepository@34 {
        messages {
            Request@1: SourceCheck
            Result@2: SourceFindings
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            may_deploy@1 {
                prose "The author holds deployment.write and source.use in the specified space. The source is currently available there and its origin matches the request exactly. Never forward credentials to a caller-selected alternative origin."
            }
        }
    }

    /// List available software releases for a version.
    operation Releases@35 {
        messages {
            Request@1: string
            Result@2: []Release
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }
    }
}
