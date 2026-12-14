//! Network execution is private to the discovery service.
use crate::{
    Credential, git, github, registry,
    work::{Busy, Completion, Executor},
};
use sources::remote::{Error, Remote};
use std::{sync::Arc, time::Duration};
use tokio::{runtime::Handle, sync::Semaphore};

#[derive(Debug)]
pub enum Lookup {
    Git(git::Check, Option<Credential>),
    Image(registry::Check),
    Releases(String),
}

#[derive(Debug)]
pub enum Found {
    Source(git::Findings),
    Releases(Vec<github::Release>),
}

pub type Response = Result<Found, Error>;

#[derive(Debug)]
pub struct Network {
    slots: Arc<Semaphore>,
    remote: Remote,
}

impl Network {
    pub fn new(max_requests: std::num::NonZeroUsize) -> Result<Self, Error> {
        Ok(Self {
            slots: Arc::new(Semaphore::new(max_requests.get())),
            remote: Remote::new()?,
        })
    }

    fn submit(
        &self,
        runtime: &Handle,
        query: Lookup,
        done: Completion<Response>,
    ) -> Result<(), Busy> {
        let slot = self.slots.clone().try_acquire_owned().map_err(|_| Busy)?;
        let client = self.remote.clone();
        runtime.spawn(async move {
            let lookup = async {
                match query {
                    Lookup::Git(check, token) => client
                        .inspect(&check, token.as_ref().map(|t| t.0.as_slice()))
                        .await
                        .map(Found::Source),
                    Lookup::Image(check) => client.image(&check).await.map(Found::Source),
                    Lookup::Releases(tag) => client.releases(&tag).await.map(Found::Releases),
                }
            };
            let result = tokio::time::timeout(Duration::from_secs(30), lookup)
                .await
                .unwrap_or(Err(Error::Unavailable));
            drop(slot);
            done.complete(result)
        });
        Ok(())
    }
}
impl crate::Services {
    /// A local catalog lookup can finish in this turn. A dispatched
    /// lookup owns the completion until the result reaches the inbox.
    pub fn discover(
        &self,
        executor: &Executor,
        query: Lookup,
        done: Completion<Response>,
    ) -> Result<Option<Response>, Busy> {
        if let (Some(dir), Lookup::Releases(tag)) = (&self.releases, &query) {
            let (dir, tag) = (dir.clone(), tag.clone());
            executor.provider(done, move || {
                github::installed(&dir, &tag).map(Found::Releases)
            })?;
            return Ok(None);
        }
        if let Some(network) = &self.network
            && !matches!(&query, Lookup::Git(c, _) if github::repository(&c.url).is_none())
        {
            network.submit(&executor.runtime, query, done)?;
            return Ok(None);
        }
        let Lookup::Git(check, token) = query else {
            return Ok(Some(Err(Error::Unavailable)));
        };
        if self.git.in_memory() {
            return Ok(Some(Ok(Found::Source(
                self.validate_repository(&check, token.as_ref()),
            ))));
        }
        let provider = self.git.clone();
        executor.provider(done, move || {
            Ok(Found::Source(crate::validate_repository(
                provider.as_ref(),
                &check,
                token.as_ref(),
            )))
        })?;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    #[test]
    fn async_manager_has_its_own_budget_and_needs_no_ambient_runtime() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let network = Network::new(1.try_into().unwrap()).unwrap();
        let occupied = network.slots.clone().try_acquire_owned().unwrap();
        let (tx, rx) = channel();
        // Exercise async admission and completion without making a network request.
        let lookup = || {
            Lookup::Image(registry::Check {
                image: "unsupported.example/team/app".into(),
                list_tags: true,
            })
        };
        let reply = || {
            let tx = tx.clone();
            Completion::new(move |result| tx.send(result).unwrap())
        };
        assert_eq!(
            network.submit(runtime.handle(), lookup(), reply()),
            Err(Busy)
        );
        drop(occupied);
        network.submit(runtime.handle(), lookup(), reply()).unwrap();
        let Found::Source(result) = rx.recv_timeout(Duration::from_secs(3)).unwrap().unwrap()
        else {
            panic!()
        };
        assert!(!result.checks[0].ok);
    }
}
