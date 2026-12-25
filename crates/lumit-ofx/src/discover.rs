//! Finding the plugins installed on this machine, and offering them.
//!
//! # In plain terms
//!
//! Everything before this module could host a plugin somebody handed it by
//! path. This is the part that goes looking: it reads the standard OFX folders
//! (and anything `OFX_PLUGIN_PATH` adds), opens each bundle it finds, asks
//! every plugin in it to describe itself, and hands the results to whoever is
//! keeping the effect catalogue. After that a plugin is an effect like any
//! other — it appears in Effects & presets, it applies to a layer, it draws its
//! own controls.
//!
//! Four rules the scan follows, all of them from docs/12 §2.6:
//!
//! * **A bundle that will not load is a line in a report, never a dialogue.**
//!   Somebody else's installer left a broken file on the machine; that is not
//!   worth interrupting the person for, and it must not cost them the other
//!   bundles in the folder.
//! * **The user's switched-off list is consulted before registration**, not
//!   after. A plugin the user has turned off is never described, never
//!   instantiated, and never in the menu.
//! * **A rescan adds; it never replaces.** Registration is additive, so
//!   the second scan of a session skips everything the first one registered —
//!   by name, before any work is done, which is also what stops a rescan
//!   leaking a second copy of a schema it already has.
//! * **Never on the interface's thread.** Opening bundles means running other
//!   people's start-up code and spawning processes. The scan is a plain
//!   blocking function; the caller puts it on a worker (the bridge does).
//!
//! # The two arrangements
//!
//! [`Hosting::Broker`] is the shipping one: one broker process per bundle
//! (docs/12 §2.3), so a plugin that dies costs a frame rather than the session.
//! [`Hosting::InProcess`] loads the bundle here instead, which is what the
//! tests use — proving that a folder of bundles becomes the right set of
//! effects needs no second process, and the broker's own behaviour has its own
//! tests in its own crate.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use lumit_core::fx::{registry::EffectDef, schema::EffectSchema};
use uuid::Uuid;

use crate::bundle::{self, Bundle};
use crate::def::{BrokerHost, LocalHost, OfxEffectDef, PluginHost, Rendering, SharedBroker};
use crate::describe::{describe_bundle, Context, PluginDescriptor};
use crate::image::Frame16;
use crate::instance::{ParamSnapshot, Settled};
use crate::ipc::broker::{Broker, BrokerConfig, BrokerError};
use crate::schema::schema_of;

mod cache;

