use vst3::ComPtr;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, BusDirections_, IAudioProcessor, IAudioProcessorTrait,
    SpeakerArr, SpeakerArrangement,
};
use vst3::Steinberg::{kResultOk, kResultTrue};

use crate::instance::HostError;
use crate::process::{BLOCK_FRAMES, CHANNELS};

#[derive(Default)]
pub(crate) struct Buses {
    inputs: Side,
    outputs: Side,
}

#[derive(Default)]
struct Side {
    buffers: Vec<AudioBusBuffers>,
    planes: Vec<*mut f32>,
    unused: Vec<f32>,
}

impl Buses {
    #[allow(clippy::unnecessary_cast)]
    pub(crate) fn arrange(
        &mut self,
        processor: &ComPtr<IAudioProcessor>,
        inputs: &[u32],
        outputs: &[u32],
    ) -> Result<(), HostError> {
        let (ins, outs) = (BusDirections_::kInput, BusDirections_::kOutput);
        let now = |direction, index: usize| {
            let mut found: SpeakerArrangement = SpeakerArr::kEmpty;
            // SAFETY: the plugin's own function, with a writable arrangement.
            let said = unsafe {
                processor.getBusArrangement(
                    direction as i32,
                    i32::try_from(index).unwrap_or(0),
                    &mut found,
                )
            };
            (said == kResultOk).then_some(found)
        };
        let wanted = |direction, buses: &[u32]| -> Vec<SpeakerArrangement> {
            (0..buses.len().max(1))
                .map(|index| match index {
                    0 => SpeakerArr::kStereo,
                    _ => now(direction, index).unwrap_or(SpeakerArr::kEmpty),
                })
                .collect()
        };
        let (mut asked_in, mut asked_out) = (wanted(ins, inputs), wanted(outs, outputs));
        // SAFETY: the plugin's own function, with one arrangement per bus each
        // way, while the plugin is inactive.
        let arranged = unsafe {
            processor.setBusArrangements(
                asked_in.as_mut_ptr(),
                i32::try_from(asked_in.len()).unwrap_or(1),
                asked_out.as_mut_ptr(),
                i32::try_from(asked_out.len()).unwrap_or(1),
            )
        };
        let stereo = |direction| now(direction, 0) == Some(SpeakerArr::kStereo);
        if arranged != kResultOk && arranged != kResultTrue && !(stereo(ins) && stereo(outs)) {
            return Err(HostError::BusRefused);
        }
        self.inputs = Side::of(inputs);
        self.outputs = Side::of(outputs);
        Ok(())
    }

    pub(crate) fn filled(
        &mut self,
        input: &mut [*mut f32; CHANNELS],
        output: &mut [*mut f32; CHANNELS],
    ) -> (&mut [AudioBusBuffers], &mut [AudioBusBuffers]) {
        self.inputs.unused.fill(0.0);
        (self.inputs.filled(input), self.outputs.filled(output))
    }
}

impl Side {
    fn of(channels: &[u32]) -> Self {
        let widest = channels.iter().skip(1).max().map_or(0, |n| *n as usize);
        let mut unused = vec![0.0; if widest > 0 { BLOCK_FRAMES } else { 0 }];
        let mut planes = vec![unused.as_mut_ptr(); widest];
        let buffers = (0..channels.len().max(1))
            .map(|index| match channels.get(index) {
                Some(wide) if index > 0 => buffers(*wide, u64::MAX, &mut planes),
                _ => buffers(0, 0, &mut []),
            })
            .collect();
        Self {
            buffers,
            planes,
            unused,
        }
    }

    fn filled(&mut self, main: &mut [*mut f32; CHANNELS]) -> &mut [AudioBusBuffers] {
        let _ = &self.planes;
        if let Some(first) = self.buffers.first_mut() {
            *first = buffers(CHANNELS as u32, 0, main);
        }
        &mut self.buffers
    }
}

fn buffers(channels: u32, silent: u64, planes: &mut [*mut f32]) -> AudioBusBuffers {
    AudioBusBuffers {
        numChannels: i32::try_from(channels).unwrap_or(0),
        silenceFlags: silent,
        __field0: AudioBusBuffers__type0 {
            channelBuffers32: planes.as_mut_ptr(),
        },
    }
}
