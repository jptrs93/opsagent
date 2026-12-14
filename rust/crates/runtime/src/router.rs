use crate::{Input, Output, application::Event};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    thread::Thread,
};

#[derive(Clone, Debug)]
pub(super) struct EngineSender {
    pub inbox: Sender<Input>,
    pub owner: Thread,
}

impl EngineSender {
    pub(super) fn send(&self, input: Input) -> io::Result<()> {
        self.inbox
            .send(input)
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.owner.unpark();
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(super) struct OutboundRouter {
    pub inboxes: Vec<Sender<Event>>,
    pub stopping: Arc<AtomicBool>,
}

impl OutboundRouter {
    pub(super) fn send(&self, output: Output) -> io::Result<()> {
        let connection = match &output {
            Output::Send { connection, .. } | Output::Close { connection } => connection,
        };
        if self.inboxes[connection.application]
            .send(Event::Engine(output))
            .is_err()
            && !self.stopping.load(Ordering::Acquire)
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }
}
