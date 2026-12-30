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
    /// Require deployment view access, including for deleted deployments.
    /// Return retained configurations and statuses newest block first.
    /// Independent Ingress versions are outside deployment history.
    /// Within a block, list the newest write first across both partitions.
    /// For the same write, list configurations first, then statuses by
    /// instance ID and newest version.
    /// Include final instances. The node observation time does not order writes.
    operation DeploymentHistory@6 {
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
    operation RecentlyDeleted@31 {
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
            scope@1 {
                prose "Listing a deleted Deployment requires deployment.view on it."
            }
        }
    }

    /// List available source versions for a deployment.
    operation DeploymentVersions@32 {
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
                prose "The deployment is live. Listing upstream versions requires deployment.view and source.use in its space. Check current availability before any lookup."
            }
        }
    }

    /// Trim the repository and create or advance its NixStoreGeneration
    /// once per accepted request. Return the scoped receipt on commit.
    operation ResetNixStore@33 {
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
                prose "Only a user acting in person with cluster.configure may reset the Nix stores in TrustedLeader."
            }
        }
    }
}
