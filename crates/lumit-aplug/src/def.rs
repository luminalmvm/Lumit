//! A described plugin, as an entry in the effect catalogue, and the driver
//! that actually plays sound through it.
//!
//! # In plain terms
//!
//! [`schema`](crate::schema) wrote a plugin's *declaration* in Lumit's words;
//! this writes its *behaviour*. Two halves, and they are deliberately apart:
//!
//! * [`AudioEffectDef`] is the catalogue entry — one value implementing the
//!   same [`EffectDef`] trait every built-in implements, so nothing
//!   downstream can tell an EQ plugin from a Gaussian blur except by what it
//!   does. **Both plugin standards collapse into this one type**: VST3 mints
//!   the same declaration as CLAP, and nothing after describe changed to let it.
//! * [`AudioHost`] is where the sound goes. One method per thing the chain
//!   worker needs — a block, the latency, the blob to save — and two
//!   implementations behind it: [`LocalHost`], which loads the plugin into this
//!   process and is for tests, and the broker host AP2 lands, which is what
//!   ships. The seam exists now so that the shipping one drops in without
//!   anything above it noticing (the OFX lesson).
//!
//! Local and brokered calls check out their instance or connection for one
//! operation, then return it. The lock only protects that transfer.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use lumit_core::fx::{
    audio_chain::AudioProcessor,
    params::ParamId,
    registry::{AudioOpenContext, EffectDef},
    schema::EffectSchema,
};
use serde::{Deserialize, Serialize};

use crate::abi::{AnyInstance, AnyModule};
use crate::describe::PluginDescriptor;
use crate::exclusive::Exclusive;
use crate::instance::HostError;
use crate::ipc::broker::{Broker, BrokerError};
use crate::ipc::proto::{Bring, InstanceId, PortSetup};
use crate::process::{Block, ParamEvent, INTERLEAVED_LEN};
use crate::schema::{value_routes, ValueRoute};

/// What one live plugin is brought up with.
///
/// The **order** these are applied in is the whole point of the struct, and it
/// is the one in [`crate::HOST_ACTIONS`]: the state first, because it is the
/// plugin's own memory of itself, then the parameters, because they are the
/// project's — **properties win over stale state**
/// (docs/impl/audio-plugins.md §4).
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct InstanceSetup {
    pub plugin_id: String,
    pub state: Option<Vec<u8>>,
    pub params: Vec<(u32, f64)>,
    /// The rate the bake runs at, in hertz: the export's own, not the
    /// preview's, so a 96 kHz export activates the plugin at 96 kHz.
    pub rate: u32,
    /// Whether this is an export. Offline means no deadline and the plugin may
    /// take its slower, better path (§3).
    pub offline: bool,
}

impl InstanceSetup {
    #[must_use]
    pub fn to_bring(&self) -> Bring {
        Bring {
            plugin_id: self.plugin_id.clone(),
            state: self.state.clone(),
            params: self.params.clone(),
            rate: self.rate,
            offline: self.offline,
            ports: PortSetup::default(),
        }
    }
}

/// Where an audio plugin's blocks actually come from.
///
/// **Never called with any lock held**, and never from a rebuild path: a block
/// may block on somebody else's code.
pub trait AudioHost: Send + Sync {
    fn editor_is_open(&self) -> bool {
        false
    }

    fn process_routed(
        &self,
        input: &[f32],
        _sidechain: Option<&[f32]>,
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError> {
        self.process(input, output, events, steady)
    }

    /// One block. `input` and `output` are Lumit's **interleaved** stereo,
    /// [`INTERLEAVED_LEN`] samples each; the de-interleaving happens inside.
    ///
    /// `events` need not be sorted — the boundary sorts them, because CLAP
    /// calls an unsorted list undefined and real plugins crash on one.
    /// `steady` is the running frame count since the chain started.
    ///
    /// # Errors
    ///
    /// Whatever the plugin refused. A caller turns that into one dry block and
    /// a strike (§3), never into a stopped mix.
    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError>;

    /// The latency the plugin reports, in samples.
    fn latency(&self) -> u32;

    /// The blob to write into the `.lum`. Never parsed, always round-tripped.
    ///
    /// # Errors
    ///
    /// [`HostError::NoExtension`] for a plugin that saves nothing, which is a
    /// perfectly ordinary plugin.
    fn save(&self) -> Result<Vec<u8>, HostError>;
}

/// A plugin loaded into **this** process, of either standard.
///
/// For tests, and for anything Lumit itself ships. The shipping arrangement for
/// third-party code is the broker (AP2): a plugin that dies must cost one block
/// rather than the session, and no amount of care in this file achieves that.
pub struct LocalHost {
    running: Exclusive<Running>,
    latency: u32,
    warning: Option<String>,
}

struct Running {
    instance: AnyInstance,
    block: Block,
    #[cfg(windows)]
    editor: crate::gestures::Gestures,
    #[cfg(windows)]
    events: Vec<ParamEvent>,
    #[cfg(windows)]
    project_params: std::collections::BTreeSet<u32>,
    #[cfg(windows)]
    editor_snapshot: Option<Option<u64>>,
}

#[cfg(windows)]
impl LocalHost {
    pub fn stage_audio(&self, events: &[ParamEvent]) -> bool {
        self.with(|running| {
            running.editor.with_values(events, &mut running.events);
            match &mut running.instance {
                AnyInstance::Vst3(plugin) => plugin.stage(&running.events),
                AnyInstance::Clap(_) => false,
            }
        })
    }

