//! Services send results to the owner once. Only a slow synchronous
//! provider or expensive derivation needs a Tokio blocking thread.
use std::{fmt, num::NonZeroUsize, sync::Arc};
use tokio::{runtime::Handle, sync::Semaphore};

pub struct Completion<T>(Box<dyn FnOnce(T) + Send>);

impl<T> fmt::Debug for Completion<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Completion")
    }
}

impl<T> Completion<T> {
    pub fn new(send: impl FnOnce(T) + Send + 'static) -> Self {
        Self(Box::new(send))
    }
    pub fn complete(self, result: T) {
        (self.0)(result)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Busy;

#[derive(Debug, Clone)]
pub struct Executor {
    pub runtime: Handle,
    expensive: Arc<Semaphore>,
    providers: Arc<Semaphore>,
}

impl Executor {
    pub fn new(runtime: Handle, expensive: NonZeroUsize, providers: NonZeroUsize) -> Self {
        Self {
            runtime,
            expensive: Arc::new(Semaphore::new(expensive.get())),
            providers: Arc::new(Semaphore::new(providers.get())),
        }
    }

    pub fn expensive<T: Send + 'static>(
        &self,
        done: Completion<T>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<(), Busy> {
        self.blocking(&self.expensive, done, work)
    }

    pub(crate) fn provider<T: Send + 'static>(
        &self,
        done: Completion<T>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<(), Busy> {
        self.blocking(&self.providers, done, work)
    }

    pub fn async_provider<T: Send + 'static>(
        &self,
        done: Completion<T>,
        job: impl Future<Output = T> + Send + 'static,
    ) -> Result<(), Busy> {
        let slot = self
            .providers
            .clone()
            .try_acquire_owned()
            .map_err(|_| Busy)?;
        self.runtime.spawn(async move {
            let value = job.await;
            drop(slot);
            done.complete(value);
        });
        Ok(())
    }

    fn blocking<T: Send + 'static>(
        &self,
        slots: &Arc<Semaphore>,
        done: Completion<T>,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<(), Busy> {
        // Reserve before spawning. An overload never parks an owner or
        // builds a backlog of authentication work in Tokio's blocking queue.
        let slot = slots.clone().try_acquire_owned().map_err(|_| Busy)?;
        self.runtime.spawn_blocking(move || {
            let value = work();
            drop(slot);
            done.complete(value);
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, time::Duration};

    #[test]
    fn independent_budgets_and_no_waiting_for_capacity() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let one = NonZeroUsize::new(1).unwrap();
        let executor = Executor::new(runtime.handle().clone(), one, one);
        let (tx, rx) = channel();
        let (run, wait) = channel();
        let done = || {
            let tx = tx.clone();
            Completion::new(move |v| tx.send(v).unwrap())
        };
        executor
            .expensive(done(), move || wait.recv().unwrap())
            .unwrap();
        assert_eq!(executor.clone().expensive(done(), || 0), Err(Busy));
        executor.provider(done(), || 1).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 1);
        run.send(2).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 2);
        executor.expensive(done(), || 3).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), 3);
    }
}
