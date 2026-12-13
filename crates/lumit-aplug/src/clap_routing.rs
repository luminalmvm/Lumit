use crate::describe::Ports;
use crate::instance::HostError;
use crate::ipc::proto::PortSetup;
use crate::port_routing::PortRouting;
use crate::process::BLOCK_FRAMES;
use clap_sys::audio_buffer::clap_audio_buffer;

struct Planes {
    silent: Vec<f32>,
    pointers: Vec<*mut f32>,
}

impl Planes {
    fn new(channels: u32) -> Self {
        Self {
            silent: vec![0.0; channels as usize * BLOCK_FRAMES],
            pointers: vec![std::ptr::null_mut(); channels as usize],
        }
    }

    fn buffer(&mut self, data: Option<&mut [f32]>) -> clap_audio_buffer {
        self.silent.fill(0.0);
        let samples = data.unwrap_or(&mut self.silent);
        for (pointer, plane) in self
            .pointers
            .iter_mut()
            .zip(samples.chunks_exact_mut(BLOCK_FRAMES))
        {
            *pointer = plane.as_mut_ptr();
        }
        clap_audio_buffer {
            data32: self.pointers.as_mut_ptr(),
            data64: std::ptr::null_mut(),
            channel_count: self.pointers.len() as u32,
            latency: 0,
            constant_mask: 0,
        }
    }
}

pub(crate) struct ClapRouting {
    port: PortRouting,
    ins: Vec<Planes>,
    outs: Vec<Planes>,
    inputs: Vec<clap_audio_buffer>,
    outputs: Vec<clap_audio_buffer>,
}

impl ClapRouting {
    pub fn new(ports: Ports, setup: PortSetup) -> Result<Self, HostError> {
        let port = PortRouting::from_ports(&ports, setup)?;
        if ports.inputs[port.main_in].channels != port.channels
            || ports.outputs[port.main_out].channels != port.channels
            || ports
                .inputs
                .iter()
                .chain(&ports.outputs)
                .any(|p| p.channels > 64)
        {
            return Err(HostError::BusRefused);
        }
        Ok(Self {
            port,
            ins: ports
                .inputs
                .iter()
                .map(|p| Planes::new(p.channels))
                .collect(),
            outs: ports
                .outputs
                .iter()
                .map(|p| Planes::new(p.channels))
                .collect(),
            inputs: Vec::with_capacity(ports.inputs.len()),
            outputs: Vec::with_capacity(ports.outputs.len()),
        })
    }

    pub fn mono(&self) -> bool {
        self.port.channels == 1
    }

    pub fn mono_key(&self) -> bool {
        self.port.key.is_some_and(|(_, channels)| channels == 1)
    }

    pub fn buffers(
        &mut self,
        input: &mut [f32],
        output: &mut [f32],
        sidechain: &mut [f32],
    ) -> (&[clap_audio_buffer], &mut [clap_audio_buffer]) {
        self.inputs.clear();
        self.outputs.clear();
        let mut input = Some(input);
        let mut output = Some(output);
        let mut sidechain = Some(sidechain);
        for (index, port) in self.ins.iter_mut().enumerate() {
            let data = if index == self.port.main_in {
                input.take()
            } else if self.port.key.is_some_and(|(key, _)| key == index) {
                sidechain.take()
            } else {
                None
            };
            self.inputs.push(port.buffer(data));
        }
        for (index, port) in self.outs.iter_mut().enumerate() {
            self.outputs
                .push(port.buffer(if index == self.port.main_out {
                    output.take()
                } else {
                    None
                }));
        }
        (&self.inputs, &mut self.outputs)
    }
}
