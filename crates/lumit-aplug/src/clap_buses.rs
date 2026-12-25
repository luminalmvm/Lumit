use clap_sys::audio_buffer::clap_audio_buffer;

use crate::describe::{PortInfo, Ports};
use crate::process::{BLOCK_FRAMES, CHANNELS};

#[derive(Default)]
pub(crate) struct Buses {
    inputs: Side,
    outputs: Side,
}

#[derive(Default)]
struct Side {
    buffers: Vec<clap_audio_buffer>,
    planes: Vec<*mut f32>,
    unused: Vec<f32>,
}

impl Buses {
    pub(crate) fn of(ports: &Ports) -> Self {
        Self {
            inputs: Side::of(&ports.inputs),
            outputs: Side::of(&ports.outputs),
        }
    }

    pub(crate) fn filled(
        &mut self,
        input: &mut [*mut f32; CHANNELS],
        output: &mut [*mut f32; CHANNELS],
    ) -> (&mut [clap_audio_buffer], &mut [clap_audio_buffer]) {
        self.inputs.unused.fill(0.0);
        (self.inputs.filled(input), self.outputs.filled(output))
    }
}

impl Side {
    fn of(ports: &[PortInfo]) -> Self {
        let widest = ports.iter().skip(1).map(|port| port.channels).max();
        let widest = widest.unwrap_or(0) as usize;
        let mut unused = vec![0.0; if widest > 0 { BLOCK_FRAMES } else { 0 }];
        let mut planes = vec![unused.as_mut_ptr(); widest];
        let mut buffers = vec![buffer(0, &mut [])];
        let extra = ports.iter().skip(1);
        buffers.extend(extra.map(|port| buffer(port.channels, &mut planes)));
        Self {
            buffers,
            planes,
            unused,
        }
    }

    fn filled(&mut self, main: &mut [*mut f32; CHANNELS]) -> &mut [clap_audio_buffer] {
        let _ = &self.planes;
        if let Some(first) = self.buffers.first_mut() {
            *first = buffer(CHANNELS as u32, main);
        }
        &mut self.buffers
    }
}

fn buffer(channels: u32, planes: &mut [*mut f32]) -> clap_audio_buffer {
    clap_audio_buffer {
        data32: planes.as_mut_ptr(),
        data64: std::ptr::null_mut(),
        channel_count: channels,
        latency: 0,
        constant_mask: 0,
    }
}
