use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

#[derive(Default)]
pub(super) enum Lazy {
    #[default]
    Idle,
    Building(Receiver<lumit_flow::FlowEngine>),
    Ready(Box<lumit_flow::FlowEngine>),
}

impl Lazy {
    pub(super) fn get(
        &mut self,
        gpu: Option<&lumit_gpu::GpuContext>,
    ) -> Result<&mut lumit_flow::FlowEngine, String> {
        loop {
            match self {
                Lazy::Ready(engine) => return Ok(&mut **engine),
                Lazy::Idle => *self = start(gpu),
                Lazy::Building(done) => match done.recv_timeout(Duration::from_millis(4)) {
                    Ok(engine) => *self = Lazy::Ready(Box::new(engine)),
                    Err(RecvTimeoutError::Disconnected) => {
                        *self = Lazy::Ready(Box::new(super::flow_engine_for(gpu)));
                    }
                    Err(RecvTimeoutError::Timeout) if crate::cancel::requested() => {
                        return Err(crate::cancel::CANCELLED.to_owned());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                },
            }
        }
    }
}

fn start(gpu: Option<&lumit_gpu::GpuContext>) -> Lazy {
    let (send, done) = std::sync::mpsc::sync_channel(1);
    let ctx = gpu.map(lumit_gpu::GpuContext::clone_handle);
    let built = std::thread::Builder::new()
        .name("flow engine".into())
        .spawn(move || {
            let _ = send.send(super::flow_engine_for(ctx.as_ref()));
        });
    match built {
        Ok(_) => Lazy::Building(done),
        Err(_) => Lazy::Ready(Box::new(super::flow_engine_for(gpu))),
    }
}
