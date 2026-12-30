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

/// Administration uses the same serial owner as tunnel requests. Only
/// the host can submit these messages. They have no connection identity.
#[derive(Debug)]
pub(super) enum EngineMessage {
    Input(Input),
    Control {
        tenant: blocklog::TenantId,
        submission: Box<datamodel::protocols::ControlSubmission>,
        reply: tokio::sync::oneshot::Sender<engine::Result<()>>,
    },
    Retire {
        tenant: blocklog::TenantId,
        control_seq: u32,
        write: Box<datamodel::entities::core::ControlWrite>,
        reply: tokio::sync::oneshot::Sender<engine::Result<engine::Engine>>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct EngineSender {
    pub inbox: Sender<EngineMessage>,
    pub owner: Thread,
}

impl EngineSender {
    pub(super) fn send(&self, input: Input) -> io::Result<()> {
        self.post(EngineMessage::Input(input))
    }

    pub(super) fn post(&self, input: EngineMessage) -> io::Result<()> {
        self.inbox
            .send(input)
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        self.owner.unpark();
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub(super) struct OutboundRouter {
    pub replay: crate::node_subscription::ReplayPool,
    pub inboxes: Vec<Sender<Event>>,
    pub stopping: Arc<AtomicBool>,
}

impl OutboundRouter {
    pub(super) fn ask(&self, ask: crate::secrets::Ask) -> io::Result<()> {
        if self.inboxes[ask.member.application]
            .send(Event::Ask(Box::new(ask)))
            .is_err()
            && !self.stopping.load(Ordering::Acquire)
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }

    pub(super) fn answer(&self, answer: crate::secrets::Answer) -> io::Result<()> {
        if self.inboxes[answer.member.application]
            .send(Event::Answer(Box::new(answer)))
            .is_err()
            && !self.stopping.load(Ordering::Acquire)
        {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }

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
