use super::Vst3Instance;
use crate::describe::PortInfo;
use crate::instance::HostError;
use crate::ipc::proto::PortSetup;
use crate::process::{Block, ParamEvent, BLOCK_FRAMES, CHANNELS};
use vst3::ComPtr;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, BusDirections_, IAudioProcessorTrait, IComponentTrait, IEditControllerTrait,
    IParameterChanges, MediaTypes_, ProcessData, ProcessModes_, ProcessSetup, SymbolicSampleSizes_,
};
use vst3::Steinberg::{kNotImplemented, kResultOk};

#[derive(Default)]
struct Conversions {
    values: std::collections::BTreeMap<(u32, u64), f64>,
    order: std::collections::VecDeque<(u32, u64)>,
}

impl Conversions {
    fn remember(&mut self, id: u32, plain: f64, value: f64) {
        let key = (id, plain.to_bits());
        if self.values.insert(key, value).is_none() {
            self.order.push_back(key);
            if self.order.len() > super::queues::MAX_QUEUES {
                if let Some(old) = self.order.pop_front() {
                    self.values.remove(&old);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct AudioState {
    previous: Vec<ParamEvent>,
    steady: bool,
    feedback: Vec<(u32, f64)>,
    conversions: Conversions,
}

impl Vst3Instance {
    pub(crate) fn stage(&mut self, events: &[ParamEvent]) -> bool {
        if self
            .handler
            .invalidated
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return true;
        }
        let previous = &self.audio.previous;
        if !self.audio.steady || previous.len() != events.len() {
            return true;
        }
        self.changes.reset();
        if previous == events {
            return false;
        }
        for (old, event) in previous.iter().zip(events) {
            if old.id != event.id || event.time != 0 {
                return true;
            }
            if old.value.to_bits() != event.value.to_bits() {
                let key = (event.id, event.value.to_bits());
                let Some(&value) = self.audio.conversions.values.get(&key) else {
                    return true;
                };
                self.queue_normalised(event.id, 0, value);
            }
        }
        self.audio.previous.copy_from_slice(events);
        false
    }

    pub(crate) fn prepare(&mut self, events: &[ParamEvent]) {
        if self
            .handler
            .invalidated
            .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            self.audio.steady = false;
            self.audio.conversions = Conversions::default();
        }
        let previous = std::mem::take(&mut self.audio.previous);
        if self.audio.steady
            && previous.len() == events.len()
            && previous
                .iter()
                .zip(events)
                .all(|(a, b)| a.id == b.id && b.time == 0)
        {
            self.changes.reset();
            for (a, b) in previous.iter().zip(events) {
                if a.value.to_bits() != b.value.to_bits() {
                    self.queue_event(b);
                }
            }
        } else {
            self.load_changes(events);
        }
        self.audio.steady = false;
        self.audio.previous = previous;
        self.audio.previous.clear();
        self.audio.previous.extend_from_slice(events);
    }

    pub(crate) fn process_prepared(&mut self, block: &mut Block) -> Result<bool, HostError> {
        self.audio.steady = false;
        self.process_loaded(block)?;
        self.audio.steady = self.audio.previous.iter().all(|event| event.time == 0);
        let feedback = &mut self.audio.feedback;
        if self.controller.is_none() {
            return Ok(false);
        }
        let empty = feedback.is_empty();
        if empty {
            self.changes
                .for_latest(|id, value| feedback.push((id, value)));
        }
        let mut record = |id, value| {
            if let Some((_, current)) = feedback.iter_mut().find(|(key, _)| *key == id) {
                *current = value;
            } else if feedback.len() < 2 * super::queues::MAX_QUEUES {
                feedback.push((id, value));
            }
        };
        if !empty {
            self.changes.for_latest(&mut record);
        }
        self.outgoing.for_latest(record);
        Ok(!feedback.is_empty())
    }

    pub(crate) fn take_feedback(&mut self, updates: &mut super::ControllerUpdates) {
        updates.controller.clone_from(&self.controller);
        updates.module = Some(self.module.clone());
        std::mem::swap(&mut self.audio.feedback, &mut updates.values);
    }
}

impl super::ControllerUpdates {
    pub fn deliver(&mut self) {
        if let Some(controller) = self.controller.take() {
            for (id, value) in self.values.drain(..) {
                update_controller(&controller, id, value);
            }
        } else {
            self.values.clear();
        }
        self.module = None;
    }
}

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
        let (route, ports) = self.arrange_ports(setup_ports)?;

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
        self.inputs = Buses::of(&ports.inputs);
        self.outputs = Buses::of(&ports.outputs);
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
        self.process_loaded(block)?;
        if !self.changes.is_empty() || !self.outgoing.is_empty() {
            self.refresh_controller();
        }
        Ok(())
    }

    fn process_loaded(&mut self, block: &mut Block) -> Result<(), HostError> {
        if !self.processing {
            return Err(HostError::NotProcessing);
        }
        let route = self.routing.as_ref().ok_or(HostError::BusRefused)?;
        if route.key.is_some_and(|(_, channels)| channels == 1) {
            block.fold_sidechain();
        }
        let (input, output, sidechain, context) = block.routed_planes();
        // Separate in and out, always: in-place is where plugin bugs live (§9).
        let (in_left, in_right) = input.split_at_mut(BLOCK_FRAMES);
        let (out_left, out_right) = output.split_at_mut(BLOCK_FRAMES);
        let mut in_planes: [*mut f32; CHANNELS] = [in_left.as_mut_ptr(), in_right.as_mut_ptr()];
        let mut out_planes: [*mut f32; CHANNELS] = [out_left.as_mut_ptr(), out_right.as_mut_ptr()];

        let (key_left, key_right) = sidechain.split_at_mut(BLOCK_FRAMES);
        let mut key_planes = [key_left.as_mut_ptr(), key_right.as_mut_ptr()];
        let (inputs, outputs) = (&mut self.inputs, &mut self.outputs);
        inputs.unused.fill(0.0);
        inputs.buffers[route.main_in] = bus_buffers(&mut in_planes, route.channels, 0);
        outputs.buffers[route.main_out] = bus_buffers(&mut out_planes, route.channels, 0);
        if let Some((i, channels)) = route.key {
            inputs.buffers[i] = bus_buffers(&mut key_planes, channels, 0);
        }
        let changes = self
            .changes
            .to_com_ptr::<IParameterChanges>()
            .ok_or(HostError::ProcessFailed)?;
        self.outgoing.reset();
        let outgoing = self
            .controller
            .as_ref()
            .and_then(|_| self.outgoing.to_com_ptr::<IParameterChanges>());

        let mut data = ProcessData {
            processMode: if self.offline {
                ProcessModes_::kOffline as i32
            } else {
                ProcessModes_::kRealtime as i32
            },
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            numSamples: i32::try_from(BLOCK_FRAMES).unwrap_or(i32::MAX),
            numInputs: inputs.buffers.len() as i32,
            numOutputs: outputs.buffers.len() as i32,
            inputs: inputs.buffers.as_mut_ptr(),
            outputs: outputs.buffers.as_mut_ptr(),
            inputParameterChanges: changes.as_ptr(),
            outputParameterChanges: outgoing
                .as_ref()
                .map_or(std::ptr::null_mut(), ComPtr::as_ptr),
            inputEvents: std::ptr::null_mut(),
            outputEvents: std::ptr::null_mut(),
            processContext: context,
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
        if route.channels == 1 {
            block.repeat_mono_output();
        }
        self.remember_changes();
        Ok(())
    }

    /// Lay this block's values into the queues: the project's baseline first,
    /// then whatever automation this block carries over the top.
    fn load_changes(&mut self, events: &[ParamEvent]) {
        self.changes.reset();
        for (id, plain) in &self.initial {
            if self.applied.contains_key(id) || events.iter().any(|event| event.id == *id) {
                continue;
            }
            self.queue_change(*id, 0, *plain);
        }
        if events.windows(2).all(|pair| pair[0].time <= pair[1].time) {
            for event in events {
                self.queue_event(event);
            }
            return;
        }
        let mut sorted: Vec<&ParamEvent> = events.iter().collect();
        sorted.sort_by_key(|event| event.time);
        for event in sorted {
            self.queue_event(event);
        }
    }

    fn queue_event(&mut self, event: &ParamEvent) {
        let offset = i32::try_from(event.time).unwrap_or(0);
        let value = self.normalise(event.id, event.value);
        self.audio
            .conversions
            .remember(event.id, event.value, value);
        self.queue_normalised(event.id, offset, value);
    }

    fn queue_change(&self, id: u32, at: i32, plain: f64) {
        self.queue_normalised(id, at, self.normalise(id, plain));
    }

    fn queue_normalised(&self, id: u32, at: i32, value: f64) {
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
        let Some(controller) = self.controller.as_ref() else {
            return;
        };
        let update = |id, value| update_controller(controller, id, value);
        self.changes.for_latest(update);
        self.outgoing.for_latest(update);
    }

    pub(crate) fn flush_editor_params(&mut self, events: &[ParamEvent]) {
        self.audio.steady = false;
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

fn update_controller(
    controller: &ComPtr<vst3::Steinberg::Vst::IEditController>,
    id: u32,
    value: f64,
) {
    unsafe {
        if value.is_finite() && (controller.getParamNormalized(id) - value).abs() > 1e-8 {
            controller.setParamNormalized(id, value);
        }
    }
}

#[derive(Default)]
pub(super) struct Buses {
    buffers: Vec<AudioBusBuffers>,
    _planes: Vec<*mut f32>,
    unused: Vec<f32>,
}

impl Buses {
    fn of(ports: &[PortInfo]) -> Self {
        let widest = ports.iter().map(|port| port.channels as usize).max();
        let mut unused = vec![0.0; BLOCK_FRAMES];
        let mut planes = vec![unused.as_mut_ptr(); widest.unwrap_or(0)];
        let buffers = ports
            .iter()
            .map(|port| bus_buffers(&mut planes, port.channels, u64::MAX))
            .collect();
        Self {
            buffers,
            _planes: planes,
            unused,
        }
    }
}

fn bus_buffers(planes: &mut [*mut f32], channels: u32, silent: u64) -> AudioBusBuffers {
    vst3::Steinberg::Vst::AudioBusBuffers {
        numChannels: channels as i32,
        silenceFlags: silent,
        __field0: vst3::Steinberg::Vst::AudioBusBuffers__type0 {
            channelBuffers32: planes.as_mut_ptr(),
        },
    }
}
