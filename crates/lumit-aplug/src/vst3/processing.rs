use super::Vst3Instance;
use crate::instance::HostError;
use crate::ipc::proto::PortSetup;
use crate::process::{Block, ParamEvent, BLOCK_FRAMES, CHANNELS};
use vst3::ComPtr;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, BusDirections_, IAudioProcessorTrait, IComponentTrait, IEditControllerTrait,
    IParameterChanges, MediaTypes_, ProcessData, ProcessModes_, ProcessSetup, SymbolicSampleSizes_,
};
use vst3::Steinberg::{kNotImplemented, kResultOk};

impl Vst3Instance {
    /// Prepare the plugin for 512-frame blocks at `rate` hertz, on a stereo
    /// pair.
    ///
    /// The buses are negotiated here rather than at describe because
    /// `setBusArrangements` is an inactive-state call that changes what the
    /// plugin *is*: v1 hosts stereo effect plugins, main in and main out, and
    /// every other bus is left inactive (§4).
    ///
    /// # Errors
    ///
    /// [`HostError::BusRefused`] when the plugin will not take a stereo pair,
    /// and [`HostError::ActivateRefused`].
    pub fn activate(&mut self, rate: f64) -> Result<(), HostError> {
        self.activate_routed(rate, PortSetup::default())
    }

    pub(crate) fn activate_routed(
        &mut self,
        rate: f64,
        setup_ports: PortSetup,
    ) -> Result<(), HostError> {
        if self.activated {
            return Ok(());
        }
        let route = self.arrange_ports(setup_ports)?;

        // The mains carry the layer's sound; anything else — an aux, a
        // sidechain — is switched off rather than fed silence.
        for (is_input, direction) in [
            (true, BusDirections_::kInput),
            (false, BusDirections_::kOutput),
        ] {
            let count = self.bus_count(is_input);
            for index in 0..count {
                let i = index as usize;
                let on = u8::from(if is_input {
                    i == route.main_in || route.key.is_some_and(|(key, _)| i == key)
                } else {
                    i == route.main_out
                });
                // SAFETY: `index` is below the count the plugin reported.
                unsafe {
                    self.component.activateBus(
                        MediaTypes_::kAudio as i32,
                        direction as i32,
                        index,
                        on,
                    );
                }
            }
        }

        let mut setup = ProcessSetup {
            processMode: if self.offline {
                ProcessModes_::kOffline as i32
            } else {
                ProcessModes_::kRealtime as i32
            },
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: i32::try_from(BLOCK_FRAMES).unwrap_or(i32::MAX),
            sampleRate: rate,
        };
        // SAFETY: the plugin's own function, with a live setup, while inactive.
        if unsafe { self.processor.setupProcessing(&mut setup) } != kResultOk {
            return Err(HostError::ActivateRefused);
        }
        // SAFETY: the plugin's own function, after a successful setup.
        if unsafe { self.component.setActive(1) } != kResultOk {
            return Err(HostError::ActivateRefused);
        }
        self.inputs
            .resize_with(self.bus_count(true).max(0) as usize, empty_bus);
        self.outputs
            .resize_with(self.bus_count(false).max(0) as usize, empty_bus);
        self.routing = Some(route);
        self.activated = true;
        Ok(())
    }

    pub fn start_processing(&mut self) -> Result<(), HostError> {
        if self.processing {
            return Ok(());
        }
        if !self.activated {
            return Err(HostError::StartRefused);
        }
        // SAFETY: the plugin's own function, after a successful `setActive`.
        let result = unsafe { self.processor.setProcessing(1) };
        if result != kResultOk && result != kNotImplemented {
            return Err(HostError::Failed(format!(
                "setProcessing returned {result}"
            )));
        }
        self.processing = true;
        Ok(())
    }

    pub fn process(&mut self, block: &mut Block, events: &[ParamEvent]) -> Result<(), HostError> {
        if !self.processing {
            return Err(HostError::NotProcessing);
        }
        self.load_changes(events);

        let route = self.routing.as_ref().ok_or(HostError::BusRefused)?;
        if route.key.is_some_and(|(_, channels)| channels == 1) {
            block.fold_sidechain();
        }
        let (input, output, sidechain) = block.routed_planes();
        // Separate in and out, always: in-place is where plugin bugs live (§9).
        let (in_left, in_right) = input.split_at_mut(BLOCK_FRAMES);
        let (out_left, out_right) = output.split_at_mut(BLOCK_FRAMES);
        let mut in_planes: [*mut f32; CHANNELS] = [in_left.as_mut_ptr(), in_right.as_mut_ptr()];
        let mut out_planes: [*mut f32; CHANNELS] = [out_left.as_mut_ptr(), out_right.as_mut_ptr()];

        let (key_left, key_right) = sidechain.split_at_mut(BLOCK_FRAMES);
        let mut key_planes = [key_left.as_mut_ptr(), key_right.as_mut_ptr()];
        self.inputs[route.main_in] = bus_buffers(&mut in_planes, route.channels);
        self.outputs[route.main_out] = bus_buffers(&mut out_planes, route.channels);
        if let Some((i, channels)) = route.key {
            self.inputs[i] = bus_buffers(&mut key_planes, channels);
        }
        let changes = self
            .changes
            .to_com_ptr::<IParameterChanges>()
            .ok_or(HostError::ProcessFailed)?;
        self.outgoing.reset();
        let outgoing = self.controller.as_ref().and_then(|_| {
            self.outgoing.to_com_ptr::<IParameterChanges>()
        });

        let mut data = ProcessData {
            processMode: if self.offline {
                ProcessModes_::kOffline as i32
            } else {
                ProcessModes_::kRealtime as i32
            },
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: i32::try_from(BLOCK_FRAMES).unwrap_or(i32::MAX),
            numInputs: self.inputs.len() as i32,
            numOutputs: self.outputs.len() as i32,
            inputs: self.inputs.as_mut_ptr(),
            outputs: self.outputs.as_mut_ptr(),
            inputParameterChanges: changes.as_ptr(),
            outputParameterChanges: outgoing
                .as_ref()
                .map_or(std::ptr::null_mut(), ComPtr::as_ptr),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: std::ptr::null_mut(),
        };

        // Denormals off for the call and restored after it, as both standards
        // assume (§3).
        let _denormals = lumit_core::fx::audio_chain::Denormals::on();
        // SAFETY: every pointer in `data` is to a live local that outlives this
        // call, the planes are `numSamples` long, and the plugin is in the
        // processing state VST3 requires.
        if unsafe { self.processor.process(std::ptr::addr_of_mut!(data)) } != kResultOk {
            return Err(HostError::ProcessFailed);
        }
        if !self.changes.is_empty() || !self.outgoing.is_empty() {
            self.refresh_controller();
        }
        if route.channels == 1 {
            block.repeat_mono_output();
        }
        self.remember_changes();
        Ok(())
    }

