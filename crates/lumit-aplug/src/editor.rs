use crate::def::InstanceSetup;
use crate::ipc::broker::{Broker, BrokerConfig, BrokerError};
use crate::ipc::proto::{BrokerMessage, InstanceId, PortSetup};
use std::path::Path;

pub struct EditorChanges {
    pub params: Vec<(u32, f64)>,
    pub state: Option<Vec<u8>>,
}

pub struct EditorSession {
    broker: Broker,
    instance: InstanceId,
    initial_state: Option<Vec<u8>>,
    initial_params: Vec<(u32, f64)>,
}

impl EditorSession {
    pub fn open(
        module: &Path,
        setup: &InstanceSetup,
        title: String,
        ports: PortSetup,
    ) -> Result<Self, BrokerError> {
        let mut broker = Broker::spawn(BrokerConfig::new(module))?;
        let mut bring = setup.to_bring();
        bring.ports = ports;
        let instance = broker.create_instance(bring)?.instance;
        let initial_state = broker.save(instance).ok();
        broker.show_editor(instance, title)?;
        Ok(Self {
            broker,
            instance,
            initial_state,
            initial_params: setup.params.clone(),
        })
    }

    pub fn poll(&mut self, close: bool) -> Result<Option<EditorChanges>, BrokerError> {
        match self.broker.read_editor(self.instance, close)? {
            BrokerMessage::EditorOpen => Ok(None),
            BrokerMessage::EditorClosed { mut params, state } => {
                params.retain(|(id, value)| {
                    value.is_finite()
                        && self.initial_params.iter().any(|(initial_id, initial)| {
                            id == initial_id
                                && (*initial - *value).abs() > 1e-6 * initial.abs().max(1.0)
                        })
                });
                let state = (state != self.initial_state).then_some(state).flatten();
                Ok(Some(EditorChanges { params, state }))
            }
            _ => Err(BrokerError::Unexpected(
                "something other than an editor status",
            )),
        }
    }
}