/// The frame size the shared-memory ring is built for when a bundle's broker is
/// spawned at scan time.
///
/// One pixel, so the scan's ring is a few kilobytes. The ring is a real file,
/// and at 1080p every installed bundle held half a gigabyte of disk for the
/// whole session, used or not: about 70 GB for a big plugin collection. The
/// first real frame regrows it to the comp's size, so only the plugins in use
/// take that room.
pub const SCAN_FRAME: (usize, usize) = (1, 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hosting {
    Broker,
    InProcess,
}

pub struct ScanOptions {
    pub paths: Vec<PathBuf>,
    /// Plugin identifiers the user has switched off (docs/12 §2.6). Consulted
    /// before a plugin is described, so a disabled plugin's code never runs.
    pub disabled: BTreeSet<String>,
    pub hosting: Hosting,
}

impl ScanOptions {
    #[must_use]
    pub fn standard() -> Self {
        Self {
            paths: bundle::search_paths(),
            disabled: BTreeSet::new(),
            hosting: Hosting::Broker,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredPlugin {
    /// The name the catalogue answers to — `ofx:` and the plugin's identifier.
    pub match_name: String,
    pub identifier: String,
    pub label: String,
    /// The plugin's own menu path, e.g. `Filter/Blur`. Effects & presets shows
    /// it under this rather than under one of Lumit's own categories, because
    /// none of those is a claim about somebody else's effect (docs/12 §2.6).
    pub grouping: String,
    pub bundle: PathBuf,
}

#[derive(Debug, Default)]
pub struct ScanOutcome {
    /// The plugins registered **by this scan**. A rescan that finds nothing new
    /// answers with an empty list, which is the normal case.
    pub registered: Vec<DiscoveredPlugin>,
    /// One calm sentence per bundle or plugin turned away, in the order it
    /// happened. Nothing here is shown modally.
    pub skipped: Vec<String>,
}

static DISCOVERED: Mutex<BTreeMap<String, DiscoveredPlugin>> = Mutex::new(BTreeMap::new());

/// The plugins switched off, by identifier — the running copy of the
/// preference, so switching one off stops it rendering *now* rather than at the
/// next launch.
static DISABLED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

static BROKERS: Mutex<Vec<(PathBuf, Arc<SharedBroker>)>> = Mutex::new(Vec::new());

/// End the brokers of every bundle at or below `folder`, after the frame each
/// is drawing, so its files can be replaced or deleted: Windows keeps a
/// loaded plugin's file locked. Their effects answer identity, as a disabled
/// plugin's do, until Lumit starts again.
pub fn stop_brokers(folder: &std::path::Path) {
    let Ok(brokers) = BROKERS.lock().map(|brokers| brokers.clone()) else {
        return;
    };
    for (binary, shared) in brokers {
        if binary.starts_with(folder) {
            let mut broker = shared.broker.lock();
            broker.disabled = true;
            broker.kill();
        }
    }
}

/// Start again every broker that would render another way now "Render plugins
/// on the graphics card" has changed, after the frame each is drawing.
/// Blocking, and not for the interface's thread.
pub fn follow_gpu_setting() {
    let Ok(brokers) = BROKERS.lock().map(|brokers| brokers.clone()) else {
        return;
    };
    let env = crate::gpu::broker_env();
    for (_, shared) in &brokers {
        let mut broker = shared.broker.lock();
        if !broker.disabled && broker.config.env != env {
            broker.config.env.clone_from(&env);
            // A parked broker starts with the new setting when it is next woken.
            if !broker.is_parked() {
                let _ = broker.restart();
            }
        }
    }
    renote_paths();
}

/// Put each plugin's path back as the broker that renders it last said, which
/// is what the frame key reads. A rescan's broker describes plugins an earlier
/// one renders, and the earliest registered them, so it has the last word.
fn renote_paths() {
    let Ok(brokers) = BROKERS.lock().map(|brokers| brokers.clone()) else {
        return;
    };
    for (_, shared) in brokers.iter().rev() {
        let mut broker = shared.broker.lock();
        let paths = broker.paths.clone();
        broker.note_paths(paths);
    }
}

#[must_use]
pub fn discovered() -> Vec<DiscoveredPlugin> {
    DISCOVERED
        .lock()
        .map(|table| table.values().cloned().collect())
        .unwrap_or_default()
}

#[must_use]
pub fn plugin_of(match_name: &str) -> Option<DiscoveredPlugin> {
    DISCOVERED.lock().ok()?.get(match_name).cloned()
}

/// Switch a discovered plugin on or off for the rest of this session.
///
/// Persisting the answer is the caller's — the preference file belongs to
/// `lumit-project` and engine crates do not read it (docs/05). What this does
/// is make the answer true immediately: a plugin switched off renders identity
/// and the layer wears a badge, rather than the change waiting for a restart.
pub fn set_enabled(identifier: &str, enabled: bool) {
    let Ok(mut disabled) = DISABLED.lock() else {
        return;
    };
    if enabled {
        disabled.remove(identifier);
    } else {
        disabled.insert(identifier.to_owned());
    }
}

#[must_use]
pub fn is_disabled(identifier: &str) -> bool {
    DISABLED
        .lock()
        .map(|set| set.contains(identifier))
        .unwrap_or(false)
}

pub fn set_disabled(list: &BTreeSet<String>) {
    if let Ok(mut disabled) = DISABLED.lock() {
        *disabled = list.clone();
    }
}

/// A host that answers for a plugin the user has switched off.
///
/// The gate is read per render rather than baked in at scan time, because a
/// plugin may be switched off while a comp is open: the frame that follows must
/// be identity and badged, not the plugin's work.
struct Gated {
    identifier: String,
    inner: Arc<dyn PluginHost>,
}

impl PluginHost for Gated {
    fn render(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
    ) -> Rendering {
        self.render_inputs(instance, time, params, source, neighbours, None)
    }

    fn render_shared(
        &self,
        id: Uuid,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        if is_disabled(&self.identifier) {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.render_shared(id, time, params, planes)
    }

    fn render_inputs(
        &self,
        inst: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        if is_disabled(&self.identifier) {
            return Rendering {
                frame: source,
                error: Some(DISABLED_REASON.to_owned()),
            };
        }
        self.inner
            .render_inputs(inst, time, params, source, neighbours, target)
    }

    fn frames_needed(&self, inst: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>> {
        if is_disabled(&self.identifier) {
            return None;
        }
        self.inner.frames_needed(inst, time, params)
    }

    fn press(
        &self,
        inst: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String> {
        if is_disabled(&self.identifier) {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.press(inst, time, params, name, source)
    }

    fn settle(
        &self,
        inst: Uuid,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        if is_disabled(&self.identifier) {
            return Err(DISABLED_REASON.to_owned());
        }
        self.inner.settle(inst, made_with, handed)
    }
}

/// What a switched-off plugin files under its instance. Read as a **key** by
/// the seam that badges the layer, never shown verbatim.
pub const DISABLED_REASON: &str = "plugin_disabled";

/// Scan the named directories and register everything new that is found.
///
/// `register` is the catalogue: it takes a definition and answers `false` when
/// the catalogue already knows that name. It is a callback rather than a direct
/// call because the definition has to land in **two** tables — the catalogue and
/// the render's pass table — and joining them is the composition root's job
/// (`lumit_render::gpufx::ofx::register`), not an engine crate's.
///
/// Blocking, and not to be called from the interface's thread.
pub fn scan(
    options: &ScanOptions,
    register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
) -> ScanOutcome {
    scan_reporting(options, register, &mut |_, _, _| {})
}

pub fn scan_reporting(
    options: &ScanOptions,
    register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
    bundle: &mut dyn FnMut(&std::path::Path, usize, usize),
) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    let binaries: Vec<PathBuf> = options
        .paths
        .iter()
        .flat_map(|dir| bundle::scan_dir(dir))
        .collect();
    let file = EMPTY_FILE.lock().ok().and_then(|slot| slot.clone());
    let mut known = match (&file, options.hosting) {
        (Some(file), Hosting::Broker) => Some((KnownEmpty::load(file), false)),
        _ => None,
    };
    let catalogue = file
        .as_ref()
        .filter(|_| options.hosting == Hosting::Broker)
        .map(|file| file.with_file_name("ofx-descriptions-v1.bin"));
    let mut descriptions = catalogue.as_deref().map(cache::Descriptions::load);
    std::thread::scope(|scope| {
        let mut pending = std::collections::VecDeque::new();
        let mut candidates = binaries.iter().enumerate();
        let limit = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4);
        for (index, binary) in binaries.iter().enumerate() {
            bundle(binary, index, binaries.len());
            if options.hosting == Hosting::InProcess {
                scan_in_process(binary, options, register, &mut outcome);
                continue;
            }
            while pending.len() < limit {
                let Some((i, path)) = candidates.next() else {
                    break;
                };
                if known.as_ref().is_some_and(|(list, _)| list.holds(path))
                    || descriptions
                        .as_ref()
                        .and_then(|cache| cache.get(path))
                        .is_some()
                {
                    continue;
                }
                if let Ok(task) = std::thread::Builder::new()
                    .name("lumit-ofx-describe".into())
                    .spawn_scoped(scope, move || describe(path))
                {
                    pending.push_back((i, task));
                }
            }
            let opened = pending.pop_front_if(|(i, _)| *i == index).map(|(_, task)| {
                task.join()
                    .map_err(|_| {
                        BrokerError::Spawn(std::io::Error::other(
                            "effect description worker stopped",
                        ))
                    })
                    .and_then(|result| result)
            });
            scan_through_broker(
                binary,
                options,
                register,
                &mut outcome,
                &mut known,
                descriptions.as_mut(),
                opened,
            );
        }
    });
    if let (Some(file), Some((list, true))) = (&file, &known) {
        list.save(file);
    }
    if let (Some(file), Some(descriptions)) = (catalogue, descriptions) {
        descriptions.finish(&file, &binaries);
    }
    renote_paths();
    outcome
}

static EMPTY_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Remember the bundles a scan found holding no effect this host can drive
/// in `file`, so the next session's scan does not start a broker for them.
///
/// A machine with another editor's plugin folder installed (a colour suite,
/// a transitions pack) can hold dozens of bundles Lumit cannot use, and each
/// one cost a process started, a library loaded off the disk and a describe,
/// at every start, only to be refused again. A bundle is known by its path,
/// its size and when it was written, and the list by the broker that
/// made it, so a changed bundle or a new Lumit asks it again. Only a bundle
/// that answered and offered nothing is remembered: one that would not start
/// or timed out may only have been slow this once.
pub fn remember_empty_bundles_in(file: PathBuf) {
    if let Ok(mut slot) = EMPTY_FILE.lock() {
        *slot = Some(file);
    }
}

/// The remembered list: the Lumit version that wrote it and each bundle's
/// `(size, written)` by path.
#[derive(Default, serde::Deserialize, serde::Serialize)]
struct KnownEmpty {
    version: String,
    bundles: BTreeMap<String, (u64, u128)>,
}

impl KnownEmpty {
    fn load(file: &std::path::Path) -> Self {
        std::fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<KnownEmpty>(&bytes).ok())
            .filter(|known| known.version == host_build())
            .unwrap_or_else(|| KnownEmpty {
                version: host_build(),
                bundles: BTreeMap::new(),
            })
    }

    fn save(&self, file: &std::path::Path) {
        if let Ok(bytes) = serde_json::to_vec(self) {
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(file, bytes);
        }
    }

    fn holds(&self, binary: &std::path::Path) -> bool {
        stamp(binary).is_some_and(|now| {
            self.bundles.get(&binary.to_string_lossy().into_owned()) == Some(&now)
        })
    }

    fn note(&mut self, binary: &std::path::Path) {
        if let Some(now) = stamp(binary) {
            self.bundles
                .insert(binary.to_string_lossy().into_owned(), now);
        }
    }
}

/// What this host can drive is decided by the broker, so the list is only
/// good for the broker that made it: the Lumit version and the broker's own
/// size and write time. A build that gains support asks every bundle again,
/// even where the version number did not move.
fn host_build() -> String {
    let broker = crate::ipc::broker::broker_exe();
    format!("{}+{:?}", env!("CARGO_PKG_VERSION"), stamp(&broker))
}

/// A binary's size and when it was last written, in nanoseconds since the
/// epoch, or `None` where the file cannot be read.
fn stamp(binary: &std::path::Path) -> Option<(u64, u128)> {
    let meta = std::fs::metadata(binary).ok()?;
    let written = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((meta.len(), written))
}

fn describe(binary: &std::path::Path) -> Result<Broker, BrokerError> {
    let mut broker = Broker::spawn(BrokerConfig::new(binary, SCAN_FRAME))?;
    broker.describe()?;
    broker.park();
    Ok(broker)
}

fn scan_through_broker(
    binary: &std::path::Path,
    options: &ScanOptions,
    register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
    outcome: &mut ScanOutcome,
    known: &mut Option<(KnownEmpty, bool)>,
    mut descriptions: Option<&mut cache::Descriptions>,
    opened: Option<Result<Broker, BrokerError>>,
) {
    if known.as_ref().is_some_and(|(list, _)| list.holds(binary)) {
        outcome.skipped.push(skip_line(
            binary,
            "it holds no effect this host can drive (as at the last scan)",
        ));
        return;
    }
    let cached = descriptions.as_ref().and_then(|cache| cache.get(binary));
    let result = if let Some(entry) = cached {
        Broker::parked(BrokerConfig::new(binary, SCAN_FRAME)).map(|mut broker| {
            broker.restore_description(
                entry.plugins.clone(),
                entry.paths.clone(),
                entry.refused.clone(),
            );
            broker
        })
    } else {
        opened
            .unwrap_or_else(|| describe(binary))
            .inspect(|broker| {
                if !broker.descriptors().is_empty() {
                    if let Some(cache) = descriptions.as_mut() {
                        cache.note(binary, broker);
                    }
                }
            })
    };
    let broker = match result {
        Ok(broker) => broker,
        Err(error) => {
            outcome.skipped.push(skip_line(binary, &error.to_string()));
            return;
        }
    };
    let descriptors = broker.descriptors().to_vec();
    for refused in broker.refused() {
        outcome.skipped.push(skip_line(binary, refused));
    }
    if descriptors.is_empty() {
        outcome
            .skipped
            .push(skip_line(binary, "it holds no effect this host can drive"));
        if let Some((list, changed)) = known.as_mut() {
            list.note(binary);
            *changed = true;
        }
        return;
    }
    let shared = Arc::new(SharedBroker::new(broker));
    for (index, descriptor) in descriptors.iter().enumerate() {
        let plugin = u32::try_from(index).unwrap_or(u32::MAX);
        let host = |context| -> Arc<dyn PluginHost> {
            Arc::new(BrokerHost::new(Arc::clone(&shared), plugin, context))
        };
        offer(binary, descriptor, &host, options, register, outcome);
    }
    // A definition holds it now, so it lives for the session. Otherwise it
    // ends here, as a rescan's broker for a bundle it knows does.
    if Arc::strong_count(&shared) > 1 {
        if let Ok(mut brokers) = BROKERS.lock() {
            brokers.push((binary.to_path_buf(), shared));
        }
    }
}

/// One bundle, loaded into this process.
///
/// A fresh [`Bundle`] per plugin: a host owns the bundle it drives, and the
/// loader hands back the same module for the same path, so the second open is
/// the same library and not a second copy of it.
fn scan_in_process(
    binary: &std::path::Path,
    options: &ScanOptions,
    register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
    outcome: &mut ScanOutcome,
) {
    let mut opened = match Bundle::open(binary) {
        Ok(bundle) => bundle,
        Err(error) => {
            outcome.skipped.push(skip_line(binary, &error.to_string()));
            return;
        }
    };
    opened.load();
    let report = describe_bundle(&opened);
    for refused in &report.rejected {
        outcome.skipped.push(skip_line(
            binary,
            &format!("{}: {}", refused.identifier, refused.reason),
        ));
    }
    if report.effects.is_empty() {
        outcome
            .skipped
            .push(skip_line(binary, "it holds no effect this host can drive"));
        return;
    }
    for described in &report.effects {
        let host = |_context| -> Arc<dyn PluginHost> {
            // A bundle that opened once opens again; if it somehow does not,
            // the host is one that answers every render with a failure, which
            // is the badge rather than a lost scan.
            match Bundle::open(binary) {
                Ok(mut fresh) => {
                    fresh.load();
                    Arc::new(LocalHost::new(fresh, described.descriptor.clone()))
                }
                Err(_) => Arc::new(Absent),
            }
        };
        offer(
            binary,
            &described.descriptor,
            &host,
            options,
            register,
            outcome,
        );
    }
}

struct Absent;

impl PluginHost for Absent {
    fn render(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        source: Frame16,
        _: &[(i32, Frame16)],
    ) -> Rendering {
        Rendering {
            frame: source,
            error: Some("the plugin's bundle could not be opened".to_owned()),
        }
    }

    fn frames_needed(&self, _: Uuid, _: f64, _: &ParamSnapshot) -> Option<Vec<i32>> {
        None
    }

    fn press(
        &self,
        _: Uuid,
        _: f64,
        _: &ParamSnapshot,
        _: &str,
        _: Frame16,
    ) -> Result<Settled, String> {
        Err("the plugin's bundle could not be opened".to_owned())
    }
}

/// Turn one described plugin into a catalogue entry, unless something says not
/// to. The three refusals, in the order they are cheapest to answer:
///
/// 1. the user switched it off;
/// 2. this session already registered it (a rescan);
/// 3. Lumit cannot write its declaration down (two rows on one id, say).
///
/// The host is built **last**, and lazily, so a plugin refused for any of those
/// reasons costs no process and no bundle load.
fn offer(
    binary: &std::path::Path,
    descriptor: &PluginDescriptor,
    host: &dyn Fn(Context) -> Arc<dyn PluginHost>,
    options: &ScanOptions,
    register: &mut dyn FnMut(&'static dyn EffectDef) -> bool,
    outcome: &mut ScanOutcome,
) {
    let identifier = descriptor.identifier.clone();
    if options.disabled.contains(&identifier) || is_disabled(&identifier) {
        outcome.skipped.push(skip_line(
            binary,
            &format!("{identifier}: switched off in preferences"),
        ));
        return;
    }
    let match_name = descriptor.match_name();
    if known(&match_name) {
        return;
    }
    let schema = match schema_of(descriptor) {
        Ok(schema) => schema,
        Err(reason) => {
            outcome
                .skipped
                .push(skip_line(binary, &format!("{identifier}: {reason}")));
            return;
        }
    };
    let schema: &'static EffectSchema = Box::leak(Box::new(schema));
    let context = descriptor
        .contexts
        .first()
        .copied()
        .unwrap_or(Context::Filter);
    let gated: Arc<dyn PluginHost> = Arc::new(Gated {
        identifier: identifier.clone(),
        inner: host(context),
    });
    let def = OfxEffectDef::new(descriptor, schema, gated).leak();
    if !register(def) {
        outcome.skipped.push(skip_line(
            binary,
            &format!("{identifier}: an effect of that name is already in the catalogue"),
        ));
        return;
    }
    let found = DiscoveredPlugin {
        match_name: match_name.clone(),
        identifier,
        label: descriptor.label.clone(),
        grouping: descriptor.grouping.clone(),
        bundle: binary.to_path_buf(),
    };
    if let Ok(mut table) = DISCOVERED.lock() {
        table.insert(match_name, found.clone());
    }
    outcome.registered.push(found);
}

fn known(match_name: &str) -> bool {
    DISCOVERED
        .lock()
        .map(|table| table.contains_key(match_name))
        .unwrap_or(false)
}

fn skip_line(binary: &std::path::Path, why: &str) -> String {
    format!("{}: {why}", binary.display())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod known_empty_tests {
    use super::KnownEmpty;

    #[test]
    fn a_remembered_bundle_is_known_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("empty.ofx");
        std::fs::write(&binary, b"one").unwrap();
        let file = dir.path().join("known.json");

        let mut list = KnownEmpty::load(&file);
        assert!(!list.holds(&binary));
        list.note(&binary);
        list.save(&file);
        assert!(KnownEmpty::load(&file).holds(&binary));

        std::fs::write(&binary, b"changed").unwrap();
        assert!(
            !KnownEmpty::load(&file).holds(&binary),
            "a changed bundle is asked again"
        );

        list.note(&binary);
        list.version = "0.0.0".to_owned();
        list.save(&file);
        assert!(
            !KnownEmpty::load(&file).holds(&binary),
            "another version's list is dropped"
        );
    }
}
