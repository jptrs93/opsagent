import "entities/core"
import "entities/reported"
import "materialised"
import "projections"
import "wire"

type DeploymentChanges {
    entries@1: []oneof {
        projections.Wrapper<reported.InstanceStatus>@1
        projections.Wrapper<core.Deployment>@2
    }
    instances@2: []core.Instance
}

type DeletedFilter {
    limit@1: u32
    space_id@2: ?u64
    offset@3: u32
}

type DeletedPage {
    total@1: u32
    items@2: []type DeletedDeployment {
        last@1: projections.Wrapper<core.Deployment>
        deleted@2: materialised.WriteMetadata
    }
}

type VersionQuery {
    deployment_id@1: u64
    selected_branch@2: ?string
}

type SourceVersions {
    source@1: oneof {
        type RepositoryVersions {
            branches@1: []string
            selected_branch@2: string
            commits@3: []Version
        }@1
        type ImageVersions {
            tags@1: []Version
        }@2
    }
}

protocol Client@1 {
    reserve @37
    /// Require deployment view access, including for deleted deployments.
    /// Return retained configurations and statuses newest block first.
    /// Within a block, list configurations then statuses, newest write first
    /// in each stream. Break status ties by instance ID then newest version.
    /// Include final instances. The node observation time does not order writes.
    operation DeploymentHistory@7 {
        messages {
            Request@1: u64
            Result@2: DeploymentChanges
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view@1 {
                prose "Reading the history of a Deployment requires deployment.view on it, live or deleted."
            }
        }
    }

    /// Filter by space and deployment view access before counting and paging.
    /// Order by deletion write descending, then ID ascending. Limits outside
    /// 1 through 200 select 25 items.
    operation RecentlyDeleted@35 {
        messages {
            Request@1: DeletedFilter
            Result@2: DeletedPage
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            scope@2 {
                prose "Listing a deleted Deployment requires deployment.view on it."
            }
        }
    }

    /// List available source versions for a deployment.
    operation DeploymentVersions@36 {
        messages {
            Request@1: VersionQuery
            Result@2: SourceVersions
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            view@1 {
                prose "Reading the versions of a Deployment requires deployment.view on it. The deployment is live."
            }
        }
    }

    /// Require cluster update access. Trim the repository and advance its reset
    /// version once per accepted request. Return the scoped receipt on commit.
    operation ResetNixStore@38 {
        messages {
            Request@1: string
            Result@2: wire.BlockFrame
            Refused@3: Failure
        }

        transitions {
            start on client.Request -> Processing
            Processing on server.Result -> end
            Processing on server.Refused -> end
        }

        laws access {
            cluster_configure@1 {
                prose "Resetting the Nix stores requires cluster.configure."
            }
        }
    }
}