    /// Lay this block's values into the queues: the project's baseline first,
    /// then whatever automation this block carries over the top.
    fn load_changes(&self, events: &[ParamEvent]) {
        self.changes.reset();
        for (id, plain) in &self.initial {
            if self.applied.contains_key(id) || events.iter().any(|event| event.id == *id) {
                continue;
            }
            self.queue_change(*id, 0, *plain);
        }
        let mut sorted: Vec<&ParamEvent> = events.iter().collect();
        sorted.sort_by_key(|event| event.time);
        for event in sorted {
            let offset = i32::try_from(event.time).unwrap_or(0);
            self.queue_change(event.id, offset, event.value);
        }
    }

    fn queue_change(&self, id: u32, at: i32, plain: f64) {
        let value = self.normalise(id, plain);
        if value.is_finite() && (at != 0 || self.applied.get(&id) != Some(&value)) {
            self.changes.point(id, at, value);
        }
    }

    fn remember_changes(&mut self) {
        let applied = &mut self.applied;
        self.changes.for_latest(|id, value| {
            applied.insert(id, value);
        });
    }

    fn refresh_controller(&self) {
        let Some(controller) = self.controller.as_ref() else { return; };
        let update = |id, value: f64| unsafe {
            if value.is_finite() && (controller.getParamNormalized(id) - value).abs() > 1e-8 {
                controller.setParamNormalized(id, value);
            }
        };
        self.changes.for_latest(update);
        self.outgoing.for_latest(update);
    }

    #[cfg(windows)]
    pub(crate) fn flush_editor_params(&mut self, events: &[ParamEvent]) {
        self.load_changes(events);
        let Some(changes) = self.changes.to_com_ptr::<IParameterChanges>() else {
            return;
        };
        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: 0,
            numInputs: 0,
            numOutputs: 0,
            inputs: std::ptr::null_mut(),
            outputs: std::ptr::null_mut(),
            inputParameterChanges: changes.as_ptr(),
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: std::ptr::null_mut(),
        };
        if unsafe { self.processor.process(std::ptr::addr_of_mut!(data)) } == kResultOk {
            self.remember_changes();
        }
    }

    /// One plain value as the queue carries it. **Asked of the controller every
    /// time** — never cached, because a plugin re-scales its ranges out of a
    /// state blob (§9's second trap).
    fn normalise(&self, id: u32, plain: f64) -> f64 {
        match self.controller.as_ref() {
            // SAFETY: the controller's own function, on a live controller, from
            // the one thread that drives this instance.
            Some(controller) => unsafe { controller.plainParamToNormalized(id, plain) },
            None => plain.clamp(0.0, 1.0),
        }
    }

    pub fn stop_processing(&mut self) {
        if !self.processing {
            return;
        }
        self.processing = false;
        // SAFETY: the plugin's own function, paired with the `setProcessing`
        // that succeeded.
        unsafe { self.processor.setProcessing(0) };
    }

    /// Undo [`Vst3Instance::activate`]. Stops processing first: a plugin may not
    /// be deactivated while it is processing.
    pub fn deactivate(&mut self) {
        self.stop_processing();
        if !self.activated {
            return;
        }
        self.activated = false;
        // SAFETY: the plugin's own function, paired with the `setActive` that
        // succeeded.
        unsafe { self.component.setActive(0) };
    }
}

fn empty_bus() -> AudioBusBuffers {
    AudioBusBuffers {
        numChannels: 0,
        silenceFlags: 0,
        __field0: vst3::Steinberg::Vst::AudioBusBuffers__type0 {
            channelBuffers32: std::ptr::null_mut(),
        },
    }
}

fn bus_buffers(planes: &mut [*mut f32; CHANNELS], channels: u32) -> AudioBusBuffers {
    vst3::Steinberg::Vst::AudioBusBuffers {
        numChannels: channels as i32,
        silenceFlags: 0,
        __field0: vst3::Steinberg::Vst::AudioBusBuffers__type0 {
            channelBuffers32: planes.as_mut_ptr(),
        },
    }
}
