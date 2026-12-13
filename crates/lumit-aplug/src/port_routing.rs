use crate::describe::Ports;
use crate::instance::HostError;
use crate::ipc::proto::PortSetup;

pub(crate) struct PortRouting {
    pub main_in: usize,
    pub main_out: usize,
    pub channels: u32,
    pub key: Option<(usize, u32)>,
}

impl PortRouting {
    pub fn from_ports(ports: &Ports, setup: PortSetup) -> Result<Self, HostError> {
        let input = ports.main_input().ok_or(HostError::BusRefused)?;
        let output = ports.main_output().ok_or(HostError::BusRefused)?;
        let key = if setup.sidechain {
            let port = ports.sidechain().ok_or(HostError::BusRefused)?;
            let index = ports
                .inputs
                .iter()
                .position(|candidate| candidate.id == port.id)
                .ok_or(HostError::BusRefused)?;
            Some((index, port.channels))
        } else {
            None
        };
        Ok(Self {
            main_in: ports
                .inputs
                .iter()
                .position(|port| port.id == input.id)
                .ok_or(HostError::BusRefused)?,
            main_out: ports
                .outputs
                .iter()
                .position(|port| port.id == output.id)
                .ok_or(HostError::BusRefused)?,
            channels: if setup.mono { 1 } else { 2 },
            key,
        })
    }
}
