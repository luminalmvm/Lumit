use crate::{
    describe::Ports, instance::HostError, ipc::proto::PortSetup, port_routing::PortRouting,
};
use vst3::Steinberg::Vst::{BusDirections_, IAudioProcessorTrait, SpeakerArr};
use vst3::Steinberg::{kResultOk, kResultTrue};

use super::Vst3Instance;

impl Vst3Instance {
    pub(crate) fn describe_compatible_ports(&self) -> Option<Ports> {
        [false, true].into_iter().find_map(|mono| {
            let setup = PortSetup {
                mono,
                sidechain: false,
            };
            self.arrange_ports(setup).ok().map(|(_, ports)| ports)
        })
    }

    pub(super) fn arrange_ports(
        &self,
        setup: PortSetup,
    ) -> Result<(PortRouting, Ports), HostError> {
        let ports = self.ports();
        let route = PortRouting::from_ports(&ports, setup)?;
        let main = arrangement(route.channels);
        let mut inputs = self.arrangements(true, ports.inputs.len());
        let mut outputs = self.arrangements(false, ports.outputs.len());
        *inputs.get_mut(route.main_in).ok_or(HostError::BusRefused)? = main;
        *outputs
            .get_mut(route.main_out)
            .ok_or(HostError::BusRefused)? = main;
        if let Some((index, channels)) = route.key {
            *inputs.get_mut(index).ok_or(HostError::BusRefused)? = arrangement(channels);
        }
        let arranged = unsafe {
            self.processor.setBusArrangements(
                inputs.as_mut_ptr(),
                inputs.len() as i32,
                outputs.as_mut_ptr(),
                outputs.len() as i32,
            )
        };
        let actual = self.ports();
        if actual
            .main_input()
            .is_some_and(|port| port.channels == route.channels)
            && actual
                .main_output()
                .is_some_and(|port| port.channels == route.channels)
            && (route.key.is_none() || arranged == kResultOk || arranged == kResultTrue)
        {
            Ok((route, actual))
        } else {
            Err(HostError::BusRefused)
        }
    }

    fn arrangements(&self, input: bool, buses: usize) -> Vec<u64> {
        let direction = if input {
            BusDirections_::kInput
        } else {
            BusDirections_::kOutput
        };
        (0..buses as i32)
            .map(|index| {
                let mut arrangement = 0;
                unsafe {
                    self.processor
                        .getBusArrangement(direction as i32, index, &mut arrangement);
                }
                arrangement
            })
            .collect()
    }
}

fn arrangement(channels: u32) -> u64 {
    if channels == 1 {
        SpeakerArr::kMono
    } else {
        SpeakerArr::kStereo
    }
}
