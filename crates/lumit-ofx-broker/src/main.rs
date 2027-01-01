//! `lumit-ofx-broker` — the program a plugin lives in.
//!
//! # In plain terms
//!
//! Lumit starts one of these per plugin bundle, hands it the bundle and a pipe,
//! and never loads the plugin itself. Everything the plugin does — describing
//! itself, asking for pictures, rendering — happens here, and every suite call
//! it makes lands in `lumit-ofx`'s own stub, in *this* process, where the memory
//! suite and the threading suite are answered on the spot and only clip images
//! and parameter values have to be asked for down the pipe.
//!
//! When it crashes, one frame is lost and Lumit starts another one. That is the
//! entire design (docs/12 §1, docs/impl/ofx-host.md §4).
//!
//! It reads two arguments — the `.ofx` binary inside the bundle, and the pipe
//! name — and speaks the protocol in `lumit_ofx::ipc::proto`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::ExitCode;

use interprocess::local_socket::RecvHalf;
use interprocess::local_socket::SendHalf;
use lumit_eval::epoch::Epoch;
use lumit_ofx::bundle::Bundle;
use lumit_ofx::describe::{describe_variants, Context, PluginDescriptor};
use lumit_ofx::gpu::{GpuRender, GPU_FAILURES_ALLOWED};
use lumit_ofx::image::{Frame16, RectI};
use lumit_ofx::instance::{time_key, Instance, ParamSnapshot};
use lumit_ofx::ipc::pipe::{self};
use lumit_ofx::ipc::proto::{
    BrokerMessage, FrameWanted, HostMessage, InstanceId, PROTOCOL_VERSION,
};
use lumit_ofx::ipc::shm::Ring;
use lumit_ofx::render::{render_with_prefetch, HostCancelScope, RenderError, RenderRequest};
use lumit_ofx::suites::message::{Question, Reply};

/// The protocol version this broker announces. Normally
/// [`PROTOCOL_VERSION`]; an environment variable overrides it so that a test
/// can watch the host refuse.
const PROTOCOL_ENV: &str = "LUMIT_OFX_BROKER_PROTOCOL";