    pub fn prepare_audio(&self) {
        self.with(|running| {
            if let AnyInstance::Vst3(plugin) = &mut running.instance {
                plugin.prepare(&running.events);
            }
        });
    }

    pub fn process_staged(
        &self,
        input: &[f32],
        sidechain: Option<&[f32]>,
        output: &mut [f32],
        steady: i64,
    ) -> Result<bool, HostError> {
        self.with(|running| {
            running.block.load(input);
            running.block.load_sidechain(sidechain.unwrap_or_default());
            let feedback = match &mut running.instance {
                AnyInstance::Vst3(plugin) => plugin.process_prepared(&mut running.block)?,
                AnyInstance::Clap(plugin) => {
                    running.block.set_events(&running.events);
                    plugin.process(&mut running.block, steady)?;
                    false
                }
            };
            running.block.store(output);
            Ok(feedback)
        })
    }

    pub fn take_feedback(&self, updates: &mut crate::vst3::ControllerUpdates) {
        self.with(|running| {
            if let AnyInstance::Vst3(plugin) = &mut running.instance {
                plugin.take_feedback(updates);
            }
        });
    }
}

impl LocalHost {
    pub fn show_editor(
        &self,
        title: &str,
        placement: crate::ipc::proto::EditorPlacement,
    ) -> Result<(), HostError> {
        #[cfg(windows)]
        {
            let (mount, before) = self.with(|running| {
                let mount = running.instance.prepare_editor()?;
                let before = if mount.is_some() {
                    running.instance.take_editor_edits(|_| {});
                    running
                        .instance
                        .snapshot_state()
                        .ok()
                        .as_deref()
                        .map(state_hash)
                } else {
                    None
                };
                Ok::<_, HostError>((mount, before))
            })?;
            let Some(mount) = mount else {
                return Ok(());
            };
            let editor = mount.open(title, placement)?;
            self.with(|running| {
                running.instance.install_editor(editor)?;
                running
                    .instance
                    .take_editor_edits(|edit| running.editor.update(edit));
                running.editor_snapshot = Some(before);
                Ok(())
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (title, placement);
            Err(HostError::EditorUnavailable)
        }
    }

    pub fn editor_tick(&self) {
        #[cfg(windows)]
        self.with(|running| {
            running.instance.editor_tick();
            running
                .instance
                .take_editor_edits(|edit| running.editor.update(edit));
        });
    }

    pub fn accept_editor(&self, through: u64) {
        #[cfg(windows)]
        self.with(|running| running.editor.accept(through));
        #[cfg(not(windows))]
        let _ = through;
    }

    pub fn detach_editor(&self, close: bool) -> (bool, Option<[i32; 2]>) {
        #[cfg(windows)]
        {
            let (visible, editor, origin) = self.with(|running| {
                if !close && running.instance.editor_visible() {
                    return (true, None, None);
                }
                let (editor, origin) = running.instance.detach_editor();
                (false, editor, origin)
            });
            drop(editor);
            (visible, origin)
        }
        #[cfg(not(windows))]
        {
            let _ = close;
            (false, None)
        }
    }

    pub fn editor_status(
        &self,
        visible: bool,
        origin: Option<[i32; 2]>,
    ) -> Result<crate::ipc::proto::EditorStatus, HostError> {
        #[cfg(windows)]
        {
            let (edits, state) = self.with(|running| {
                let before = running.editor_snapshot;
                if !visible {
                    running.editor_snapshot = None;
                }
                running
                    .instance
                    .take_editor_edits(|edit| running.editor.update(edit));
                let (edits, dirty) = running.editor.take(!visible);
                let dirty = dirty
                    || edits
                        .iter()
                        .flat_map(|edit| &edit.points)
                        .any(|p| !running.project_params.contains(&p.param));
                let capture = dirty || (!visible && before.is_some());
                if capture && !edits.is_empty() {
                    let latest = edits
                        .iter()
                        .flat_map(|edit| &edit.points)
                        .map(|p| (p.param, p.value))
                        .collect::<std::collections::BTreeMap<_, _>>();
                    let events: Vec<_> = latest
                        .into_iter()
                        .map(|(id, value)| ParamEvent { time: 0, id, value })
                        .collect();
                    running.instance.flush_editor_params(&events);
                }
                let state = if capture {
                    running.instance.snapshot_state().ok().filter(|bytes| {
                        let hash = Some(state_hash(bytes));
                        if visible {
                            running.editor_snapshot = Some(hash);
                        }
                        before.flatten() != hash
                    })
                } else {
                    None
                };
                (edits, state)
            });
            let now = std::time::Instant::now();
            let edits = edits.into_iter().map(|edit| edit.report(now)).collect();
            Ok(crate::ipc::proto::EditorStatus {
                visible,
                edits,
                state,
                origin,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (visible, origin);
            Err(HostError::EditorUnavailable)
        }
    }

    /// Bring one plugin up, in the order [`crate::HOST_ACTIONS`] pins.
    ///
    /// # Errors
    ///
    /// The plugin refused to be created, to initialise, to activate, or to
    /// start processing. A refused **state blob** or a plugin with no
    /// parameters at all is not an error: it degrades to a
    /// [`LocalHost::warning`] and the plugin still plays, which is CLAP's whole
    /// design and docs/12 §1's rule about losing nothing.
    pub fn open(module: &AnyModule, setup: &InstanceSetup) -> Result<Self, HostError> {
        Self::open_routed(module, setup, PortSetup::default())
    }

    pub fn open_routed(
        module: &AnyModule,
        setup: &InstanceSetup,
        ports: PortSetup,
    ) -> Result<Self, HostError> {
        let mut instance = module.create(&setup.plugin_id)?;
        let mut warning = None;

        if let Some(bytes) = &setup.state {
            if let Err(error) = instance.load_state(bytes) {
                warning = Some(error.to_string());
            }
        } else {
            instance.initialise_default_state();
        }

        let events: Vec<ParamEvent> = setup
            .params
            .iter()
            .map(|(id, value)| ParamEvent {
                time: 0,
                id: *id,
                value: *value,
            })
            .collect();
        if !events.is_empty() {
            if let Err(error) = instance.flush_params(&events) {
                warning = Some(error.to_string());
            }
        }

        if setup.offline {
            instance.set_offline(true);
        }

        instance.activate_routed(f64::from(setup.rate), ports)?;
        instance.start_processing()?;
        let latency = instance.latency();
        #[cfg(windows)]
        let project_params = setup.params.iter().map(|(id, _)| *id).collect();

        Ok(Self {
            running: Exclusive::new(Running {
                instance,
                block: Block::new(),
                #[cfg(windows)]
                editor: Default::default(),
                #[cfg(windows)]
                events: Vec::new(),
                #[cfg(windows)]
                project_params,
                #[cfg(windows)]
                editor_snapshot: None,
            }),
            latency,
            warning,
        })
    }

    /// What went wrong bringing this plugin up that did not stop it coming up.
    ///
    /// Read as a **key** by the seam that badges the layer, never shown
    /// verbatim.
    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// The three flags the plugin has raised since it was created.
    ///
    /// `restart` is how CLAP says "my latency changed"; AP3's chain worker acts
    /// on it by re-activating and re-placing.
    #[must_use]
    pub fn wants_restart(&self) -> bool {
        self.with(|running| running.instance.wants_restart())
    }

    fn with<T>(&self, body: impl FnOnce(&mut Running) -> T) -> T {
        self.running.with(body)
    }
}

impl AudioHost for LocalHost {
    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError> {
        self.process_routed(input, None, output, events, steady)
    }

    fn process_routed(
        &self,
        input: &[f32],
        sidechain: Option<&[f32]>,
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError> {
        self.with(|running| {
            running.block.load(input);
            running.block.load_sidechain(sidechain.unwrap_or_default());
            #[cfg(windows)]
            let events = {
                running.editor.with_values(events, &mut running.events);
                &running.events
            };
            running
                .instance
                .process(&mut running.block, events, steady)?;
            running.block.store(output);
            Ok(())
        })
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn save(&self) -> Result<Vec<u8>, HostError> {
        self.with(|running| running.instance.snapshot_state())
    }
}

#[cfg(windows)]
fn state_hash(bytes: &[u8]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    bytes.hash(&mut hash);
    hash.finish()
}

pub const BLOCK_SAMPLES: usize = INTERLEAVED_LEN;

/// The lookahead a full ring buys: eight blocks, about eighty-five milliseconds
/// (docs/impl/audio-plugins.md §3).
///
/// The default margin for a block asked for through [`AudioHost::process`],
/// which carries no margin of its own. A chain worker that knows how far ahead
/// it actually is says so per block, through [`BlockJob::margin`].
pub const LOOKAHEAD_MARGIN: Duration = Duration::from_nanos(8 * 10_666_667);

pub struct BlockJob<'a> {
    pub input: &'a [f32],
    pub events: &'a [ParamEvent],
    pub steady: i64,
    /// How much lookahead the caller has left when it asks. This **is** the
    /// deadline, floored at one block period: a plugin gets exactly as long as
    /// the caller can afford to wait and not a second more (§3).
    pub margin: Duration,
}

impl<'a> BlockJob<'a> {
    #[must_use]
    pub fn new(input: &'a [f32], events: &'a [ParamEvent], steady: i64) -> Self {
        Self {
            input,
            events,
            steady,
            margin: LOOKAHEAD_MARGIN,
        }
    }
}

/// A plugin hosted **in a broker process** — the shipping arrangement
/// (docs/12 §1, docs/impl/audio-plugins.md §5).
///
/// One broker per module — a `.clap` file or a `.vst3` bundle — shared by every
/// plugin in it and by every
/// instance of every plugin in it. A module holding forty effects gets one
/// process and a serial control connection. Deadlines bound the pipe waits.
pub struct BrokerHost {
    pub(crate) broker: Arc<Exclusive<Broker>>,
    /// The plugin's own id, which is what the switched-off list names.
    plugin_id: String,
    pub(crate) instance: InstanceId,
    #[cfg(windows)]
    pub(crate) editor_open: std::sync::atomic::AtomicBool,
    latency: u32,
    warning: Option<String>,
}

impl BrokerHost {
    pub fn open(
        broker: Arc<Exclusive<Broker>>,
        setup: &InstanceSetup,
    ) -> Result<Self, BrokerError> {
        Self::open_routed(broker, setup, PortSetup::default())
    }

    pub fn open_routed(
        broker: Arc<Exclusive<Broker>>,
        setup: &InstanceSetup,
        ports: PortSetup,
    ) -> Result<Self, BrokerError> {
        let mut bring = setup.to_bring();
        bring.ports = ports;
        let created = broker.with(|broker| broker.create_instance(bring))?;
        Ok(Self {
            broker,
            plugin_id: setup.plugin_id.clone(),
            instance: created.instance,
            #[cfg(windows)]
            editor_open: std::sync::atomic::AtomicBool::new(false),
            latency: created.latency,
            warning: created.warning,
        })
    }

    #[must_use]
    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }

    /// One batch of blocks, which is how the chain worker fills its lookahead
    /// ring.
    ///
    /// `outputs` holds one whole block per job, back to back. Every job gets an
    /// answer: `Ok` for a block that came back, and `Err` carrying the sentence
    /// for one that did not — which the caller ships **dry**, with a ramp either
    /// side of the splice. A batch never stops early, because the block after a
    /// dead one is very often fine (the broker has already restarted by then).
    ///
    /// The **switched-off list is read once, here, at the top of the batch**: a
    /// plugin the user turns off mid-session stops being asked on the next
    /// batch, and none of its blocks reach a plugin at all.
    pub fn process_batch(
        &self,
        jobs: &[BlockJob<'_>],
        outputs: &mut [f32],
    ) -> Vec<Result<(), HostError>> {
        self.broker.with(|broker| {
            if broker.is_switched_off(&self.plugin_id) {
                outputs.fill(0.0);
                return jobs
                    .iter()
                    .map(|_| Err(HostError::Failed("the plugin is switched off".to_owned())))
                    .collect();
            }
            jobs.iter()
                .zip(outputs.chunks_mut(INTERLEAVED_LEN))
                .map(|(job, output)| {
                    broker
                        .process(
                            self.instance,
                            job.input,
                            output,
                            job.events,
                            job.steady,
                            job.margin,
                        )
                        .map_err(HostError::Failed)
                })
                .collect()
        })
    }
}

impl AudioHost for BrokerHost {
    #[cfg(windows)]
    fn editor_is_open(&self) -> bool {
        self.editor_open.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError> {
        self.process_routed(input, None, output, events, steady)
    }

    fn process_routed(
        &self,
        input: &[f32],
        sidechain: Option<&[f32]>,
        output: &mut [f32],
        events: &[ParamEvent],
        steady: i64,
    ) -> Result<(), HostError> {
        self.broker
            .with(|broker| {
                broker.process_routed(
                    self.instance,
                    input,
                    sidechain,
                    output,
                    events,
                    steady,
                    LOOKAHEAD_MARGIN,
                )
            })
            .map_err(HostError::Failed)
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn save(&self) -> Result<Vec<u8>, HostError> {
        self.broker
            .with(|broker| broker.save(self.instance))
            .map_err(|error| HostError::Failed(error.to_string()))
    }
}

impl Drop for BrokerHost {
    fn drop(&mut self) {
        self.broker.with(|broker| broker.destroy(self.instance));
    }
}

pub struct AudioEffectDef {
    schema: &'static EffectSchema,
    routes: Vec<ValueRoute>,
    defaults: Vec<(u32, f64)>,
    plugin_id: String,
    sidechain: Option<(String, u32)>,
}

impl AudioEffectDef {
    /// Build the definition for one described plugin.
    ///
    /// `schema` is the leaked declaration [`crate::schema::schema_of`] made
    /// from the same descriptor; the two are passed separately rather than
    /// derived here because the scan already has the schema in hand and leaking
    /// a second copy of it would be a second answer to the same question.
    #[must_use]
    pub fn new(descriptor: &PluginDescriptor, schema: &'static EffectSchema) -> Self {
        Self {
            schema,
            routes: value_routes(descriptor),
            defaults: descriptor.defaults(),
            plugin_id: descriptor.id.clone(),
            sidechain: descriptor
                .ports
                .sidechain()
                .map(|port| (port.name.clone(), port.channels)),
        }
    }

    #[must_use]
    pub fn routes(&self) -> &[ValueRoute] {
        &self.routes
    }

    /// The plugin parameter one schema row addresses. A CLAP parameter id or a
    /// VST3 `ParamID` — the same `u32` either way, which is why one route table
    /// serves both.
    #[must_use]
    pub fn plugin_param(&self, row: ParamId) -> Option<u32> {
        self.routes
            .iter()
            .find(|route| route.id == row)
            .map(|route| route.param)
    }

    #[must_use]
    pub fn defaults(&self) -> &[(u32, f64)] {
        &self.defaults
    }

    #[must_use]
    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    #[must_use]
    pub fn setup(
        &self,
        state: Option<Vec<u8>>,
        values: &[(ParamId, f64)],
        rate: u32,
    ) -> InstanceSetup {
        let mut params = self.defaults.clone();
        for (row, value) in values {
            if let Some(id) = self.plugin_param(*row) {
                if let Some(slot) = params.iter_mut().find(|(known, _)| *known == id) {
                    slot.1 = *value;
                } else {
                    params.push((id, *value));
                }
            }
        }
        InstanceSetup {
            plugin_id: self.plugin_id.clone(),
            state,
            params,
            rate,
            offline: false,
        }
    }
}

impl EffectDef for AudioEffectDef {
    fn schema(&self) -> &'static EffectSchema {
        self.schema
    }

    /// An audio effect touches no picture at all, so the render path skips it
    /// and the registry-agreement test excuses it from needing a GPU entry.
    fn is_image_op(&self) -> bool {
        false
    }

    /// One live instance of this plugin, in a broker process.
    ///
    /// This is the whole of the mix seam from the catalogue's side: the mixer
    /// walks a layer's stack, asks every definition in it this question, and
    /// the ones that answer *are* the layer's insert chain, in stack order.
    ///
    /// `None` rather than an error for every way it can fail to come up — the
    /// broker will not start, the module will not describe, the plugin is
    /// switched off — because there is one thing to do about any of them: leave
    /// the link out and let the sound through dry.
    fn open_audio(
        &self,
        state: Option<Vec<u8>>,
        values: &[(ParamId, f64)],
        rate: u32,
        offline: bool,
    ) -> Option<Arc<dyn AudioProcessor>> {
        self.open_audio_routed(
            state,
            values,
            rate,
            AudioOpenContext {
                offline,
                ..Default::default()
            },
        )
    }

    fn audio_sidechain(&self) -> Option<(&str, u32)> {
        self.sidechain
            .as_ref()
            .map(|(name, channels)| (name.as_str(), *channels))
    }

    fn open_audio_routed(
        &self,
        state: Option<Vec<u8>>,
        values: &[(ParamId, f64)],
        rate: u32,
        context: AudioOpenContext,
    ) -> Option<Arc<dyn AudioProcessor>> {
        // A switched-off plugin is refused before any of its code runs (the
        // switched-off rule, kept for audio): the chain heals around the
        // missing link, the sound goes through dry, and the badge comes from
        // the bridge reading the same list rather than from a block that was
        // never asked for.
        if crate::ipc::broker::session_disabled()
            .lock()
            .is_ok_and(|list| list.contains(&self.plugin_id))
        {
            return None;
        }
        let binding = crate::catalogue::current(self.schema.match_name)?;
        if !std::ptr::eq(binding.definition, self) {
            return None;
        }
        let mut setup = self.setup(state, values, rate);
        setup.offline = context.offline;
        let ports = PortSetup {
            mono: !context.layout.is_stereo(),
            sidechain: context.sidechain && self.sidechain.is_some(),
        };
        #[cfg(windows)]
        if let Some(id) = context.live_effect {
            let host = crate::editor::playback_instance(id, &binding.module, &setup, ports).ok()?;
            return Some(Arc::new(HostedAudio::new(host, self.routes.clone())));
        }
        let broker = if context.live_effect.is_some() {
            crate::ipc::broker::module_broker(&binding.module).ok()?
        } else {
            crate::ipc::broker::render_broker(&binding.module).ok()?
        };
        let host = Arc::new(BrokerHost::open_routed(broker, &setup, ports).ok()?);
        Some(Arc::new(HostedAudio::new(host, self.routes.clone())))
    }
}

/// One open plugin, wearing the engine's own words.
///
/// The whole of the translation is the parameter ids: the engine addresses a
/// row by its [`ParamId`] hash and the plugin by its own stable `u32`, and
/// [`ValueRoute`] is the map between them, worked out once at describe. Both
/// standards land here — VST3's front end fills the same routes from its own
/// `ParamID`s, and nothing below this line changed to let it.
pub struct HostedAudio {
    host: Arc<dyn AudioHost>,
    routes: Vec<ValueRoute>,
    /// The sentence the most recent refused block carried, for the calm badge
    /// (AP5). Behind a mutex because [`AudioProcessor::process`] takes `&self`;
    /// uncontended by construction — one instance is driven by one bake.
    last_error: Mutex<Option<String>>,
}

impl HostedAudio {
    #[must_use]
    pub fn new(host: Arc<dyn AudioHost>, mut routes: Vec<ValueRoute>) -> Self {
        routes.sort_by_key(|route| route.id);
        Self {
            host,
            routes,
            last_error: Mutex::new(None),
        }
    }
}

impl AudioProcessor for HostedAudio {
    fn editor_is_open(&self) -> bool {
        self.host.editor_is_open()
    }

    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        values: &[(ParamId, f64)],
        steady: i64,
    ) -> bool {
        self.process_with_sidechain(input, None, output, values, steady)
    }

    fn process_with_sidechain(
        &self,
        input: &[f32],
        sidechain: Option<&[f32]>,
        output: &mut [f32],
        values: &[(ParamId, f64)],
        steady: i64,
    ) -> bool {
        // One event per row this block carries a number for, at the block's
        // first frame — the ~10 ms control rate the Volume envelope already
        // uses. A row the plugin does not know is simply not routed.
        let events: Vec<ParamEvent> = values
            .iter()
            .filter_map(|(id, value)| {
                let at = self
                    .routes
                    .binary_search_by_key(id, |route| route.id)
                    .ok()?;
                let route = &self.routes[at];
                Some(ParamEvent {
                    time: 0,
                    id: route.param,
                    value: *value,
                })
            })
            .collect();
        match self
            .host
            .process_routed(input, sidechain, output, &events, steady)
        {
            Ok(()) => true,
            Err(error) => {
                // Kept, not shown: the bake that ships the block dry reads it
                // off the link and files the badge (AP5).
                if let Ok(mut held) = self.last_error.lock() {
                    *held = Some(error.to_string());
                }
                false
            }
        }
    }

    fn latency(&self) -> u32 {
        self.host.latency()
    }

    fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok()?.clone()
    }
}
