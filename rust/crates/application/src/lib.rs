#![doc = include_str!("../README.md")]
pub use auth::{credentials::Credential, passkey, password};
pub use backup;
pub use sources::git;
pub use sources::{github, registry, remote};
pub mod archive;
pub mod assets;
pub mod discovery;
pub mod limits;
pub mod local;
use std::{num::NonZeroUsize, sync::Arc};

#[derive(Debug)]
pub struct Services {
    /// Public origin advertised to service-account workloads by Connect.
    pub member_api: Option<datamodel::wire::ApiEndpoint>,
    /// None follows committed settings on a log dedicated to one tenant.
    pub backup: Option<backup::Config>,
    pub backup_policy: backup::Policy,
    pub expensive_limit: NonZeroUsize,
    pub provider_limit: NonZeroUsize,
    pub transfer_limit: NonZeroUsize,
    pub limits: limits::Limits,
    pub git: Arc<dyn git::Provider>,
    pub network: Option<discovery::Network>,
    pub releases: Option<std::path::PathBuf>,
    pub passkeys: std::collections::HashMap<[u8; 32], Arc<passkey::Webauthn>>,
    pub archives: std::collections::HashMap<[u8; 32], Arc<dyn archive::Target>>,
    pub assets: Arc<dyn assets::Store>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            member_api: None,
            backup: None,
            backup_policy: backup::Policy::default(),
            expensive_limit: 2.try_into().unwrap(),
            provider_limit: 16.try_into().unwrap(),
            transfer_limit: 32.try_into().unwrap(),
            limits: Default::default(),
            git: Arc::new(git::PublicCatalog::default()),
            network: None,
            releases: None,
            passkeys: Default::default(),
            archives: Default::default(),
            assets: Arc::new(assets::Memory::default()),
        }
    }
}

impl Services {
    /// Called after the engine authorizes discovery. A configured GitHub
    /// credential is borrowed only for the matching provider call.
    pub fn validate_repository(
        &self,
        request: &git::Check,
        token: Option<&Credential>,
    ) -> git::Findings {
        validate_repository(self.git.as_ref(), request, token)
    }
}

fn validate_repository(
    provider: &dyn git::Provider,
    request: &git::Check,
    token: Option<&Credential>,
) -> git::Findings {
    let token = github::repository(&request.url)
        .and(token)
        .map(|c| c.0.as_slice());
    let snapshot = provider.snapshot(&request.url, token);
    git::inspect(request, snapshot.as_deref())
}

pub mod work;

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct CheckProvider;
    impl git::Provider for CheckProvider {
        fn snapshot(&self, url: &str, token: Option<&[u8]>) -> Option<Arc<git::Snapshot>> {
            if url == "https://github.com/team/repo" {
                assert_eq!(token, Some(b"private".as_slice()));
            } else {
                assert_eq!(token, None);
            }
            None
        }
    }

    #[test]
    fn credential_is_only_lent_to_the_matching_origin() {
        let services = Services {
            git: Arc::new(CheckProvider),
            ..Default::default()
        };
        let token = Credential(b"private".to_vec());
        for url in [
            "https://github.com/team/repo",
            "https://github.com.example/team/repo",
            "https://example.org/team/repo",
        ] {
            let check = git::Check {
                url: url.into(),
                ..Default::default()
            };
            let findings = services.validate_repository(&check, Some(&token));
            assert!(!findings.checks[0].ok);
        }
    }
}
pub mod certificate;
pub mod pki;