fn main() -> ExitCode {
    lumit_tether::end_with_parent();
    let mut args = std::env::args_os().skip(1);
    let (Some(bundle), Some(pipe_name)) = (args.next(), args.next()) else {
        eprintln!("usage: lumit-ofx-broker <bundle.ofx> <pipe name>");
        return ExitCode::FAILURE;
    };
    let Some(pipe_name) = pipe_name.to_str().map(str::to_owned) else {
        eprintln!("the pipe name is not text");
        return ExitCode::FAILURE;
    };

    match run(&bundle, &pipe_name) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("lumit-ofx-broker: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(bundle_path: &std::ffi::OsStr, pipe_name: &str) -> Result<(), String> {
    // The credential, first thing, before the pipe and long before the plugin.
    // It arrives on standard input rather than on the command line, which every
    // process on the machine can read; reading it here and now means the
    // bundle's own code never runs while it is still there to be read.
    let secret = lumit_peer::Secret::from_stdin().map_err(|error| error.to_string())?;

    let stream = pipe::connect(pipe_name).map_err(|error| error.to_string())?;
    let (mut receiver, mut sender) = pipe::split(stream);

    // A nonce, and nothing else. Whoever is listening at that name gets this
    // much; it proves nothing and gives nothing away.
    let ours = lumit_peer::Nonce::generate().map_err(|error| error.to_string())?;
    say(&mut sender, &BrokerMessage::Ready { nonce: ours })?;

    // The host's answer to it. **This is the gate the plugin sits behind**: an
    // impostor at that endpoint cannot produce this, and the bundle is not
    // opened until it has.
    let HostMessage::Challenge { nonce, proof } =
        pipe::recv::<_, HostMessage>(&mut receiver).map_err(|error| error.to_string())?
    else {
        return Err("the host said something other than a challenge".into());
    };
    if !proof.matches(&lumit_peer::Proof::host(&secret, ours)) {
        return Err("the host on this pipe could not prove who it is".into());
    }

    let version = std::env::var(PROTOCOL_ENV)
        .ok()
        .and_then(|text| text.parse::<u32>().ok())
        .unwrap_or(PROTOCOL_VERSION);
    say(
        &mut sender,
        &BrokerMessage::Hello {
            version,
            proof: lumit_peer::Proof::broker(&secret, nonce),
        },
    )?;

    // The card first, so the host table the plugin reads at load says what
    // this machine really has (`lumit_ofx::gpu`).
    lumit_ofx::gpu::open_in_broker();

    let mut bundle = Bundle::open(bundle_path).map_err(|error| error.to_string())?;
    bundle.load();

    PIPE.set(Some(Pipe { sender, receiver }));
    lumit_ofx::suites::message::ask_with(ask);
    let mut session = Session {
        bundle,
        ring: None,
        described: Vec::new(),
        instances: BTreeMap::new(),
        gpu_failures: BTreeMap::new(),
    };
    let served = session.serve();
    drop(session);
    PIPE.set(None);
    served
}

fn say(sender: &mut SendHalf, message: &BrokerMessage) -> Result<(), String> {
    pipe::send(sender, message).map_err(|error| error.to_string())
}

struct Pipe {
    sender: SendHalf,
    receiver: RecvHalf,
}

thread_local! {
    static PIPE: RefCell<Option<Pipe>> = const { RefCell::new(None) };
}

fn send(message: &BrokerMessage) -> Result<(), String> {
    PIPE.with_borrow_mut(|link| match link {
        Some(link) => say(&mut link.sender, message),
        None => Err("the pipe is closed".into()),
    })
}

fn hear() -> Option<HostMessage> {
    PIPE.with_borrow_mut(|link| pipe::recv_host(&mut link.as_mut()?.receiver).ok())
}

fn ask(question: &Question<'_>) -> Option<Reply> {
    PIPE.try_with(|link| {
        let mut link = link.try_borrow_mut().ok()?;
        let link = link.as_mut()?;
        let text = question.text.to_owned();
        say(&mut link.sender, &BrokerMessage::Ask { text }).ok()?;
        match pipe::recv(&mut link.receiver).ok()? {
            HostMessage::Answer { reply } => Some(reply),
            _ => None,
        }
    })
    .ok()
    .flatten()
}

struct Live {
    plugin: usize,
    instance: Instance,
    gpu: Option<GpuRender>,
}

struct Session {
    bundle: Bundle,
    ring: Option<Ring>,
    /// The plugins that described themselves or that the host recalled, and
    /// where each sits in the bundle. The index into this list is what the host names.
    described: Vec<(usize, Option<PluginDescriptor>)>,
    instances: BTreeMap<InstanceId, Live>,
    gpu_failures: BTreeMap<usize, u32>,
}

impl Session {
    fn serve(&mut self) -> Result<(), String> {
        loop {
            let Some(message) = hear() else {
                // The host closing the pipe is the ordinary way this program
                // ends. It is not a failure and it is not reported as one.
                return Ok(());
            };
            match message {
                HostMessage::Shutdown => return Ok(()),
                other => self.handle(other)?,
            }
        }
    }

    fn handle(&mut self, message: HostMessage) -> Result<(), String> {
        match message {
            // The handshake happened before the bundle was opened, in `run`. A
            // second challenge, once the conversation is under way, is not a
            // host that wants re-authenticating — nothing in the protocol asks
            // for one — so it is refused rather than answered.
            HostMessage::Challenge { .. } => {
                Err("the host challenged twice on one connection".into())
            }
            HostMessage::Open { ring } => {
                self.ring = Ring::open(&ring).ok();
                // Say so, so the host can take the ring's name out of the
                // directory: on Unix the mapping outlives the name, and from
                // that point no third program can open it and the kernel
                // reclaims it when the last of us exits. Only when it really is
                // mapped — acknowledging a ring we failed to open would have
                // the host unlink a file we still need to try again through.
                // And say so when it is not, for the same host: silence here
                // cost it the whole handshake timeout on every spawn, regrow
                // and restart of a session that could not render anyway.
                self.reply(&if self.ring.is_some() {
                    BrokerMessage::RingOpened
                } else {
                    BrokerMessage::RingRefused
                })?;
                Ok(())
            }
            HostMessage::Describe { from, most } => {
                let (plugins, refused, left) = self.describe_part(from, most);
                let paths = plugins
                    .iter()
                    .map(|plugin| {
                        lumit_ofx::gpu::path_for(&plugin.identifier, plugin.version)
                            .map(|gpu| gpu.api)
                    })
                    .collect();
                self.reply(&BrokerMessage::Described {
                    plugins,
                    refused,
                    paths,
                    left,
                })
            }
            HostMessage::Recall { plugins } => {
                let all = self.recall(&plugins);
                self.reply(&BrokerMessage::Recalled { all })
            }
            HostMessage::CreateInstance {
                instance,
                plugin,
                context,
                params,
            } => self.create(instance, plugin, context, params),
            HostMessage::ParamSnapshot { instance, params } => {
                let Some(live) = self.instances.get(&instance) else {
                    return self.failed("parameters", "no such instance");
                };
                if live.instance.set_params(params).is_err() {
                    return self.failed("parameters", "the plugin rejected its values");
                }
                self.reply(&BrokerMessage::Done)
            }
            HostMessage::FramesNeeded { instance, time } => {
                let offsets = self.instances.get(&instance).and_then(|live| {
                    let plugin = self.bundle.plugins().get(live.plugin)?;
                    lumit_ofx::render::needed_offsets(plugin, &live.instance, time)
                        .ok()
                        .flatten()
                });
                self.reply(&BrokerMessage::FramesNeeded { offsets })
            }
            HostMessage::Press {
                instance,
                name,
                time,
                source,
            } => {
                let Some(live) = self.instances.get(&instance) else {
                    return self.failed("press", "no such instance");
                };
                let Some(plugin) = self.bundle.plugins().get(live.plugin) else {
                    return self.failed("press", "no such plugin in this bundle");
                };
                let frame = self
                    .ring
                    .as_ref()
                    .and_then(|ring| ring.read_frame(source.slot).ok())
                    .map(|(_, frame)| frame);
                let Some(frame) = frame else {
                    return self.failed("press", "the frame did not arrive");
                };
                // This call is as long as the plugin wants it to be. Looks
                // stays in here until its editor is closed.
                match live.instance.press(plugin, &name, time, &frame) {
                    Ok(settled) => self.reply(&BrokerMessage::Settled { settled }),
                    Err(status) => self.failed("press", &format!("{status:?}")),
                }
            }
            HostMessage::Settle { instance, time } => {
                let Some(live) = self.instances.get(&instance) else {
                    return self.failed("settle", "no such instance");
                };
                let Some(plugin) = self.bundle.plugins().get(live.plugin) else {
                    return self.failed("settle", "no such plugin in this bundle");
                };
                match live.instance.settle(plugin, time) {
                    Ok(settled) => self.reply(&BrokerMessage::Settled { settled }),
                    Err(status) => self.failed("settle", &format!("{status:?}")),
                }
            }
            HostMessage::RenderShared {
                instance,
                time,
                params,
                width,
                height,
                handle,
                allocation,
                stride,
                uuid,
                offsets,
            } => {
                use lumit_ofx::ipc::proto::SharedMiss;
                let plane = (|| {
                    #[cfg(windows)]
                    let handle = {
                        use std::os::windows::io::{FromRawHandle, OwnedHandle};
                        if handle == 0 || handle == u64::MAX {
                            return Err(SharedMiss::Incompatible);
                        }
                        unsafe { OwnedHandle::from_raw_handle(handle as _) }
                    };
                    #[cfg(unix)]
                    let handle = handle
                        .and_then(std::sync::Arc::into_inner)
                        .ok_or(SharedMiss::Import)?;
                    let live = self
                        .instances
                        .get(&instance)
                        .ok_or(SharedMiss::Incompatible)?;
                    let plugin = self
                        .bundle
                        .plugins()
                        .get(live.plugin)
                        .ok_or(SharedMiss::Incompatible)?;
                    let ring = self.ring.as_ref();
                    let epoch = Epoch::new();
                    let _cancel = ring.and_then(Ring::cancel_word).map(HostCancelScope::new);
                    if self.gpu_failures.get(&live.plugin).copied().unwrap_or(0)
                        >= GPU_FAILURES_ALLOWED
                    {
                        return Err(SharedMiss::Incompatible);
                    }
                    live.instance
                        .set_params(params)
                        .map_err(|_| SharedMiss::Render)?;
                    lumit_ofx::render::shared::draw(
                        plugin,
                        &live.instance,
                        time,
                        &epoch.token(),
                        live.gpu.ok_or(SharedMiss::Incompatible)?,
                        lumit_ofx::render::shared::Planes {
                            handle,
                            size: (width, height),
                            allocation,
                            stride,
                            uuid,
                        },
                        &offsets,
                    )
                })();
                if self.ring.as_ref().is_some_and(Ring::cancel_raised) {
                    return self.reply(&BrokerMessage::Cancelled);
                }
                self.reply(&BrokerMessage::SharedResult { plane })
            }
            HostMessage::Render {
                instance,
                params,
                time,
                bounds,
                order,
                inputs,
                output,
            } => {
                if let Some(params) = params {
                    let Some(live) = self.instances.get(&instance) else {
                        return self.failed("render", "no such instance");
                    };
                    if live.instance.set_params(params).is_err() {
                        return self.failed("render", "the plugin rejected its values");
                    }
                }
                let Some(request) = self.request(time, bounds, order, &inputs) else {
                    return self.failed("render", "invalid input frame");
                };
                self.render(instance, request, output)
            }
            HostMessage::Destroy { instance } => {
                if let Some(live) = self.instances.remove(&instance) {
                    if let Some(plugin) = self.bundle.plugins().get(live.plugin) {
                        let _ = live.instance.destroy(plugin);
                    }
                }
                self.reply(&BrokerMessage::Done)
            }
            // A shipment nobody asked for is dropped: the only place one is
            // expected is inside a render, where it is read there and then.
            HostMessage::Frames { .. } | HostMessage::Answer { .. } | HostMessage::Shutdown => {
                Ok(())
            }
        }
    }

    fn describe_part(&mut self, from: u32, most: u32) -> (Vec<PluginDescriptor>, Vec<String>, u32) {
        if from == 0 {
            self.described.clear();
        }
        let total = self.bundle.plugins().len();
        let from = (from as usize).min(total);
        let to = from.saturating_add(most as usize).min(total);
        let mut plugins = Vec::new();
        let mut refused = Vec::new();
        for (index, plugin) in self.bundle.plugins().iter().enumerate().take(to).skip(from) {
            if !plugin.is_supported_image_effect() {
                continue;
            }
            for result in describe_variants(plugin) {
                match result {
                    Ok(descriptor) => {
                        plugins.push(descriptor.clone());
                        self.described.push((index, Some(descriptor)));
                    }
                    Err(reason) => refused.push(format!("{}: {reason}", plugin.identifier)),
                }
            }
        }
        (
            plugins,
            refused,
            u32::try_from(total - to).unwrap_or(u32::MAX),
        )
    }

    fn recall(&mut self, wanted: &[(String, (u32, u32))]) -> bool {
        self.described = wanted
            .iter()
            .map_while(|(identifier, version)| {
                self.bundle
                    .plugins()
                    .iter()
                    .enumerate()
                    .find(|(_, plugin)| {
                        plugin.is_supported_image_effect()
                            && plugin.identifier == *identifier
                            && plugin.version == *version
                    })
                    .map(|(index, _)| (index, None))
            })
            .collect();
        self.described.len() == wanted.len()
    }

    fn create(
        &mut self,
        instance: InstanceId,
        plugin: u32,
        context: Context,
        params: ParamSnapshot,
    ) -> Result<(), String> {
        let index = plugin as usize;
        let Some((bundle_index, held)) = self.described.get(index).cloned() else {
            return self.failed("createInstance", "no such plugin in this bundle");
        };
        let Some(plugin_ref) = self.bundle.plugins().get(bundle_index) else {
            return self.failed("createInstance", "no such plugin in this bundle");
        };
        let descriptor = match held.map_or_else(
            || lumit_ofx::describe::describe_in(plugin_ref, Some(context)),
            Ok,
        ) {
            Ok(descriptor) => descriptor,
            Err(reason) => return self.failed("createInstance", &reason.to_string()),
        };
        match Instance::create(plugin_ref, &descriptor, context, &params) {
            Ok(created) => {
                let gpu = lumit_ofx::gpu::path_for(&descriptor.identifier, descriptor.version);
                self.instances.insert(
                    instance,
                    Live {
                        plugin: bundle_index,
                        instance: created,
                        gpu,
                    },
                );
                if let Some((_, held)) = self.described.get_mut(index) {
                    *held = Some(descriptor);
                }
                self.reply(&BrokerMessage::Created {
                    path: gpu.map(|gpu| gpu.api),
                })
            }
            Err(status) => self.failed("createInstance", &format!("{status:?}")),
        }
    }

    fn request(
        &self,
        time: f64,
        bounds: RectI,
        order: lumit_ofx::image::RowOrder,
        inputs: &[lumit_ofx::ipc::proto::FrameRef],
    ) -> Option<RenderRequest> {
        let mut frames = BTreeMap::new();
        let mut neighbours = Vec::new();
        let ring = self.ring.as_ref()?;
        for input in inputs {
            let (header, frame) = ring.read_frame(input.slot).ok()?;
            if header.bounds != bounds {
                return None;
            }
            if time_key(input.time) == time_key(time) {
                frames.insert(input.clip.clone(), frame);
            } else {
                // The Source clip at another time, filed by its offset
                // from the frame being rendered.
                neighbours.push(((input.time - time).round() as i32, frame));
            }
        }
        Some(RenderRequest {
            time,
            bounds,
            order,
            inputs: frames,
            neighbours,
            gpu: None,
        })
    }

    fn render(
        &mut self,
        instance: InstanceId,
        mut request: RenderRequest,
        output: u32,
    ) -> Result<(), String> {
        // Stopped before it started. A frame that finishes is sent even if the
        // stop came while it rendered.
        if self.ring.as_ref().is_some_and(Ring::cancel_raised) {
            return self.reply(&BrokerMessage::Cancelled);
        }
        let Some(live) = self.instances.get(&instance) else {
            return self.failed("render", "no such instance");
        };
        let Some(plugin) = self.bundle.plugins().get(live.plugin) else {
            return self.failed("render", "no such plugin in this bundle");
        };
        let ring = self.ring.as_ref();

        // The host's own epoch arrives as the ring's cancel word, which the
        // plugin's `abort` and the driver's checks read for this render.
        let epoch = Epoch::new();
        let token = epoch.token();
        let _cancel = ring.and_then(Ring::cancel_word).map(HostCancelScope::new);
        let cancelled = || ring.is_some_and(Ring::cancel_raised);

        let mut prefetch = |wanted: &[FrameWanted]| fetch(ring, wanted);

        let failures = self.gpu_failures.get(&live.plugin).copied().unwrap_or(0);
        request.gpu = live.gpu.filter(|_| failures < GPU_FAILURES_ALLOWED);
        let on_card = request.gpu.is_some();
        let mut rendered =
            render_with_prefetch(plugin, &live.instance, &request, &token, &mut prefetch);
        // A frame the card failed on is redone on the CPU, and is not a strike
        // unless the CPU fails too.
        if on_card && rendered.is_err() && !cancelled() {
            request.gpu = None;
            rendered =
                render_with_prefetch(plugin, &live.instance, &request, &token, &mut prefetch);
            if rendered.is_ok() {
                *self.gpu_failures.entry(live.plugin).or_insert(0) += 1;
            }
        }
        // The path the next frame takes, which is what the frame key follows.
        let failures = self.gpu_failures.get(&live.plugin).copied().unwrap_or(0);
        let path = live
            .gpu
            .filter(|_| failures < GPU_FAILURES_ALLOWED)
            .map(|gpu| gpu.api);
        if matches!(rendered, Err(RenderError::Cancelled)) || (rendered.is_err() && cancelled()) {
            return self.reply(&BrokerMessage::Cancelled);
        }
        let (frame, frames_needed, identity_of) = match rendered {
            Ok(rendered) => (rendered.frame, rendered.frames_needed, rendered.identity_of),
            Err(error) => return self.failed("render", &error.to_string()),
        };

        let bounds = request.bounds;
        let Some(ring) = self.ring.as_mut() else {
            return self.failed("render", "the frame ring was never opened");
        };
        if ring.write_frame(output, &frame, bounds, true).is_err() {
            return self.failed("render", "the frame does not fit the ring");
        }
        self.reply(&BrokerMessage::Rendered {
            slot: output,
            frames_needed,
            identity_of,
            path,
        })
    }

    /// Answer one message, sending on anything the plugin said to the user
    /// first.
    ///
    /// The messages are drained here rather than forwarded from inside the
    /// message suite deliberately: the suite is called with the host state's
    /// lock held, and writing to a pipe with a lock held is exactly what
    /// docs/14 §1 forbids. So they queue in the host state's own capped log —
    /// which is where a chatty plugin's memory use stops — and go out between
    /// actions, before the answer they belong to.
    fn reply(&mut self, message: &BrokerMessage) -> Result<(), String> {
        let said = {
            let mut state = lumit_ofx::host::state();
            std::mem::take(&mut state.messages)
        };
        for note in said {
            send(&BrokerMessage::Note {
                kind: note.message_type,
                text: note.text,
            })?;
        }
        send(message)
    }

    fn failed(&mut self, action: &str, message: &str) -> Result<(), String> {
        self.reply(&BrokerMessage::Failed {
            action: action.to_owned(),
            message: message.to_owned(),
        })
    }
}

fn fetch(
    ring: Option<&Ring>,
    wanted: &[FrameWanted],
) -> Result<BTreeMap<(String, i64), Frame16>, RenderError> {
    let message = BrokerMessage::NeedFrames {
        frames: wanted.to_vec(),
    };
    if send(&message).is_err() {
        return Ok(BTreeMap::new());
    }
    let Some(HostMessage::Frames { frames }) = hear() else {
        return Ok(BTreeMap::new());
    };
    let mut out = BTreeMap::new();
    let Some(ring) = ring else {
        return Ok(out);
    };
    for shipped in frames {
        if let Ok((_, frame)) = ring.read_frame(shipped.slot) {
            out.insert((shipped.clip, time_key(shipped.time)), frame);
        }
    }
    Ok(out)
}
