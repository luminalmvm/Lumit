//! One effect instance as the Effect controls panel reads and edits it, and the
//! parameter value type that carries every kind of parameter across the seam.
//!
//! # In plain terms
//!
//! An effect has parameters, and they are not all numbers: a blur has a radius
//! (a number), a fill has a colour, a tile has a centre point, a glow has an
//! on/off switch, a noise has a random seed, a dropdown has a chosen option, a
//! displacement map has a file, and a depth blur points at another layer. Any of
//! the number-shaped ones may also be *animated* — following a curve of
//! keyframes instead of holding one value.
//!
//! [`BridgeEffectValue`] is one type that can be any of those things, so the
//! panel can read a parameter without knowing in advance which kind it is, and
//! write it back without flattening it. Its rule is that reading and writing are
//! exact inverses: whatever comes out can go straight back in and the document is
//! unchanged. That is what lets the panel treat "read the value, change one
//! field, write it" as safe — the ordinary way every control in it works.

use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc,
};

use flutter_rust_bridge::frb;
use lumit_core::{
    anim::{Animation, Keyframe, Property, SideInterp},
    expression::ExpressionContext,
    model::{EffectInstance, EffectParam, EffectValue, FileParam},
    time::Rational,
};
use serde_json::json;
use uuid::Uuid;

use crate::api::{
    layer::{BridgeTransformProp, LayerReference},
    shader_fault::{BridgeShaderFault, BridgeShaderGraphError},
    state::PROJECTS,
    BridgeError,
};
use crate::effect_seed;
use crate::frb_generated::StreamSink;

/// One built-in effect as the Add-effect menu needs it: the stable `name` to
/// pass to [`crate::api::layer::LayerReference::add_effect`], the sentence-case
/// `label` to draw, and the category to group under. `category` is a stable
/// machine key the menu sorts by; `category_label` is its heading.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeEffectInfo {
    pub name: String,
    pub label: String,
    pub category: String,
    pub category_label: String,
    /// Where this entry came from: [`NAMESPACE_BUILTIN`], [`NAMESPACE_OFX`],
    /// [`NAMESPACE_AUDIO`] or [`NAMESPACE_LFX`].
    ///
    /// A discovered plugin is drawn exactly as a built-in is — same row, same
    /// star, same drag — and this is the one difference: docs/12 §2.6 asks for
    /// "a small provenance tag in the effect's context menu", and nothing else.
    /// It rides on the listing rather than being a second call, because the
    /// browser needs it for every row it draws.
    pub namespace: String,
    /// The sockets an instance of this entry would draw, from its declaration
    /// alone — the parameters that can take a wire.
    ///
    /// Here because the Graph panel has to know an entry's ports *before* it is
    /// in the document: it is what lets adding a driver and joining it to the
    /// wire in hand be one commit and so one undo step, and what lets the Tab
    /// search show only the entries a dragged wire could land on. `wired` is
    /// always false — nothing is wired on a catalogue entry.
    pub inputs: Vec<crate::api::graph::BridgePort>,
    /// The output sockets — empty for every image effect, and the declared
    /// [`Signature::Data`](lumit_core::fx::registry::Signature::Data) ports for a driver.
    pub outputs: Vec<crate::api::graph::BridgePort>,
    /// What other software calls the effects that become this one on import,
    /// such as Deep Glow and S_Glow for Glow, so the effects search finds it
    /// under those names too.
    pub other_names: Vec<String>,
}

/// Every built-in **effect**, in schema order — the Add-effect menu's source of
/// truth ([`lumit_core::fx::catalogue::BUILTINS`]), and the frb form of v0's `list_effects`.
///
/// Stateless, so it is a free function rather than a method: the menu is
/// available before any project is open.
///
/// **The drivers are here too**, filed under Controls
/// ([`FxCategory::grouping`](lumit_core::fx::schema::FxCategory::grouping)): one search
/// surface offers everything a layer can be given, and applying a driver puts
/// it on the layer's graph rather than its stack — `LayerReference::add_effect`
/// decides that, so no caller has to. [`list_drivers`] still answers the
/// canvas's narrower question: which entries may be *dropped on the graph*.
/// **The Compositing family is left out**, as the drivers once were: a Merge
/// and a Switch join pictures a node graph's wires bring them, and a layer
/// stack has neither the wires nor the second picture, so offering one here
/// would be offering a control that could never do anything. **The Node graph
/// effect is left out too**, for the opposite reason: it goes on a stack, but
/// only ever bound to a comp, so it is added through the door that names one
/// (`LayerReference::add_node_graph_effect`) rather than by a name with no
/// graph behind it.
#[frb(sync)]
pub fn list_effects() -> Vec<BridgeEffectInfo> {
    catalogue(|category| category != lumit_core::fx::schema::FxCategory::Compositing)
        .into_iter()
        .filter(|entry| entry.name != lumit_core::comp_graph::NODE_GRAPH)
        // What a copy of a graphics template keeps is never added by hand.
        .filter(|entry| entry.name != lumit_core::fx::effects::template::MATCH_NAME)
        // Nor is a grade group's reference: joining the group adds it.
        .filter(|entry| entry.name != lumit_core::fx::effects::grade_group::GRADE_GROUP)
        .filter(|entry| entry.name != "custom_controls")
        .filter(|entry| !badge::switched_off(&entry.name))
        .collect()
}

/// The node graph console's catalogue: the Drivers and the Compositing
/// families, in schema order.
///
/// The two vocabularies that only a graph can hold, answered in one call
/// because the console lists them together. The panel adds the Read boxes, the
/// Input boxes and the nested graphs itself, from the project's own items:
/// those name documents rather than catalogue entries, so no listing here
/// could carry them.
///
/// **Layer points is left out** (docs/impl/node-graph-comp.md §5.1), through
/// the engine's own [`lumit_core::comp_graph::offered_in_graph`]: it taps
/// another layer's first producer, and a graph has no layers, so the box could
/// only ever hand out the empty stream. Inside a graph the wire is the tap.
#[frb(sync)]
pub fn list_graph_nodes() -> Vec<BridgeEffectInfo> {
    use lumit_core::fx::schema::FxCategory;
    catalogue(|category| category.is_driver() || category == FxCategory::Compositing)
        .into_iter()
        .filter(|entry| lumit_core::comp_graph::offered_in_graph(&entry.name))
        .collect()
}

/// **All nine layer styles** (docs/impl/layer-styles.md §1), in §2's
/// pinned painting order.
///
/// Deliberately **not** part of [`list_effects`]: the effect browser, the
/// command palette and the Add-effect menu all walk that list, and offering
/// "Drop shadow (style)" there beside the Drop shadow effect would be the wrong
/// answer to every search for a shadow. A style is added from the Layer menu and
/// from the panel's own Styles heading, and both read this.
///
/// Nine rather than the seven a menu offers, because the frontend asks this two
/// questions and only one of them is about menus: **what may be added** (the
/// seven [`BridgeStyleInfo::offered`] marks) and **what is this style called**
/// (all nine — an imported project can carry a Satin, and a heading reading
/// `style_satin` is what leaving it out looks like).
///
/// Its own tiny shape rather than [`BridgeEffectInfo`], because a style has none
/// of what that carries: no browse category (they are one fixed family), no
/// sockets (nothing wires to a style's declaration before it is on a layer), and
/// no provenance (all nine are Lumit's).
#[frb(sync)]
pub fn list_styles() -> Vec<BridgeStyleInfo> {
    lumit_core::fx::styles::STYLE_DEFS
        .builtins()
        .map(|def| BridgeStyleInfo {
            name: def.schema().match_name.to_owned(),
            label: def.schema().label.to_owned(),
            offered: !lumit_core::fx::styles::UNRENDERED.contains(&def.schema().match_name),
        })
        .collect()
}

/// One entry of [`list_styles`]: the match name [`add_style`] takes, the
/// English label the menu row shows through the engine-label table, and whether
/// a menu should offer it at all.
///
/// [`add_style`]: crate::api::layer::LayerReference::add_style
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeStyleInfo {
    pub name: String,
    pub label: String,
    /// Whether this style **renders** in this version (§8) — false for Satin
    /// and Bevel and emboss, which are declared and imported losslessly but
    /// draw nothing. A menu must not offer a style that changes no picture; a
    /// heading still has to be able to name one.
    pub offered: bool,
}

/// The Drivers family — the Graph panel's own search list, in the
/// same shape and the same schema order as [`list_effects`].
///
/// Its own listing rather than a filter the frontend applies, because the
/// distinction is the engine's: a driver makes a value, not a picture, so the
/// canvas is the only place one can be *dropped*. Every entry carries the
/// `controls` grouping key and heading its browse family gives it, so a driver
/// reads as one more Controls entry wherever it is listed.
#[frb(sync)]
pub fn list_drivers() -> Vec<BridgeEffectInfo> {
    catalogue(lumit_core::fx::schema::FxCategory::is_driver)
}

/// An entry Lumit itself declares.
pub const NAMESPACE_BUILTIN: &str = "builtin";
/// An entry that came out of an OFX plugin on this machine (docs/12 §2.6).
pub const NAMESPACE_OFX: &str = "ofx";
/// An LFX effect an installed extension carries.
pub const NAMESPACE_LFX: &str = "lfx";
/// An entry that came out of an **audio plugin** — CLAP or VST3, told apart
/// only by the match name's own prefix (AP5). One value for both
/// standards because the browser draws them the same: one Audio plugins
/// group, one switch-off command, one provenance line.
pub const NAMESPACE_AUDIO: &str = "audio";

/// Whether a catalogue name is an audio plugin's — the match name's own prefix,
/// which is the one place provenance is carried.
///
/// Provenance only. What tells sound from picture is [`is_audio_effect`]: a
/// built-in audio effect has no prefix and is still sound.
#[frb(ignore)]
fn is_audio_match_name(match_name: &str) -> bool {
    lumit_core::fx::builtins::audio_plugin_id(match_name).is_some()
}

/// Whether an entry in the catalogue is **sound**: a built-in filed under
/// [`FxCategory::Audio`](lumit_core::fx::schema::FxCategory::Audio), or a hosted audio
/// plugin.
///
/// The family, not the name. A plugin still answers by its prefix because a
/// hosted definition declares whatever category its own menu path suggests and
/// none of Lumit's families is a claim about somebody else's effect; a
/// built-in answers by the family it declared, which is the whole reason
/// `FxCategory::Audio` exists.
#[frb(ignore)]
pub(crate) fn is_audio_effect(match_name: &str) -> bool {
    is_audio_match_name(match_name)
        || lumit_core::fx::catalogue::BUILTIN_DEFS
            .get(match_name)
            .is_some_and(|def| def.schema().category == lumit_core::fx::schema::FxCategory::Audio)
}

/// The category key a plugin's own menu path becomes.
///
/// Prefixed, so a plugin whose grouping happens to read `Blur & sharpen` still
/// gets a heading of its own rather than being folded into Lumit's — the two
/// are not the same list and a coincidence of wording must not merge them. A
/// plugin that declares no grouping at all falls to the bare prefix, and the
/// browser draws that heading in its own words.
#[frb(ignore)]
fn plugin_category_key(grouping: &str) -> String {
    if grouping.is_empty() {
        NAMESPACE_OFX.to_owned()
    } else {
        format!("{NAMESPACE_OFX}/{grouping}")
    }
}

/// The catalogue walk both listings share, so the two cannot drift apart on
/// what an entry looks like.
///
/// **The whole catalogue, not the built-in slice**: the run-time
/// half is where a discovered plugin lives, and walking `BUILTINS` would have
/// left every plugin out of the one listing the browser reads. The built-ins
/// still come first and in schema order, because that is the order the
/// catalogue itself keeps.
#[frb(ignore)]
fn catalogue(keep: impl Fn(lumit_core::fx::schema::FxCategory) -> bool) -> Vec<BridgeEffectInfo> {
    lumit_core::fx::catalogue::BUILTIN_DEFS
        .iter()
        .map(lumit_core::fx::registry::EffectDef::schema)
        .filter(|schema| keep(schema.category))
        // An LFX effect whose extension was removed keeps its def, so a
        // project naming it still opens, but it is not offered.
        .filter(|schema| {
            !schema
                .match_name
                .starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX)
                || lumit_core::fx::lfx::is_installed(schema.match_name)
        })
        .map(|schema| {
            let (inputs, outputs) = crate::api::graph::catalogue_ports(schema.match_name);
            // A plugin places itself: its declared grouping is its heading, and
            // none of Lumit's ten categories is a claim about somebody else's
            // effect (docs/12 §2.6). Read here so `list_effects` is still one
            // call — a browser that had to ask a second question per row would
            // be one call per effect per rebuild.
            let plugin = lumit_ofx::discover::plugin_of(schema.match_name);
            // An audio plugin is one group, not one per vendor (AP5): neither
            // standard declares a menu path the way OFX does, so the browser
            // gets a single Audio plugins heading, worded by the frontend —
            // which is what an empty `category_label` means.
            if is_audio_match_name(schema.match_name) {
                return BridgeEffectInfo {
                    name: schema.match_name.to_owned(),
                    label: schema.label.to_owned(),
                    category: NAMESPACE_AUDIO.to_owned(),
                    category_label: String::new(),
                    namespace: NAMESPACE_AUDIO.to_owned(),
                    inputs,
                    outputs,
                    other_names: Vec::new(),
                };
            }
            BridgeEffectInfo {
                name: schema.match_name.to_owned(),
                label: schema.label.to_owned(),
                // Shared with v0 rather than restated, so the two frontends cannot
                // disagree about which key a category has.
                //
                // The *browse* family, not the declared one: a driver declares
                // Drivers and is filed under Controls, and this is the one seam
                // where that merge happens.
                category: plugin.as_ref().map_or_else(
                    || crate::edits::fx_category_key(schema.category.grouping()).to_owned(),
                    |found| plugin_category_key(&found.grouping),
                ),
                category_label: plugin.as_ref().map_or_else(
                    || schema.category.grouping().label().to_owned(),
                    |found| found.grouping.clone(),
                ),
                // **Built-in means in the compile-time slice**, not "the scan
                // has never heard of it". The two agree for every plugin that
                // arrived through the scan, which is every plugin in a running
                // Lumit; they part company for a definition registered by some
                // other route, and calling that one a built-in would have the
                // frontend offer to do built-in things to somebody else's
                // effect.
                namespace: if lumit_core::fx::catalogue::BUILTIN_DEFS
                    .builtins()
                    .any(|def| def.schema().match_name == schema.match_name)
                {
                    NAMESPACE_BUILTIN
                } else if schema
                    .match_name
                    .starts_with(lumit_core::fx::builtins::LFX_MATCH_PREFIX)
                {
                    NAMESPACE_LFX
                } else {
                    NAMESPACE_OFX
                }
                .to_owned(),
                inputs,
                outputs,
                other_names: lumit_import::map::table::other_names_of(schema.match_name),
            }
        })
        .collect()
}

/// What one scan of the machine's plugin folders did (docs/12 §2.6).
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BridgePluginScan {
    /// The labels of the effects this scan added, in the order they were found.
    /// Empty for a rescan that found nothing new, which is the usual answer.
    pub registered: Vec<String>,
    /// One calm line per bundle or plugin turned away — a broken install, a
    /// context this host cannot drive, a plugin the user switched off. Shown as
    /// a report, never as a dialogue.
    pub skipped: Vec<String>,
    pub late: u32,
    pub newly_silent: bool,
}

/// Which part of the plugin scan a [`BridgeScanProgress`] is from.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeScanStage {
    /// Extensions' LFX effects, read from files.
    Extensions,
    /// OFX bundles.
    Effects,
    /// CLAP and VST3 files.
    Audio,
}

/// How far the plugin scan has got, so the splash can say what it is waiting on.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeScanProgress {
    pub stage: BridgeScanStage,
    /// The bundle or file being opened, by its own name ("Sapphire"). Empty for
    /// the extensions, which are read all at once.
    pub bundle: String,
    /// The effect that bundle has just added, or empty while it is still being
    /// opened.
    pub effect: String,
    /// How many of this stage's bundles came before this one, and how many
    /// there are.
    pub done: u32,
    pub total: u32,
}

/// Scan the standard OFX folders (and `OFX_PLUGIN_PATH`) **and the standard
/// CLAP and VST3 folders** (and `CLAP_PATH`, `VST3_PATH`), and offer what is
/// found as effects.
///
/// **Deliberately not `frb(sync)`**: this opens other people's bundles and
/// spawns a broker process per bundle, which is tens of milliseconds at best
/// and seconds on a machine with a large suite installed. flutter_rust_bridge
/// runs it on a worker and hands Dart a future, so the interface never waits on
/// it — the start-up scan and the rescan command are the same call.
///
/// Registration is additive and idempotent: calling this twice registers each
/// plugin once, so a rescan after installing something new is safe at
/// any moment.
///
/// `progress` hears about each bundle as it is opened and each effect it adds.
pub fn rescan_plugins(
    progress: Option<StreamSink<BridgeScanProgress>>,
    again: bool,
) -> BridgePluginScan {
    let say = |stage, bundle: &str, effect: &str, done: usize, total: usize| {
        if let Some(sink) = &progress {
            let _ = sink.add(BridgeScanProgress {
                stage,
                bundle: bundle.to_owned(),
                effect: effect.to_owned(),
                done: u32::try_from(done).unwrap_or(u32::MAX),
                total: u32::try_from(total).unwrap_or(u32::MAX),
            });
        }
    };
    // The extensions' LFX effects first: they are files read, not bundles
    // opened, so a project opened during the scan finds them soonest.
    say(BridgeScanStage::Extensions, "", "", 0, 1);
    let (lfx_added, lfx_skipped) = crate::api::extensions::register_effects();
    let prefs = lumit_project::plugins::PluginPrefs::load_default();
    // The stored preference becomes the running one first, so a plugin
    // registered by an earlier scan and switched off since is switched off for
    // this scan's renders too, not only absent from it.
    lumit_ofx::discover::set_disabled(&prefs.disabled);
    let options = lumit_ofx::discover::ScanOptions {
        disabled: prefs.disabled.clone(),
        again,
        ..crate::api::extensions::scan_options(&prefs)
    };
    // The bundle being opened, so an effect it adds can be named beside it.
    let opening = std::cell::RefCell::new((String::new(), 0, 0));
    let (outcome, late) = lumit_ofx::discover::start(
        &options,
        &mut |def| {
            let added = lumit_render::gpufx::ofx::register(def);
            if added {
                let (bundle, done, total) = &*opening.borrow();
                say(
                    BridgeScanStage::Effects,
                    bundle,
                    def.schema().label,
                    *done,
                    *total,
                );
            }
            added
        },
        &mut |binary, done, total| {
            *opening.borrow_mut() = (bundle_name(binary), done, total);
            say(
                BridgeScanStage::Effects,
                &bundle_name(binary),
                "",
                done,
                total,
            );
        },
    );
    let mut scan = BridgePluginScan {
        registered: lfx_added
            .into_iter()
            .chain(outcome.registered.iter().map(|found| found.label.clone()))
            .collect(),
        skipped: lfx_skipped.into_iter().chain(outcome.skipped).collect(),
        late: u32::try_from(outcome.late).unwrap_or(u32::MAX),
        newly_silent: false,
    };
    let audio = scan_audio_plugins(&prefs, &mut scan, &mut |binary, done, total| {
        say(
            BridgeScanStage::Audio,
            &bundle_name(binary),
            "",
            done,
            total,
        );
    });
    keep_report(&scan.skipped);
    SILENT.store(scan.late > 0, Ordering::Relaxed);
    if let Ok(mut waiting) = LATE.lock() {
        *waiting = Some(LateScan {
            picture: late,
            audio,
            skipped: scan.skipped.clone(),
        });
    }
    scan
}

struct LateScan {
    picture: lumit_ofx::discover::late::Late,
    audio: lumit_aplug::discover::ScanOutcome,
    skipped: Vec<String>,
}

static SILENT: AtomicBool = AtomicBool::new(false);

pub(crate) static AUDIO_FOUND: AtomicU64 = AtomicU64::new(0);

static LATE: std::sync::Mutex<Option<LateScan>> = std::sync::Mutex::new(None);

pub fn finish_plugin_scan() -> BridgePluginScan {
    let waiting = LATE.lock().ok().and_then(|mut waiting| waiting.take());
    let Some(mut waiting) = waiting else {
        return BridgePluginScan::default();
    };
    if waiting.picture.is_empty() && waiting.audio.late.is_empty() {
        return BridgePluginScan::default();
    }
    let mut scan = BridgePluginScan::default();
    std::thread::scope(|scope| {
        let audio = std::thread::Builder::new()
            .name("aplug-late".to_owned())
            .spawn_scoped(scope, || finish_audio_plugins(&waiting.audio));
        let outcome = waiting
            .picture
            .finish(&mut lumit_render::gpufx::ofx::register, &mut |_, _, _| {});
        scan.registered = outcome.registered.into_iter().map(|p| p.label).collect();
        scan.skipped = outcome.skipped;
        scan.late = u32::try_from(outcome.late).unwrap_or(u32::MAX);
        scan.newly_silent = outcome.newly_silent;
        if let Some(audio) = audio.ok().and_then(|audio| audio.join().ok()) {
            scan.registered.extend(audio.registered);
            scan.skipped.extend(audio.skipped);
            scan.late = scan.late.saturating_add(audio.late);
            scan.newly_silent |= audio.newly_silent;
        }
    });
    for line in &scan.skipped {
        if line.ends_with(lumit_ofx::discover::SET_ASIDE_LINE) {
            crate::faults::record(line);
        }
    }
    SILENT.store(scan.late > 0, Ordering::Relaxed);
    waiting.skipped.extend(scan.skipped.iter().cloned());
    keep_report(&waiting.skipped);
    scan
}

fn keep_report(skipped: &[String]) {
    // Written beside plugins.json so someone whose plugin is missing can send
    // us why. Only when something was turned away, so the last report stays.
    if skipped.is_empty() {
        return;
    }
    if let Some(dir) = lumit_project::plugins::plugin_prefs_path()
        .as_deref()
        .and_then(std::path::Path::parent)
    {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("plugin-scan.txt"), skipped.join("\n"));
    }
}

/// The **audio** half of a rescan: the machine's CLAP *and VST3* folders,
/// described in a broker process, registered into the same catalogue.
///
/// One call for both standards on purpose. `search_paths` is both standards'
/// folders, `scan_brokered` spawns the same broker binary for either kind of
/// file, and what comes back is the same definition — so a VST3 plugin becomes
/// an effect by exactly the road a CLAP one does, and the frontend cannot tell
/// which it got except by the match name.
///
/// One list of switched-off identifiers serves both hosts, and the
/// session's copy is written before the scan for the same reason the OFX one
/// is: a plugin switched off earlier must be switched off for *this* session's
/// mixes too, not merely absent from the listing.
///
/// A machine with neither folder scans nothing, registers nothing and reports
/// nothing, which is what a build with no audio plugins installed should cost.
fn scan_audio_plugins(
    prefs: &lumit_project::plugins::PluginPrefs,
    scan: &mut BridgePluginScan,
    file: &mut dyn FnMut(&std::path::Path, usize, usize),
) -> lumit_aplug::discover::ScanOutcome {
    lumit_aplug::ipc::broker::set_disabled(&prefs.disabled);
    // Cached modules are offered without being opened; a cache that does not
    // read is an empty one, and everything is described again.
    let mut cache: lumit_aplug::discover::ScanCache =
        serde_json::from_value(prefs.audio_cache.clone()).unwrap_or_default();
    let mut outcome = lumit_aplug::discover::scan_brokered_reporting(
        &lumit_aplug::discover::search_paths(),
        &lumit_aplug::ipc::broker::session_disabled(),
        None,
        &mut cache,
        file,
    );
    keep_audio_cache(&cache);
    scan.registered.extend(offer_audio(&mut outcome));
    scan.skipped.append(&mut outcome.skipped);
    scan.late = scan
        .late
        .saturating_add(u32::try_from(outcome.late.len()).unwrap_or(u32::MAX));
    outcome
}

fn finish_audio_plugins(first: &lumit_aplug::discover::ScanOutcome) -> BridgePluginScan {
    if first.late.is_empty() {
        return BridgePluginScan::default();
    }
    let prefs = lumit_project::plugins::PluginPrefs::load_default();
    let mut cache: lumit_aplug::discover::ScanCache =
        serde_json::from_value(prefs.audio_cache).unwrap_or_default();
    let mut outcome = lumit_aplug::discover::ask_again(
        &first.late,
        &lumit_aplug::ipc::broker::session_disabled(),
        None,
        &mut cache,
    );
    keep_audio_cache(&cache);
    let registered = offer_audio(&mut outcome);
    if !registered.is_empty() {
        AUDIO_FOUND.fetch_add(1, Ordering::Relaxed);
    }
    BridgePluginScan {
        registered,
        late: u32::try_from(outcome.late.len()).unwrap_or(u32::MAX),
        newly_silent: first.newly_silent && !outcome.late.is_empty(),
        skipped: outcome.skipped,
    }
}

fn keep_audio_cache(cache: &lumit_aplug::discover::ScanCache) {
    // Read again so a switch flicked during the scan is not overwritten.
    let mut latest = lumit_project::plugins::PluginPrefs::load_default();
    latest.audio_cache = serde_json::to_value(cache).unwrap_or_default();
    let _ = latest.save_default();
}

fn offer_audio(outcome: &mut lumit_aplug::discover::ScanOutcome) -> Vec<String> {
    let mut registered = Vec::new();
    for found in std::mem::take(&mut outcome.found) {
        // A rescan is not a second effect. `register` would refuse the name
        // anyway; asking first is what stops a rescan leaking the definition it
        // built on the way to being refused, since a catalogue entry is
        // `'static` and leaking is how that lifetime is spelled.
        if lumit_core::fx::catalogue::BUILTIN_DEFS
            .get(&found.match_name)
            .is_some()
        {
            continue;
        }
        // The definition and the mix seam arrive together, which is what AP1
        // deliberately stopped short of: registering is what makes the layer's
        // stack able to hold one, and `open_audio` is what makes it sound.
        if lumit_core::fx::catalogue::BUILTIN_DEFS.register(found.def.leak()) {
            registered.push(found.label);
        }
    }
    registered
}

/// A plugin file's own name, without the folders a bundle keeps it in or its
/// extension: `Sapphire.ofx.bundle/Contents/Win64/Sapphire.ofx` is "Sapphire".
fn bundle_name(binary: &std::path::Path) -> String {
    binary
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Switch a discovered plugin on or off, by the `match_name` the listing hands
/// out (docs/12 §2.6).
///
/// Takes the match name rather than the plugin's own identifier because that is
/// what the browser holds; deriving one from the other is the engine's business
/// and would otherwise be a rule the frontend had to know. A name that is not a
/// plugin's is simply ignored.
///
/// Two things happen: the answer is written to the preferences, so it survives
/// a restart, and it takes effect **now** — a plugin switched off mid-session
/// renders its input unchanged and its layers wear a badge, rather than the
/// change waiting for a relaunch. Switching one back on does not re-register it
/// within the session if it was never scanned in; a rescan does that.
///
/// # Errors
///
/// [`BridgeError::WriteFailed`] when the preference could not be written — the
/// answer still holds for this session.
#[frb(sync)]
pub fn set_plugin_enabled(effect: String, enabled: bool) -> Result<(), BridgeError> {
    // Three prefixes, two hosts, one preference file: the name's
    // own prefix says which host is told, and the file is written the same way
    // whichever it was. CLAP and VST3 are one host and one switched-off list —
    // the identifier is a plugin id or a class id, and the list holds either.
    let audio = lumit_core::fx::builtins::audio_plugin_id(&effect);
    let identifier = match (
        effect.strip_prefix(lumit_core::fx::builtins::OFX_MATCH_PREFIX),
        audio,
    ) {
        (Some(ofx), _) => {
            lumit_ofx::discover::set_enabled(ofx, enabled);
            ofx
        }
        (_, Some(plugin)) => {
            lumit_aplug::ipc::broker::set_enabled(plugin, enabled);
            plugin
        }
        _ => return Ok(()),
    };
    let mut prefs = lumit_project::plugins::PluginPrefs::load_default();
    if !prefs.set_enabled(identifier, enabled) {
        return Ok(());
    }
    prefs.save_default().map_err(|_| BridgeError::WriteFailed)
}

/// What plugins have asked Lumit to say since this was last called, oldest
/// first, taken as they are read.
///
/// **Never modal**: a plugin that wants to tell the user something gets a calm
/// toast on the status strip and nothing more. A plugin's *question* is asked
/// in a window of its own instead ([`crate::api::plugin_questions`]), and comes
/// here only when there was nobody to ask, having been told "you decide", the
/// reply OFX defines for a host that cannot ask.
///
/// Empty on every session with no plugins, which is what makes polling it from
/// the shell's existing tick free.
#[frb(sync)]
pub fn plugin_messages() -> Vec<String> {
    lumit_ofx::host::state()
        .take_messages()
        .into_iter()
        .map(|message| message.text)
        .filter(|text| !text.is_empty())
        .collect()
}

/// One saved `.lumfx` preset in the user's library: the display name it was
/// saved under and the file to read when applying it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgePresetInfo {
    pub name: String,
    pub path: String,
    /// The group it is filed in, with `/` between nested groups. Empty at the
    /// top of the library.
    pub group: String,
    /// Whether it carries transform keys or text animators as well as effects.
    pub keyed: bool,
}

/// Every `.lumfx` in the preset library and its groups, sorted by name — what the
/// Effects & presets browser lists. A file that is not a preset (unreadable,
/// or not preset JSON) is simply not listed; the folder is the user's to put
/// things in, and a stray file there is not a fault.
#[frb(sync)]
pub fn list_presets() -> Vec<BridgePresetInfo> {
    let extension = lumit_core::preset::PRESET_EXTENSION;
    let mut presets: Vec<BridgePresetInfo> = lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, extension))
        .unwrap_or_default();
    // The presets that come with Lumit, in their own group.
    if let Some(dir) = crate::api::presets::shipped_dir() {
        presets.extend(presets_in(&dir, extension));
    }
    presets
}

/// Every `.lumgrp` **node group** in the same library folder, sorted by name —
/// what the graph canvas's search offers beside the drivers.
///
/// The same folder as the effect presets, because it is the same kind of thing:
/// something this person saved to use again, on any project.
#[frb(sync)]
pub fn list_node_groups() -> Vec<BridgePresetInfo> {
    lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, lumit_core::preset::GROUP_EXTENSION))
        .unwrap_or_default()
}

/// Every `.lumngrp` **graph group** in the same library folder, sorted by
/// name, which is what the node graph canvas's console offers
/// (docs/impl/node-graph-comp.md §5.8).
///
/// Its own extension rather than the driver groups', so neither listing can
/// offer the other's file: the two canvases hold different kinds of box, and a
/// group of one means nothing to the other.
#[frb(sync)]
pub fn list_graph_groups() -> Vec<BridgePresetInfo> {
    lumit_project::presets_dir()
        .map(|dir| presets_in(&dir, lumit_core::preset::COMP_GROUP_EXTENSION))
        .unwrap_or_default()
}

/// What a saved group says about itself beside its boxes: what the Saved
/// groups window lists and the shelf shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeSavedGroupDetails {
    pub name: String,
    pub description: String,
    /// Which chip of the label palette it wears, as an index.
    pub colour: u32,
    /// Whether it is kept on the shelf above the canvas.
    pub shelf: bool,
}

/// Write a saved group's details into its file and move the file to `to`,
/// which is the same path unless the name changed.
///
/// Refused when `to` is some other file, so an edit never writes over a saved
/// group.
#[frb(sync)]
pub fn edit_saved_group(
    path: String,
    to: String,
    details: BridgeSavedGroupDetails,
) -> Result<(), BridgeError> {
    let (from, to) = (std::path::Path::new(&path), std::path::Path::new(&to));
    // The same file under another spelling is not a clash: a file system that
    // ignores case finds the old file at the new name.
    if to.exists() && std::fs::canonicalize(to).ok() != std::fs::canonicalize(from).ok() {
        return Err(BridgeError::InvalidPreset);
    }
    let text = std::fs::read_to_string(from).map_err(|_| BridgeError::InvalidPreset)?;
    let mut saved: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| BridgeError::InvalidPreset)?;
    let fields = saved.as_object_mut().ok_or(BridgeError::InvalidPreset)?;
    fields.insert("name".to_owned(), details.name.into());
    fields.insert("description".to_owned(), details.description.into());
    fields.insert("colour".to_owned(), details.colour.into());
    fields.insert("shelf".to_owned(), details.shelf.into());
    let text = serde_json::to_string_pretty(&saved).map_err(|_| BridgeError::InvalidPreset)?;
    lumit_ingress::files::write_whole(from, text.as_bytes())
        .and_then(|()| std::fs::rename(from, to))
        .map_err(|_| BridgeError::InvalidPreset)
}

/// A preset file's text, ready for `load_preset`, whichever kind of preset the
/// file is.
///
/// A Lumit `.lumfx` is handed back as it is. An After Effects `.ffx` is read
/// and converted first, so the panels have one call to make and one kind of
/// text to apply: its pseudo effects arrive as Custom controls, the effects
/// Lumit has arrive as Lumit's, and its expressions come with them.
///
/// The file is told apart by its first bytes and not by its name. A file that
/// is neither is refused as any other non-preset is.
///
/// Not sync: it reads a file, and converts one that is After Effects' own.
pub fn read_effect_preset(path: String) -> Result<String, BridgeError> {
    let path = std::path::Path::new(&path);
    if !lumit_import::is_ffx(path) {
        return std::fs::read_to_string(path).map_err(|_| BridgeError::InvalidPreset);
    }
    let (effects, _report) =
        lumit_import::open_ffx(path).map_err(|_| BridgeError::InvalidPreset)?;
    let name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    lumit_core::preset::to_json(&name, &effects).map_err(|_| BridgeError::InvalidPreset)
}

/// What an import of After Effects presets did.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeFfxImport {
    /// Presets written into the library.
    pub imported: u32,
    /// Presets left out: unreadable, holding no effect, or named like one
    /// already in the library.
    pub skipped: u32,
}

/// Convert every After Effects `.ffx` in `folder`, and the folders inside it,
/// into a `.lumfx` in the preset library, where the Effects & presets panel
/// lists it in the same groups. A preset already in the library is never
/// written over.
///
/// Not sync: a folder of presets can be a few hundred files.
pub fn import_ffx_presets(folder: String) -> Result<BridgeFfxImport, BridgeError> {
    let library = lumit_project::presets_dir().ok_or(BridgeError::InvalidPreset)?;
    std::fs::create_dir_all(&library).map_err(|_| BridgeError::InvalidPreset)?;
    Ok(crate::api::presets::import_ffx_into(
        std::path::Path::new(&folder),
        &library,
    ))
}

/// Where the preset library lives, created on first ask — the save dialogue's
/// default folder, so a saved preset appears in the listing without the user
/// navigating anywhere. `None` only when the platform has no home directory.
#[frb(sync)]
pub fn presets_dir_path() -> Option<String> {
    let dir = lumit_project::presets_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.to_string_lossy().into_owned())
}

/// The listing itself, on any folder and for either extension — split from
/// [`list_presets`] so the scan is testable without touching the user's real
/// library, and shared with [`list_node_groups`] so an effect preset and a node
/// group are found, named and sorted by exactly the same rules.
#[frb(ignore)]
pub(crate) fn presets_in(dir: &std::path::Path, extension: &str) -> Vec<BridgePresetInfo> {
    let mut out: Vec<BridgePresetInfo> = Vec::new();
    for folder in crate::api::presets::folders_under(dir) {
        let Some(group) = crate::api::presets::group_of(dir, &folder) else {
            continue;
        };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        out.extend(entries.filter_map(|entry| {
            let entry = entry.ok()?;
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
            {
                return None;
            }
            let facts = crate::preset_facts::of(&entry, &path)?;
            Some(BridgePresetInfo {
                name: facts.name,
                path: path.to_string_lossy().into_owned(),
                group: group.clone(),
                keyed: facts.keyed,
            })
        }));
    }
    out.sort_by_cached_key(|preset| preset.name.to_lowercase());
    out
}

/// What `scalar` reads as at `time` — the value the picture is actually showing.
///
/// The panel needs this at exactly two moments, and both would be wrong done in
/// Dart. Turning animation *off* keeps the value the curve currently has, rather
/// than snapping to whatever the first key holds; adding a key at the playhead
/// seeds it with the value already on screen, so the act of adding a key never
/// moves the picture. Bezier keys make either one a real evaluation, not a
/// lerp — so this is the engine's own [`lumit_core::anim::evaluate`] rather than
/// a second implementation that would disagree with the renderer.
///
/// Sampling is in `f64` seconds, matching the engine: exactness is a property of
/// key *times* (which cross as integer pairs), not of a sampled value.
#[frb(sync)]
pub fn sample_scalar(scalar: BridgeScalar, time: BridgeRational) -> f64 {
    sample_at(scalar, seconds_of(time))
}

/// Every one of `scalars` at the same `time`, in the order they were given.
///
/// The same answers as calling [`sample_scalar`] once per scalar, and the reason
/// it exists is that the panel wants them all at once: on each frame of a scrub
/// or a playback, *every* animated row on screen asks what its curve reads now.
/// That was one crossing of the boundary per row per frame — chatter that grew
/// with the number of lanes open, so a `U` on a busy layer made the playhead
/// lag over frames the cache already held. One crossing carries the lot.
#[frb(sync)]
pub fn sample_scalars(scalars: Vec<BridgeScalar>, time: BridgeRational) -> Vec<f64> {
    let seconds = seconds_of(time);
    scalars
        .into_iter()
        .map(|scalar| sample_at(scalar, seconds))
        .collect()
}

/// [`sample_scalars`], and with them Orientations, three scalars each in
/// `turns`, read as the render reads them: between keys the three turn round
/// together rather than each on its own. The scalars' values come first, then
/// three for each Orientation, in order. One crossing for the lot.
#[frb(sync)]
pub fn sample_scalars_and_turns(
    scalars: Vec<BridgeScalar>,
    turns: Vec<BridgeScalar>,
    time: BridgeRational,
) -> Vec<f64> {
    let seconds = seconds_of(time);
    let mut out: Vec<f64> = scalars
        .into_iter()
        .map(|scalar| sample_at(scalar, seconds))
        .collect();
    for turn in turns.chunks_exact(3) {
        let mut group = lumit_core::model::TransformGroup::default();
        for (to, from) in group.orientation.iter_mut().zip(turn) {
            to.animation = from
                .animation_at(Rational::ZERO)
                .unwrap_or(Animation::Static(0.0));
        }
        let (x, y, z) = group.orientation_at(seconds, &|p| p.value_at(seconds));
        out.extend([x, y, z]);
    }
    out
}

/// A bridge time in seconds, and zero for the denominator no rational has.
fn seconds_of(time: BridgeRational) -> f64 {
    if time.den == 0 {
        0.0
    } else {
        time.num as f64 / time.den as f64
    }
}

/// The keys an expression carries, on the comp's clock as they crossed, or
/// `None` for none.
fn keys_of(keys: Option<&[BridgeKeyframe]>) -> Option<Vec<Keyframe>> {
    let keys: Vec<Keyframe> = keys?
        .iter()
        .map(|k| Keyframe {
            time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
            value: k.value,
            interp_in: k.interp_in.write(),
            interp_out: k.interp_out.write(),
        })
        .collect();
    (!keys.is_empty()).then_some(keys)
}

/// The shared body of the two samplers above: what one scalar reads at
/// `seconds`, with no expression context.
fn sample_at(scalar: BridgeScalar, seconds: f64) -> f64 {
    match scalar {
        BridgeScalar::Static(value) => value,
        BridgeScalar::Keyframed(keys) => {
            let keys: Vec<Keyframe> = keys
                .iter()
                .map(|k| Keyframe {
                    time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
                    value: k.value,
                    interp_in: k.interp_in.write(),
                    interp_out: k.interp_out.write(),
                })
                .collect();
            lumit_core::anim::evaluate(&keys, seconds).unwrap_or(0.0)
        }
        BridgeScalar::Expression(expr, language, keys) => {
            // With its keys in hand it reads them as a render does, at this
            // time: a looped Retime shows the moment it is showing.
            if let Some(keys) = keys_of(keys.as_deref()) {
                let mut at = ExpressionContext::detached();
                at.comp_time = seconds;
                let slot =
                    lumit_core::expression::script::Slot::default().in_language(language.read());
                return lumit_core::expression::within_steps(
                    lumit_core::expression::INTERFACE_STEPS,
                    || {
                        lumit_core::expression::evaluate_with_keys(
                            language.read(),
                            &expr,
                            Some(Arc::new(at)),
                            slot,
                            keys,
                            seconds,
                        )
                    },
                );
            }
            lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
                lumit_core::expression::evaluate_in(language.read(), &expr, None)
            })
        }
    }
}

/// The row an expression sits on, so a sampler reads it as that row: a
/// point's halves carry the same text and each takes its own number.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeExpressionRow {
    Transform(BridgeTransformProp),
    /// An effect's parameter by the effect's id and the parameter's.
    Effect {
        effect: Uuid,
        param: String,
    },
}

impl BridgeExpressionRow {
    #[frb(ignore)]
    fn core(&self) -> lumit_core::expression::Row<'_> {
        match self {
            BridgeExpressionRow::Transform(prop) => {
                lumit_core::expression::Row::Transform(prop.core())
            }
            BridgeExpressionRow::Effect { effect, param } => lumit_core::expression::Row::Effect {
                effect: *effect,
                param,
            },
        }
    }
}

/// What a wire into `row` on `layer` carries at comp time `time`, or `None`
/// when no wire drives it. The engine reads this in the row's place, so the
/// interface shows it too (as copy 0, for a driver that reads the copy).
pub(super) fn driven_value(
    layer: &LayerReference,
    time: Rational,
    row: Option<&BridgeExpressionRow>,
) -> Option<f64> {
    let Some(BridgeExpressionRow::Effect { effect, param }) = row else {
        return None;
    };
    let comp_time = time.to_f64();
    let doc = document_for(layer)?;
    let comp = doc.comp(layer.comp_id)?;
    let owner = comp.layers.iter().find(|l| l.id == layer.layer_id)?;
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time,
        current_depth: 0,
        inputs: None,
    });
    let tap = lumit_render::audio_tap::DocumentAudio::new(&doc, comp, comp_time);
    let seed = owner
        .effects
        .iter()
        .chain(&owner.graph.nodes)
        .filter(|e| e.id == *effect)
        .any(|e| e.seed_at(param, comp_time).is_some());
    let carried = lumit_render::audio_tap::with_cached_audio(|| {
        lumit_core::fx::drivers::driven_param(
            &owner.graph,
            *effect,
            param,
            lumit_core::time::layer_time(comp_time, owner.start_offset.0),
            context,
            Some(&tap),
        )
    });
    carried.map(|v| match seed {
        true => f64::from(lumit_core::model::EffectParam::whole_seed(v)),
        false => v,
    })
}

#[frb(sync)]
pub fn sample_scalar_with_context(
    scalar: BridgeScalar,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> f64 {
    // A wire wins over whatever the row holds, as it does in the render.
    let at = Rational::new(time.num, time.den).unwrap_or(Rational::ZERO);
    if let Some(v) = driven_value(&layer, at, row.as_ref()) {
        return v;
    }
    let seconds = seconds_of(time);
    match scalar {
        BridgeScalar::Static(value) => value,
        BridgeScalar::Keyframed(keys) => {
            let keys: Vec<Keyframe> = keys
                .iter()
                .map(|k| Keyframe {
                    time: Rational::new(k.time.num, k.time.den).unwrap_or(Rational::ZERO),
                    value: k.value,
                    interp_in: k.interp_in.write(),
                    interp_out: k.interp_out.write(),
                })
                .collect();
            lumit_core::anim::evaluate(&keys, seconds).unwrap_or(0.0)
        }
        BridgeScalar::Expression(expr, language, keys) => {
            let Some(doc) = document_for(&layer) else {
                return 0.0;
            };

            let context = Arc::new(ExpressionContext {
                document: doc.clone(),
                comp: Some(layer.comp_id),
                layer: Some(layer.layer_id),
                comp_time: Rational::new(time.num, time.den)
                    .unwrap_or(Rational::ZERO)
                    .to_f64(),
                current_depth: 0,
                inputs: None,
            });
            let slot = own_slot(&context, &expr, held, seconds, row.as_ref());
            // This runs on the interface's thread, for every row on screen.
            lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
                match keys_of(keys.as_deref()) {
                    Some(keys) => lumit_core::expression::evaluate_with_keys(
                        language.read(),
                        &expr,
                        Some(context),
                        slot,
                        keys,
                        seconds,
                    ),
                    None => lumit_core::expression::evaluate_with(
                        language.read(),
                        &expr,
                        Some(context),
                        slot,
                    ),
                }
            })
        }
    }
}

/// Why an expression on `layer` gives no number at `time`, or `None` when it
/// runs. The sentence an expression's editor shows under the text.
#[frb(sync)]
pub fn expression_fault(
    expression: String,
    language: BridgeExpressionLanguage,
    time: BridgeRational,
    layer: LayerReference,
    held: Option<BridgeScalar>,
    row: Option<BridgeExpressionRow>,
) -> Option<String> {
    let doc = document_for(&layer)?;
    let context = Arc::new(ExpressionContext {
        document: doc,
        comp: Some(layer.comp_id),
        layer: Some(layer.layer_id),
        comp_time: Rational::new(time.num, time.den)
            .unwrap_or(Rational::ZERO)
            .to_f64(),
        current_depth: 0,
        inputs: None,
    });
    let keys = match &held {
        Some(BridgeScalar::Expression(_, _, keys)) => keys_of(keys.as_deref()),
        Some(BridgeScalar::Keyframed(keys)) => keys_of(Some(keys)),
        _ => None,
    };
    let slot = own_slot(&context, &expression, held, seconds_of(time), row.as_ref());
    // On the interface's thread, as the sampler above is.
    lumit_core::expression::within_steps(lumit_core::expression::INTERFACE_STEPS, || {
        lumit_core::expression::fault_in(
            language.read(),
            &expression,
            Some(context),
            slot,
            row.as_ref().map(BridgeExpressionRow::core),
            keys,
        )
    })
}

/// What an expression knows about its property, as a render gives it: `value`
/// and `wiggle` read this. `held` is the property as it is while new text is
/// typed for it, and `None` when the text is already the property's own.
/// `row` is the row asking, when it is known.
fn own_slot(
    context: &ExpressionContext,
    expression: &str,
    held: Option<BridgeScalar>,
    seconds: f64,
    row: Option<&BridgeExpressionRow>,
) -> lumit_core::expression::script::Slot {
    use lumit_core::expression::{script::Slot, slot_of_row, slot_on_layer};
    // Not an expression yet, so the number it shows is what one will read.
    let own = match &held {
        Some(BridgeScalar::Expression(..)) | None => None,
        Some(number) => Some(sample_at(number.clone(), seconds)),
    };
    if let Some(row) = row {
        return slot_of_row(context, row.core(), own);
    }
    match (held, own) {
        (_, Some(own)) => Slot::new(&[own], 0, 0),
        (Some(BridgeScalar::Expression(text, _, _)), None) => slot_on_layer(context, &text),
        _ => slot_on_layer(context, expression),
    }
}

/// The project document a layer reference points into.
///
/// `None` when the project has gone — closed between the panel asking and this
/// answering, or a lock poisoned by an unrelated panic. Neither is worth taking
/// the app down for from inside an FFI call, where a panic unwinds across the
/// language boundary rather than into a handler, so the samplers below fall
/// back to the un-driven value instead.
pub(crate) fn document_for(layer: &LayerReference) -> Option<Arc<lumit_core::model::Document>> {
    let projects = PROJECTS.read().ok()?;
    let project = projects.get(&layer.project_id)?.clone();
    drop(projects);
    let state = project.read().ok()?;
    Some(state.store.snapshot())
}

#[frb(sync)]
pub fn sample_scalar_range_with_context(
    scalar: BridgeScalar,
    layer: LayerReference,
    start: BridgeRational,
    end: BridgeRational,
    samples: i64,
    row: Option<BridgeExpressionRow>,
) -> Vec<f64> {
    match scalar {
        BridgeScalar::Expression(expr, language, _) => {
            let Some(doc) = document_for(&layer) else {
                return Vec::new();
            };

            let start = Rational::new(start.num, start.den)
                .unwrap_or(Rational::ZERO)
                .to_f64();

            let end = Rational::new(end.num, end.den)
                .unwrap_or(Rational::ZERO)
                .to_f64();

            let context = ExpressionContext {
                document: doc.clone(),
                comp: Some(layer.comp_id),
                layer: Some(layer.layer_id),
                comp_time: 0.0, // this time will be overwritten internally,
                current_depth: 0,
                inputs: None,
            };
            // The whole curve shares what one frame of a render may spend, so
            // a loop that never ends costs one repaint a fixed amount.
            lumit_core::expression::within_steps(
                lumit_core::expression::INTERFACE_STEPS.saturating_mul(20),
                || {
                    lumit_core::expression::evaluate_range(
                        language.read(),
                        &expr,
                        Some(&context),
                        start,
                        end,
                        samples,
                        row.as_ref().map(BridgeExpressionRow::core),
                    )
                },
            )
        }
        // Only an expression needs sampling by evaluation. A static value is
        // flat and a keyframed one is drawn from its keys, both of which the
        // graph editor already has without asking the engine.
        _ => Vec::new(),
    }
}

/// One declared parameter of an effect, as the panel needs to *draw* it:
/// what to call it, what kind of control it is, and the range or option list
/// that control needs.
///
/// This is the schema, not the value — [`BridgeEffectValue`] carries what a
/// particular instance currently holds. The panel needs both: the value to show,
/// and this to know whether "0.5" wants a slider from 0 to 100 or a colour
/// channel, and what the third entry in a dropdown is called.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamInfo {
    /// Stable snake_case id — the key [`BridgeEffectInstance::get_value`] and
    /// `set_value` take.
    pub id: String,
    pub label: String,
    pub kind: BridgeParamKind,
    /// What the number *is*: the rider the row draws beside the value,
    /// and — on a point pair — the unit a Viewer pick has to write in. Declared
    /// per parameter engine-side, so a row's unit travels with the row rather
    /// than with its id and the panel never has to guess.
    pub unit: BridgeUnit,
    /// Whether this row comes from the **instance** rather than from the
    /// effect's declaration (docs/impl/effect-registry.md §4): a Custom
    /// shader's uniform, a Node graph's Input. False for every row
    /// [`list_parameters`] answers, since a match name can only ever say what
    /// the effect declares. The panel draws the two the same; the flag is for
    /// the one row that sits between them, the Sync affordance
    /// (docs/impl/custom-shader.md §1.5).
    pub derived: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BridgeUnsetMask {
    FirstMask,
    FirstPath,
    Nothing,
}

/// What kind of control a parameter wants, and the numbers that control needs.
///
/// Mirrors [`lumit_core::fx::schema::ParamKind`]. `Seed` and `Layer` carry nothing: a
/// seed is any `u32`, and a layer picker's options are the comp's own layers,
/// which the panel already has.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeParamKind {
    Float {
        default: f64,
        /// The slider's travel. Typing may exceed it (docs/08 §1.2); only
        /// `hard_min`/`hard_max` may not.
        slider_min: f64,
        slider_max: f64,
        /// Hard bounds, either side open (a threshold clamps at zero
        /// below and runs unbounded above).
        hard_min: Option<f64>,
        hard_max: Option<f64>,
    },
    /// A whole-number parameter (docs/08 §1.2): the value is still a Float
    /// scalar in the model — the kind only asks the row to step, display and
    /// commit whole numbers.
    Int {
        default: i64,
        slider_min: i64,
        slider_max: i64,
        hard_min: Option<i64>,
        hard_max: Option<i64>,
    },
    /// Degrees, drawn as a dial beneath the number (docs/07 §6). The value
    /// crossing the bridge is a [`BridgeEffectValue::Float`] — an angle is a
    /// number of degrees, and this kind only says which control to draw.
    /// Unbounded, so the dial winds through full turns.
    Angle {
        default: f64,
        /// Snapping increment in degrees while a modifier is held.
        dial_step: f64,
    },
    Choice {
        options: Vec<String>,
        default: u32,
        /// Option indices after which the dropdown draws a group divider (T21).
        /// Empty for an ungrouped list.
        dividers_after: Vec<u32>,
    },
    Bool {
        default: bool,
    },
    Colour {
        /// Scene-linear RGBA. Channels animate independently in the model, so
        /// the panel edits four scalars behind one swatch.
        default: Vec<f64>,
        /// Per-channel edit range — a linear value may exceed 1 (an HDR tint)
        /// or dip below 0 (a lift), so each colour declares its own.
        min: f64,
        max: f64,
    },
    Seed,
    File {
        /// Lower-case extensions without the dot, for the open dialog.
        filter: Vec<String>,
        filter_name: String,
    },
    /// A name from the project's OCIO config, drawn as a dropdown the panel
    /// fills from the colour summary it already holds (docs/impl/ocio.md
    /// §6.6). The value crossing is a [`BridgeEffectValue::Text`]: the
    /// config's own spelling, empty for unset.
    ColourName {
        role: BridgeColourNameRole,
    },
    /// A short text the user types, drawn as a single-line text field. The
    /// value crossing is a [`BridgeEffectValue::Text`], and the engine cuts
    /// what is set to its cap (`lumit_core::fx::params::TEXT_MAX_BYTES`).
    Text {
        default: String,
    },
    Layer,
    /// One clip on the layer a sibling [`BridgeParamKind::Layer`] row names
    /// (docs/impl/audio-nodes.md §3). The panel draws that layer's clips by
    /// name and start, with None as the unset entry; the clips come from the
    /// read model the panel already holds, so the row costs no call of its
    /// own. A row whose layer row names nothing has nothing to offer, and
    /// says so.
    Clip,
    /// One of the **owning layer's masks**, whose geometry the effect walks
    /// (docs/08 §1.2). The panel draws the layer's masks by name, with
    /// `unset` naming the unset entry; the mask names come from the read model
    /// the panel already holds, so the row costs no call of its own.
    MaskPath {
        unset: BridgeUnsetMask,
    },
    /// A tone curve, drawn as a curve editor. The panel edits the
    /// point list itself; there is no range to declare, because the points
    /// live in the unit square by definition. `default` is the shape Reset
    /// goes back to: the diagonal for a tone curve, the flat middle line for
    /// a hue curve.
    Curve {
        default: Vec<Vec<f32>>,
    },
    /// An outline inside a box, as up to 32 points in `-1..1` of it. The
    /// row shows how many there are; the Viewer draws them.
    Shape,
    /// A ramp's stops, drawn as the ramp. Its two ends are the colour rows
    /// `from` and `to`.
    Gradient {
        from: String,
        to: String,
        max: f64,
    },
    /// A closed range, drawn as a track and thumb with the value
    /// beside it. `min`/`max` are the travel *and* the hard bound — that is
    /// what closed means — so the row refuses a typed value outside them.
    ///
    /// The value crossing the bridge is a [`BridgeEffectValue::Float`], the
    /// arrangement `Int` and `Angle` already use: the kind says which control
    /// to draw, not how the number is stored, so the row keeps every float
    /// affordance including keyframes and the graph editor.
    Slider {
        default: f64,
        min: f64,
        max: f64,
        /// Whether the thumb moves through the range logarithmically: travel
        /// `t` in 0..1 sits at `min × (max/min)^t`, which is what a frequency
        /// row wants (docs/impl/audio-effects.md §2). The value crossing is
        /// unchanged, because the curve is the *control*, not the number.
        log: bool,
    },
    /// A **button**, drawn as one and pressed through
    /// [`crate::api::layer::LayerReference::fire_effect_action`]. It carries no
    /// value at all — no default, no range, nothing in
    /// [`BridgeEffectInstanceInfo::values`] — because a press is an event and
    /// not a number that could be keyframed, undone or interpolated.
    Action,
}

/// Which of the config's lists a [`BridgeParamKind::ColourName`] row offers
/// ([`lumit_core::fx::colour_name::ColourNameRole`]). A View row lists the views of the
/// display its sibling `display` row names.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeColourNameRole {
    Space,
    Display,
    View,
    Look,
    /// Read-only: the row shows what the loaded config calls itself.
    Config,
}

/// Every parameter `effect` declares, in schema order — what the panel draws a
/// row per.
///
/// Keyed by the same `match_name` [`list_effects`] hands out and `add_effect`
/// takes. An unknown name is an empty list rather than an error: a project
/// carrying an effect this build does not know still opens, and its instance
/// simply has no rows to draw.
#[frb(sync)]
pub fn list_parameters(effect: String) -> Vec<BridgeParamInfo> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };

    bridge_params(schema.params)
}

fn bridge_params(params: &[lumit_core::fx::schema::ParamSchema]) -> Vec<BridgeParamInfo> {
    use lumit_core::fx::schema::ParamKind;

    let ceiling = |id: &str| {
        params.iter().find_map(|p| match p.kind {
            ParamKind::Colour { range, .. } if p.id == id => Some(range.1),
            _ => None,
        })
    };
    params
        .iter()
        .map(|param| {
            let mut info = bridge_param(param);
            if let BridgeParamKind::Gradient { from, max, .. } = &mut info.kind {
                *max = ceiling(from).unwrap_or(1.0);
            }
            info
        })
        .collect()
}

/// One declared row, as the panel reads it.
///
/// Lifted out of [`list_parameters`] so the **derived** rows an instance carries
/// (docs/impl/custom-shader.md §1.5) cross by the identical road: a derived
/// parameter is an ordinary `ParamSchema`, and nothing downstream of here may
/// be able to tell the two apart.
#[frb(ignore)]
pub(crate) fn bridge_param(param: &lumit_core::fx::schema::ParamSchema) -> BridgeParamInfo {
    use lumit_core::fx::schema::ParamKind;

    let kind = match param.kind {
        ParamKind::Float {
            default,
            slider,
            hard,
        } => BridgeParamKind::Float {
            default,
            slider_min: slider.0,
            slider_max: slider.1,
            hard_min: hard.0,
            hard_max: hard.1,
        },
        // A closed range crosses as its own kind now that the
        // panel draws one: a track and thumb with the value beside it.
        // The *value* still crosses as a Float scalar, so the row keeps
        // every float path — keyframes, the graph editor, the
        // expression seed — exactly as an Int row does.
        ParamKind::Slider {
            default,
            range,
            log,
        } => BridgeParamKind::Slider {
            default,
            min: range.0,
            max: range.1,
            log,
        },
        ParamKind::Int {
            default,
            slider,
            hard,
        } => BridgeParamKind::Int {
            default,
            slider_min: slider.0,
            slider_max: slider.1,
            hard_min: hard.0,
            hard_max: hard.1,
        },
        ParamKind::Choice {
            options,
            default,
            dividers_after,
        } => BridgeParamKind::Choice {
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            default,
            dividers_after: dividers_after.to_vec(),
        },
        ParamKind::Bool { default } => BridgeParamKind::Bool { default },
        ParamKind::Colour { default, range } => BridgeParamKind::Colour {
            default: default.to_vec(),
            min: range.0,
            max: range.1,
        },
        ParamKind::Seed => BridgeParamKind::Seed,
        ParamKind::File {
            filter,
            filter_name,
        } => BridgeParamKind::File {
            filter: filter.iter().map(|f| (*f).to_owned()).collect(),
            filter_name: filter_name.to_owned(),
        },
        ParamKind::Angle { default, dial_step } => BridgeParamKind::Angle { default, dial_step },
        ParamKind::ColourName { role } => BridgeParamKind::ColourName {
            role: match role {
                lumit_core::fx::colour_name::ColourNameRole::Space => BridgeColourNameRole::Space,
                lumit_core::fx::colour_name::ColourNameRole::Display => {
                    BridgeColourNameRole::Display
                }
                lumit_core::fx::colour_name::ColourNameRole::View => BridgeColourNameRole::View,
                lumit_core::fx::colour_name::ColourNameRole::Look => BridgeColourNameRole::Look,
                lumit_core::fx::colour_name::ColourNameRole::Config => BridgeColourNameRole::Config,
            },
        },
        ParamKind::Text { default } => BridgeParamKind::Text {
            default: default.to_owned(),
        },
        // `self_default` is an engine-side instantiation detail —
        // the panel draws the same picker either way, and
        // the value it edits already carries the layer id.
        ParamKind::Layer { .. } => BridgeParamKind::Layer,
        // Nothing to send: the list a clip row offers is the chosen layer's
        // clips, which the read model already carries.
        ParamKind::Clip => BridgeParamKind::Clip,
        // Turbiniu's second guide follows its first when unset, as the draw
        // builder has it, so it is named for that.
        ParamKind::MaskPath { self_default } => BridgeParamKind::MaskPath {
            unset: match (self_default, param.id) {
                (true, _) => BridgeUnsetMask::FirstMask,
                (false, "mask_2") => BridgeUnsetMask::FirstPath,
                (false, _) => BridgeUnsetMask::Nothing,
            },
        },
        // The declared shape, which is what Reset goes back to.
        ParamKind::Curve { default } => BridgeParamKind::Curve {
            default: default.iter().map(|xy| xy.to_vec()).collect(),
        },
        ParamKind::Shape => BridgeParamKind::Shape,
        ParamKind::Gradient { from, to } => BridgeParamKind::Gradient {
            from: from.to_owned(),
            to: to.to_owned(),
            max: 1.0,
        },
        // A button. The row crosses so the panel can draw one;
        // the *value* never does, because there is none — the press
        // goes back as an event on the owning layer
        // (`fire_effect_action`), not as a write.
        ParamKind::Action => BridgeParamKind::Action,
    };
    BridgeParamInfo {
        id: param.id.to_owned(),
        label: param.label.to_owned(),
        kind,
        unit: bridge_unit(param.unit),
        derived: false,
    }
}

/// One **derived** row, as the panel reads it: [`bridge_param`] with the flag
/// set, and nothing else different, because nothing else is.
#[frb(ignore)]
pub(crate) fn bridge_derived_param(param: &lumit_core::fx::schema::ParamSchema) -> BridgeParamInfo {
    BridgeParamInfo {
        derived: true,
        ..bridge_param(param)
    }
}

/// The unit a parameter's number is in — what the row draws as its
/// rider beside the value, and what a point pick has to write in.
///
/// Mirrors [`lumit_core::fx::params::Unit`] with the two the seam has no use for
/// folded away: `Unset` is a build failure engine-side, so nothing that ships
/// can carry it, and `PctDiag` is forbidden to every parameter. Both
/// arrive here as [`BridgeUnit::Raw`] — the panel draws no rider, which is the
/// honest answer for a unit that must not exist.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeUnit {
    /// A plain number: a gamma, a count, a stop, a rate in Hz. No rider.
    Raw,
    /// Per cent, where 100 is the whole of whatever it is a share of.
    Percent,
    /// Pixels at composition size (px@comp) — the one spatial unit.
    Px,
    Degrees,
    Seconds,
    /// Comp-rate frames.
    Frames,
}

#[frb(ignore)]
pub(crate) fn bridge_unit(unit: lumit_core::fx::params::Unit) -> BridgeUnit {
    use lumit_core::fx::params::Unit as U;
    match unit {
        U::Percent => BridgeUnit::Percent,
        U::Px => BridgeUnit::Px,
        U::Degrees => BridgeUnit::Degrees,
        U::Seconds => BridgeUnit::Seconds,
        U::Frames => BridgeUnit::Frames,
        // See [`BridgeUnit`]: neither can reach a shipped parameter, and
        // "no rider" is what a panel should draw if one ever did. A share of
        // the frame runs 0 to 1, so a "%" beside it would be wrong.
        U::Raw | U::Unset | U::PctDiag | U::FrameWidth | U::FrameHeight => BridgeUnit::Raw,
    }
}

/// The engine unit a [`BridgeUnit`] names, for the one thing that crosses back
/// the other way: a node graph's Input box, whose unit the Node panel's form
/// writes ([`crate::api::comp_graph::BridgeGraphInput`]).
///
/// Exact over the four an Input may take, `Raw`, `Px`, `Degrees` and
/// `Percent`, so a declaration read out and written back is the one it was.
#[frb(ignore)]
pub(crate) fn core_unit(unit: BridgeUnit) -> lumit_core::fx::params::Unit {
    use lumit_core::fx::params::Unit as U;
    match unit {
        BridgeUnit::Raw => U::Raw,
        BridgeUnit::Percent => U::Percent,
        BridgeUnit::Px => U::Px,
        BridgeUnit::Degrees => U::Degrees,
        BridgeUnit::Seconds => U::Seconds,
        BridgeUnit::Frames => U::Frames,
    }
}

/// One **vector pair** of an effect: two adjacent `_x`/`_y` Float parameters
/// the panel draws as one row of two wells with a chain between them.
///
/// The convention used to be read off the ids at the seam, by whoever needed
/// it; [`lumit_core::fx::schema::EffectSchema::pairs`] is the declaration answering it
/// now, so the panel, the link flag on the instance and the engine all get one
/// answer. `stem` is the key the link flag is stored under, so it is the
/// pair's identity rather than either half's id.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeParamPair {
    pub stem: String,
    pub x: String,
    pub y: String,
    pub is_point: bool,
}

/// An effect's vector pairs, in schema order — the fourth static list beside
/// [`list_parameters`], and memoised on the Dart side for the same reason
/// (the schema never changes, and a fetch per card per rebuild is
/// exactly the traffic the budget test forbids).
///
/// An unknown match name is an empty list rather than an error, like every
/// other schema read: a project carrying an effect this build does not know
/// still opens.
#[frb(sync)]
pub fn list_pairs(effect: String) -> Vec<BridgeParamPair> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };
    schema
        .pairs()
        .map(|p| BridgeParamPair {
            is_point: schema.drags_as_a_point(&p),
            stem: p.stem.to_owned(),
            x: p.x.to_owned(),
            y: p.y.to_owned(),
        })
        .collect()
}

/// One collapsible parameter group of an effect (docs/08 §1.2):
/// the panel tucks the named member rows behind a twirl. An empty `label`
/// renders headerless (the rows appear in place, no twirl) — the shape a
/// conditional run of parameters takes. `visible_when_param` with a
/// non-empty `visible_when_values` shows the group only while that sibling
/// Choice parameter holds one of those indices.
// A group whose schema says its rows are per glass element of a lens
// arrives as exactly that same shape: `visible_when_param` is the Lens
// dropdown and `visible_when_values` lists the lenses whose prescription has
// enough elements for the row. The panel therefore has one visibility rule to
// implement, not two, and learns nothing about optics. Deliberately NOT a doc
// comment: frb mirrors those into the generated Dart, and this note is about
// how the Rust side fills the fields in, which the frontend need not read.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamGroup {
    pub label: String,
    /// Member parameter ids — a contiguous run of the schema's parameters.
    pub params: Vec<String>,
    /// Whether the twirl starts closed.
    pub collapsed: bool,
    /// See the struct docs.
    pub visible_when_param: Option<String>,
    /// See the struct docs. Empty when the group is unconditional.
    pub visible_when_values: Vec<u32>,
}

/// The Lens flare's lens-pick parameter, whose value the per-element coating
/// rows' visibility is resolved against.
///
/// Spelled once, here, because getting it wrong is silent: the panel looks the
/// sibling up by id, finds nothing, and hides every row that names it — which
/// is exactly what shipping `"lens"` instead of `"lens_model"` did. The rows
/// that survived were the ones with an unreachable threshold, whose empty
/// value set means "always". The constants test pins this against the schema.
pub(crate) const LENS_PICK_PARAM: &str = "lens_model";

/// Every parameter group `effect` declares, in schema order (empty for an
/// effect with none, or an unknown name). The panel inserts each group's
/// twirl at its first member's position and hides the members it covers from
/// the flat run.
#[frb(sync)]
pub fn list_parameter_groups(effect: String) -> Vec<BridgeParamGroup> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };
    schema
        .groups
        .iter()
        .map(|g| BridgeParamGroup {
            label: g.label.to_owned(),
            params: g.params.iter().map(|p| (*p).to_owned()).collect(),
            collapsed: g.collapsed,
            // The per-element rows become an ordinary "this sibling
            // Choice holds one of these" rule, resolved from the lens library
            // here so the frontend needs no new mechanism and no notion of an
            // element. The two conditions are mutually exclusive by
            // construction: a group declares one or the other.
            visible_when_param: match (g.visible_when, g.visible_when_lens_elements) {
                (Some((id, _)), _) => Some(id.to_owned()),
                (None, Some(_)) => Some(LENS_PICK_PARAM.to_owned()),
                (None, None) => None,
            },
            visible_when_values: match (g.visible_when, g.visible_when_lens_elements) {
                (Some((_, vs)), _) => vs.to_vec(),
                (None, Some(n)) => {
                    let lenses = lumit_core::fx::lens_flare::coating::lenses_with_at_least(n);
                    // **An empty set means "always visible"** (see
                    // `BridgeParamGroup`), which is the opposite of what an
                    // unreachable threshold wants: no bundled lens has
                    // nineteen elements, so element 19's row must never draw
                    // rather than always draw. A set holding one impossible
                    // index says that in the vocabulary the panel already has.
                    if lenses.is_empty() {
                        vec![u32::MAX]
                    } else {
                        lenses
                    }
                }
                (None, None) => Vec::new(),
            },
        })
        .collect()
}

/// One greying rule: `param`'s row is editable only while `on` satisfies
/// `cond`. The panel evaluates it against values it already holds, so ticking
/// a switch greys its dependent row without a round trip;
/// `lumit_core::fx::enabled::param_enabled` is the same rule in Rust and the authority
/// the tests pin.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeEnabledWhen {
    pub param: String,
    pub on: String,
    pub cond: BridgeEnabledCond,
}

/// The condition half of a [`BridgeEnabledWhen`], mirroring
/// [`lumit_core::fx::schema::EnabledCond`].
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeEnabledCond {
    /// Editable while the named bool holds this value.
    BoolIs(bool),
    /// Editable while the named choice is on this option index.
    ChoiceIs(u32),
    /// Editable while the named choice is on anything but this index.
    ChoiceIsNot(u32),
    /// Editable while the named layer reference actually names a layer.
    LayerSet,
    /// Editable while the named layer reference names no layer.
    LayerUnset,
    Nought,
    NotNought,
    /// Editable while this other bool is on, or while the condition holds.
    Or(String, Box<BridgeEnabledCond>),
}

/// Every greying rule `effect` declares (empty for an effect whose controls are
/// all independent, which is most of them, or for an unknown name — a project
/// carrying an effect this build does not know still opens).
#[frb(sync)]
pub fn list_enabled_when(effect: String) -> Vec<BridgeEnabledWhen> {
    // The **whole** catalogue: a plugin's parameters have to reach Effect
    // controls exactly as a built-in's do, and `BUILTINS` is the compile-time
    // half alone. `def` rather than the catalogue itself, so a
    // **layer style** answers here too: styles are a second list, and a
    // style's rows are drawn by these same widgets.
    let Some(schema) =
        lumit_core::fx::builtins::def(&effect).map(lumit_core::fx::registry::EffectDef::schema)
    else {
        return Vec::new();
    };
    schema
        .enabled_when
        .iter()
        .map(|r| BridgeEnabledWhen {
            param: r.param.to_owned(),
            on: r.on.to_owned(),
            cond: crate::enabled_rules::cond(r.cond),
        })
        .collect()
}

/// An exact rational time in seconds, as `num / den`.
///
/// Keyframe times cross as the integer pair the document stores, never as
/// floating-point seconds (docs/17 "rational time crosses as integers"): a key
/// at 1/3 s read back as 0.333… and written again would no longer land on the
/// frame it was set on, and this round trip has to be exact.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeRational {
    pub num: i64,
    /// Always positive in anything the engine hands out; a zero or negative
    /// denominator coming the other way is refused, not normalised.
    pub den: i64,
}

/// A bezier side's After Effects-compatible handle: `speed` in value-units per
/// second, `influence` as a fraction of the gap to the neighbouring key.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeBezierSide {
    pub speed: f64,
    pub influence: f64,
}

/// An **automatic** bezier side ([`SideInterp::Auto`]): its speed is computed
/// from the key's neighbours, `clamped` saying whether the computation is the
/// plain smooth one or the one that cannot overshoot them.
///
/// `speed` and `influence` are the ease the side carried when it was last
/// free. They cross in both directions untouched, which is what makes
/// Free → Auto → Free give the custom ease back without the write path having
/// to consult what was there before.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeAutoSide {
    pub clamped: bool,
    pub speed: f64,
    pub influence: f64,
}

/// How a keyframe joins its neighbour on one side ([`SideInterp`]).
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BridgeSideInterp {
    Hold,
    Linear,
    Bezier(BridgeBezierSide),
    Auto(BridgeAutoSide),
    Dynamic(dynamic_side::BridgeDynamicSide),
}

impl BridgeSideInterp {
    #[frb(ignore)]
    pub(crate) fn read(side: SideInterp) -> BridgeSideInterp {
        match side {
            SideInterp::Hold => BridgeSideInterp::Hold,
            SideInterp::Linear => BridgeSideInterp::Linear,
            SideInterp::Bezier { speed, influence } => {
                BridgeSideInterp::Bezier(BridgeBezierSide { speed, influence })
            }
            SideInterp::Auto {
                clamped,
                speed,
                influence,
            } => BridgeSideInterp::Auto(BridgeAutoSide {
                clamped,
                speed,
                influence,
            }),
            SideInterp::Dynamic(ease) => {
                BridgeSideInterp::Dynamic(dynamic_side::BridgeDynamicSide::read(ease))
            }
        }
    }

    #[frb(ignore)]
    pub(crate) fn write(self) -> SideInterp {
        match self {
            BridgeSideInterp::Hold => SideInterp::Hold,
            BridgeSideInterp::Linear => SideInterp::Linear,
            BridgeSideInterp::Bezier(side) => SideInterp::Bezier {
                speed: side.speed,
                influence: side.influence,
            },
            BridgeSideInterp::Auto(side) => SideInterp::Auto {
                clamped: side.clamped,
                speed: side.speed,
                influence: side.influence,
            },
            BridgeSideInterp::Dynamic(side) => SideInterp::Dynamic(side.write()),
        }
    }
}

/// One keyframe on one scalar channel.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeKeyframe {
    pub time: BridgeRational,
    pub value: f64,
    /// Approaching this key.
    pub interp_in: BridgeSideInterp,
    /// Leaving this key.
    pub interp_out: BridgeSideInterp,
}

impl BridgeKeyframe {
    /// One key, its time carried into **comp** time by `offset` — the layer's
    /// `start_offset`, where its own zero sits on the composition's clock.
    /// The engine keys every property in layer-local seconds so a
    /// layer's animation travels with it; the interface draws and edits in comp
    /// frames. This is the one place the two are reconciled.
    #[frb(ignore)]
    fn read_at(key: &Keyframe, offset: Rational) -> BridgeKeyframe {
        let time = key.time.checked_add(offset).unwrap_or(key.time);
        BridgeKeyframe {
            time: BridgeRational {
                num: time.num(),
                den: time.den(),
            },
            value: key.value,
            interp_in: BridgeSideInterp::read(key.interp_in),
            interp_out: BridgeSideInterp::read(key.interp_out),
        }
    }

    /// The way back: a comp-time key returned to the layer's own clock.
    #[frb(ignore)]
    fn write_at(&self, offset: Rational) -> Result<Keyframe, BridgeError> {
        let key = Keyframe {
            time: Rational::new(self.time.num, self.time.den)
                .map_err(|_| BridgeError::InvalidKeyframes)?,
            value: self.value,
            interp_in: self.interp_in.write(),
            interp_out: self.interp_out.write(),
        };
        lumit_core::edits::key_on_layer_clock(key, offset).ok_or(BridgeError::InvalidKeyframes)
    }
}

/// The language an expression is written in
/// ([`lumit_core::expression::script::Language`]).
///
/// It crosses with the text every time, in both directions. The person writing
/// an expression picks it, and nothing works it out from the text: the same
/// line can mean two things, and a guess would be wrong quietly.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeExpressionLanguage {
    /// One line of Rhai, Lumit's first language. What an expression with
    /// nothing stored beside it is.
    Rhai,
    /// JavaScript, as After Effects expressions are written.
    JavaScript,
}

impl BridgeExpressionLanguage {
    #[frb(ignore)]
    pub(crate) fn of(language: lumit_core::expression::script::Language) -> Self {
        match language {
            lumit_core::expression::script::Language::Rhai => Self::Rhai,
            lumit_core::expression::script::Language::JavaScript => Self::JavaScript,
        }
    }

    #[frb(ignore)]
    pub(crate) fn read(self) -> lumit_core::expression::script::Language {
        match self {
            Self::Rhai => lumit_core::expression::script::Language::Rhai,
            Self::JavaScript => lumit_core::expression::script::Language::JavaScript,
        }
    }
}

/// One animatable scalar channel: a single number, or the curve it follows.
///
/// The two are separate variants rather than a number plus an "animated" flag
/// because the panel must both tell them apart *and* write either back
/// unchanged. A keyframed parameter read as its value at time zero, then written
/// again, would silently delete the animation — which is exactly the trap the
/// `f64`-only predecessor of this type could not avoid, and why it answered
/// nothing at all for an animated parameter.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeScalar {
    Static(f64),
    /// At least one key, strictly ascending in time — the invariant the
    /// engine's keyframe ops maintain, enforced here on the way in.
    Keyframed(Vec<BridgeKeyframe>),
    /// The text, the language it is written in, and the keys kept under it
    /// (`value` reads them, `loopOut` repeats them). Read, `None` is no keys.
    /// Written, `None` leaves whatever keys the property
    /// has, so a caller that only changes the text need not carry them, and a
    /// list replaces them.
    Expression(
        String,
        BridgeExpressionLanguage,
        Option<Vec<BridgeKeyframe>>,
    ),
}

impl BridgeScalar {
    /// This channel with its keys on the composition's clock — see
    /// [`BridgeKeyframe::read_at`] for why the seam converts. Pass the
    /// layer's `start_offset`; the offset is never guessed, so a caller that
    /// has no layer cannot forget one.
    #[frb(ignore)]
    pub(crate) fn read_at(property: &Property, offset: Rational) -> BridgeScalar {
        match &property.animation {
            Animation::Static(value) => BridgeScalar::Static(*value),
            // A keyframed property with no keys is not a curve anything can
            // evaluate, and the editing ops never produce one (removing the last
            // key collapses to static). It reads as the value the engine itself
            // would evaluate it to, so it normalises on write-back rather than
            // being an unwritable value.
            Animation::Keyframed(keys) if keys.is_empty() => {
                BridgeScalar::Static(property.value_at(0.0))
            }
            Animation::Keyframed(keys) => BridgeScalar::Keyframed(
                keys.iter()
                    .map(|k| BridgeKeyframe::read_at(k, offset))
                    .collect(),
            ),
            Animation::Expression(expr) => BridgeScalar::Expression(
                expr.clone(),
                BridgeExpressionLanguage::of(property.expression_language()),
                property.keys_under_expression().map(|keys| {
                    keys.iter()
                        .map(|k| BridgeKeyframe::read_at(k, offset))
                        .collect()
                }),
            ),
        }
    }

    /// This channel as an [`Animation`], or a calm error when the keys are not a
    /// curve the engine can evaluate.
    ///
    /// Deliberately separate from assigning it: a point or a colour has to
    /// validate every channel *before* writing any of them, or a bad third
    /// channel would leave the parameter half-updated.
    #[frb(ignore)]
    pub(crate) fn animation_at(&self, offset: Rational) -> Result<Animation, BridgeError> {
        match self {
            BridgeScalar::Static(value) => Ok(Animation::Static(*value)),
            BridgeScalar::Keyframed(keys) => {
                let keys = keys
                    .iter()
                    .map(|key| key.write_at(offset))
                    .collect::<Result<Vec<_>, _>>()?;
                lumit_core::edits::keyframed(keys).ok_or(BridgeError::InvalidKeyframes)
            }
            BridgeScalar::Expression(expr, ..) => Ok(Animation::Expression(expr.clone())),
        }
    }

    /// The keys this expression carries, on the layer's clock, when it carries
    /// a list and the list is a curve the engine can evaluate (an empty list
    /// is no keys). `None` for anything else, which leaves a property's keys.
    #[frb(ignore)]
    pub(crate) fn keys_under_at(&self, offset: Rational) -> Option<Vec<Keyframe>> {
        let BridgeScalar::Expression(_, _, Some(keys)) = self else {
            return None;
        };
        let keys: Vec<Keyframe> = keys
            .iter()
            .map(|k| k.write_at(offset))
            .collect::<Result<_, _>>()
            .ok()?;
        if keys.is_empty() {
            return Some(keys);
        }
        match lumit_core::edits::keyframed(keys) {
            Some(Animation::Keyframed(keys)) => Some(keys),
            _ => None,
        }
    }

    #[frb(ignore)]
    pub(crate) fn property(
        &self,
        animation: Animation,
        offset: Rational,
    ) -> Result<Property, BridgeError> {
        use lumit_core::{anim::KEYS_UNDER_EXPRESSION, expression::script::SLOT_KEY};
        let mut property = Property::fixed(0.0);
        self.put(&mut property, animation, offset);
        if let Some(keys) = self.keys_under_at(offset) {
            let keys = serde_json::to_value(keys).map_err(|_| BridgeError::InvalidKeyframes)?;
            if let Some(note) = property
                .extra
                .get_mut(SLOT_KEY)
                .and_then(serde_json::Value::as_object_mut)
            {
                note.insert(KEYS_UNDER_EXPRESSION.into(), keys);
            }
        }
        Ok(property)
    }

    #[frb(ignore)]
    pub(crate) fn property_at(&self, offset: Rational) -> Result<Property, BridgeError> {
        self.property(self.animation_at(offset)?, offset)
    }

    #[frb(ignore)]
    pub(crate) fn written_on(
        &self,
        held: &Property,
        offset: Rational,
    ) -> Result<Property, BridgeError> {
        let mut next = held.clone();
        self.put(&mut next, self.animation_at(offset)?, offset);
        Ok(next)
    }

    /// Put `animation` on `property`: this channel's own, already checked by
    /// [`Self::animation_at`] and held to whatever bounds apply.
    ///
    /// The one way a channel reaches a property that can hold an expression,
    /// because an expression is two things: its text, which is the animation,
    /// and its language, which is written beside it. A caller that assigned
    /// the animation alone would hand a JavaScript expression to Rhai.
    ///
    /// The keys an expression carries go under it when it was already an
    /// expression: a new one keeps the keys the property had, which
    /// [`Property::set_animation`] puts there itself. Keys that are not a curve
    /// the engine can evaluate are left as they were.
    #[frb(ignore)]
    pub(crate) fn put(&self, property: &mut Property, animation: Animation, offset: Rational) {
        let was_expression = matches!(property.animation, Animation::Expression(_));
        property.set_animation(animation);
        if let BridgeScalar::Expression(_, language, _) = self {
            property.set_expression_language(language.read());
            if let (true, Some(keys)) = (was_expression, self.keys_under_at(offset)) {
                property.set_keys_under_expression(&keys);
            }
        }
    }
}

/// A point parameter: two independently animatable axes.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePoint {
    pub x: BridgeScalar,
    pub y: BridgeScalar,
}

/// A colour parameter: four independently animatable scene-linear channels.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeColour {
    pub r: BridgeScalar,
    pub g: BridgeScalar,
    pub b: BridgeScalar,
    pub a: BridgeScalar,
}

/// A file parameter: the paths it references, and the index that selects which
/// one is live. Two paths cannot be blended, so the index only ever steps
/// (hold keyframes); the common case is one path and a static index.
/// An empty `paths` means unset, which the consuming effect treats as identity.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFileParam {
    pub paths: Vec<String>,
    pub index: BridgeScalar,
}

/// One effect parameter's value — the bridge mirror of [`EffectValue`], with one
/// variant per kind so no parameter is unreachable.
///
/// Reading and writing are exact inverses (see the module docs): the write side
/// replaces only what a value actually carries, leaving each property's
/// forward-compatibility `extra` fields in place (docs/10 §1.1), so a document
/// saved by a newer Lumit does not lose anything by being read and written here.
///
/// A `Layer` carries a bare id rather than a `LayerReference` because an effect
/// instance is a detached copy that does not know its own composition; the panel
/// resolves the id against `CompositionReference::get_layers`.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeEffectValue {
    Float(BridgeScalar),
    Point(BridgePoint),
    Colour(BridgeColour),
    Bool(bool),
    Choice(u32),
    Seed(BridgeScalar),
    File(BridgeFileParam),
    Layer(Option<Uuid>),
    /// Which clip on the referenced layer a node listens to, or `None` for
    /// unset. A bare id, as a `Layer` is: the panel resolves it against the
    /// clips it already holds for that layer.
    Clip(Option<Uuid>),
    /// Which of the owning layer's masks an effect walks: the mask id,
    /// or `None` for "First mask". The *geometry* never crosses — the render
    /// flattens it engine-side, beside the op.
    MaskPath(Option<Uuid>),
    /// A tone curve as its own control points: 2..=32 `[x, y]` pairs
    /// in the unit square, in x order. Crosses as written — the engine
    /// straightens what it reads (`CurvePoints::sanitised`), so a panel
    /// mid-drag need not, and a curve is never refused for being momentarily
    /// out of order.
    Curve(Vec<Vec<f32>>),
    /// An outline's points, `[x, y]` in `-1..1` of its box, in order. Crosses
    /// as written; the engine straightens what it reads.
    Shape(Vec<Vec<f32>>),
    /// A ramp's stops between its two colour rows, as a shape gradient's.
    Gradient {
        start: f64,
        end: f64,
        midpoints: Vec<f64>,
        stops: Vec<crate::api::shape::BridgeGradientStop>,
    },
    /// A name from the OCIO config, as the config spells it; empty is unset.
    /// Also what a [`BridgeParamKind::Text`] row holds: the text as typed.
    Text(String),
}

impl BridgeEffectValue {
    /// `offset` is the owning layer's `start_offset`, carrying every key onto
    /// the composition's clock.
    #[frb(ignore)]
    fn read_at(param: &EffectParam, offset: Rational) -> BridgeEffectValue {
        match &param.value {
            EffectValue::Float(property) => {
                BridgeEffectValue::Float(BridgeScalar::read_at(property, offset))
            }
            EffectValue::Point(x, y) => BridgeEffectValue::Point(BridgePoint {
                x: BridgeScalar::read_at(x, offset),
                y: BridgeScalar::read_at(y, offset),
            }),
            EffectValue::Colour(channels) => BridgeEffectValue::Colour(BridgeColour {
                r: BridgeScalar::read_at(&channels[0], offset),
                g: BridgeScalar::read_at(&channels[1], offset),
                b: BridgeScalar::read_at(&channels[2], offset),
                a: BridgeScalar::read_at(&channels[3], offset),
            }),
            EffectValue::Bool(value) => BridgeEffectValue::Bool(*value),
            EffectValue::Choice(index) => BridgeEffectValue::Choice(*index),
            EffectValue::Seed(seed) => effect_seed::read(param, *seed, offset),
            EffectValue::File(file) => BridgeEffectValue::File(BridgeFileParam {
                paths: file.paths.clone(),
                index: BridgeScalar::read_at(&file.index, offset),
            }),
            EffectValue::Layer(layer) => BridgeEffectValue::Layer(*layer),
            EffectValue::Clip(clip) => BridgeEffectValue::Clip(*clip),
            EffectValue::MaskPath(mask) => BridgeEffectValue::MaskPath(*mask),
            EffectValue::Curve(points) => {
                BridgeEffectValue::Curve(points.iter().map(|xy| xy.to_vec()).collect())
            }
            EffectValue::Shape(points) => {
                BridgeEffectValue::Shape(points.iter().map(|xy| xy.to_vec()).collect())
            }
            EffectValue::Text(name) => BridgeEffectValue::Text(name.clone()),
            EffectValue::Gradient(ramp) => BridgeEffectValue::Gradient {
                start: ramp.start,
                end: ramp.end,
                midpoints: ramp.midpoints.to_vec(),
                stops: ramp
                    .stops
                    .iter()
                    .map(|s| crate::api::shape::BridgeGradientStop {
                        position: BridgeScalar::read_at(&s.position, offset),
                        colour: crate::shape_paint::read(&s.colour, offset),
                        opacity: BridgeScalar::read_at(&s.opacity, offset),
                        midpoint: s.midpoint,
                    })
                    .collect(),
            },
        }
    }

    /// Overwrite `target` with this value, held inside `bounds`.
    ///
    /// A parameter's *kind* is declared by the effect's schema and is not the
    /// panel's to change, so a mismatched pair is refused rather than replacing
    /// the value: writing a number to a colour would leave an instance the
    /// effect's own resolver cannot read, and it would be undoable but not
    /// obviously wrong on screen.
    ///
    /// `bounds` is the parameter's declared hard range ([`hard_bounds`]), and it
    /// is applied here rather than trusted to the caller — see [`clamp_animation`].
    #[frb(ignore)]
    fn write_at(
        self,
        param: &mut EffectParam,
        offset: Rational,
        bounds: (Option<f64>, Option<f64>),
    ) -> Result<(), BridgeError> {
        match (self, &mut param.value) {
            (BridgeEffectValue::Float(scalar), EffectValue::Float(property)) => {
                let animation = clamp_animation(scalar.animation_at(offset)?, bounds);
                scalar.put(property, animation, offset);
                Ok(())
            }
            (BridgeEffectValue::Point(point), EffectValue::Point(x, y)) => {
                let (ax, ay) = (point.x.animation_at(offset)?, point.y.animation_at(offset)?);
                point.x.put(x, clamp_animation(ax, bounds), offset);
                point.y.put(y, clamp_animation(ay, bounds), offset);
                Ok(())
            }
            (BridgeEffectValue::Colour(colour), EffectValue::Colour(channels)) => {
                let animations = [
                    colour.r.animation_at(offset)?,
                    colour.g.animation_at(offset)?,
                    colour.b.animation_at(offset)?,
                    colour.a.animation_at(offset)?,
                ];
                let scalars = [&colour.r, &colour.g, &colour.b, &colour.a];
                for ((property, animation), scalar) in
                    channels.iter_mut().zip(animations).zip(scalars)
                {
                    scalar.put(property, clamp_animation(animation, bounds), offset);
                }
                Ok(())
            }
            (BridgeEffectValue::Bool(value), EffectValue::Bool(target)) => {
                *target = value;
                Ok(())
            }
            (BridgeEffectValue::Choice(index), EffectValue::Choice(target)) => {
                *target = index;
                Ok(())
            }
            (BridgeEffectValue::Seed(seed), _) => effect_seed::write(param, seed, offset),
            (BridgeEffectValue::File(file), EffectValue::File(target)) => {
                let animation = file.index.animation_at(offset)?;
                *target = FileParam {
                    paths: file.paths,
                    index: Property {
                        animation,
                        // The index's own forward-compatibility fields survive a
                        // path change, as they do for every other property here.
                        extra: std::mem::take(&mut target.index.extra),
                    },
                    extra: std::mem::take(&mut target.extra),
                };
                Ok(())
            }
            (BridgeEffectValue::Layer(layer), EffectValue::Layer(target)) => {
                *target = layer;
                Ok(())
            }
            (BridgeEffectValue::Clip(clip), EffectValue::Clip(target)) => {
                *target = clip;
                Ok(())
            }
            (BridgeEffectValue::MaskPath(mask), EffectValue::MaskPath(target)) => {
                *target = mask;
                Ok(())
            }
            (BridgeEffectValue::Curve(points), EffectValue::Curve(target)) => {
                // A pair that is not a pair is dropped rather than refused:
                // the value is straightened on read anyway, and a row short
                // of a coordinate is a malformed message, not a kind
                // mismatch.
                *target = points
                    .iter()
                    .filter(|xy| xy.len() >= 2)
                    .map(|xy| [xy[0], xy[1]])
                    .collect();
                Ok(())
            }
            (BridgeEffectValue::Text(name), EffectValue::Text(target)) => {
                *target = name;
                Ok(())
            }
            // As a curve's: a pair short of a coordinate is dropped.
            (BridgeEffectValue::Shape(points), EffectValue::Shape(target)) => {
                *target = points
                    .iter()
                    .filter(|xy| xy.len() >= 2)
                    .map(|xy| [xy[0], xy[1]])
                    .collect();
                Ok(())
            }
            // As a shape gradient's stops, held to its cap and its ranges.
            (
                BridgeEffectValue::Gradient {
                    start,
                    end,
                    midpoints,
                    stops,
                },
                EffectValue::Gradient(target),
            ) => {
                use crate::api::layer::clamped_property;
                let written = stops
                    .iter()
                    .take(lumit_core::shape::MAX_GRADIENT_STOPS)
                    .map(|s| {
                        Ok(lumit_core::shape::GradientStop {
                            position: clamped_property(&s.position, offset, 0.0, 100.0)?,
                            colour: crate::shape_paint::write(&s.colour, offset)?,
                            opacity: clamped_property(&s.opacity, offset, 0.0, 100.0)?,
                            midpoint: lumit_core::shape::gradient::held_middle(s.midpoint),
                        })
                    })
                    .collect::<Result<_, BridgeError>>()?;
                let held = |at: f64, rest: f64| {
                    if at.is_finite() {
                        at.clamp(0.0, 100.0)
                    } else {
                        rest
                    }
                };
                *target = lumit_core::fx::colour_stops::ColourRamp {
                    start: held(start, 0.0),
                    end: held(end, 100.0),
                    midpoints: crate::shape_item::write_middles(&midpoints),
                    stops: crate::expr_notes::keep(&target.stops, written),
                };
                Ok(())
            }
            _ => Err(BridgeError::ParamKindMismatch),
        }
    }
}

/// The two numbers a parameter's stored value may never leave, or `None` either
/// side where it is unbounded there (docs/08 §1.2).
///
/// **A slider's travel is not a bound.** Typing past it is allowed, and that is
/// the whole difference between a soft range and a hard one — so only the `hard`
/// pair, a closed [`ParamKind::Slider`]'s range (which is both its travel and
/// its bound) and a colour's per-channel range answer here. Every other
/// kind is unbounded by declaration, an `Angle` deliberately so: it winds
/// through full turns rather than stopping at 360.
///
/// [`ParamKind::Slider`]: lumit_core::fx::schema::ParamKind::Slider
#[frb(ignore)]
fn hard_bounds(kind: &lumit_core::fx::schema::ParamKind) -> (Option<f64>, Option<f64>) {
    use lumit_core::fx::schema::ParamKind;
    match *kind {
        ParamKind::Float { hard, .. } => hard,
        ParamKind::Int { hard, .. } => (hard.0.map(|v| v as f64), hard.1.map(|v| v as f64)),
        // A closed range and a colour's channel range are hard by definition.
        ParamKind::Slider { range, .. } | ParamKind::Colour { range, .. } => {
            (Some(range.0), Some(range.1))
        }
        _ => (None, None),
    }
}

/// `animation` with every value it can take pulled inside `bounds`.
///
/// **Clamping an animation means clamping its keys**, not only the number the
/// playhead happens to be over — the same rule the mask scalars' own
/// `clamped_property` follows. A radius keyed to −40 three seconds away is just
/// as far out of range as one set to −40 now, and it would arrive the moment the
/// playhead did.
///
/// An expression cannot be clamped here at all: it is a string until it runs, so
/// it passes through and the resolve step's own reads keep their clamps. A pair
/// that is not a range — either end NaN, or a low above its high — is left alone
/// rather than trusted, because `f64::clamp` panics on both and an engine crate
/// does not panic (docs/14 §4).
#[frb(ignore)]
fn clamp_animation(animation: Animation, bounds: (Option<f64>, Option<f64>)) -> Animation {
    let lo = bounds.0.unwrap_or(f64::NEG_INFINITY);
    let hi = bounds.1.unwrap_or(f64::INFINITY);
    if !(lo <= hi) || (lo.is_infinite() && hi.is_infinite()) {
        return animation;
    }
    match animation {
        Animation::Static(value) => Animation::Static(value.clamp(lo, hi)),
        Animation::Keyframed(keys) => Animation::Keyframed(
            keys.into_iter()
                .map(|key| Keyframe {
                    value: key.value.clamp(lo, hi),
                    ..key
                })
                .collect(),
        ),
        expression => expression,
    }
}

/// One effect in a layer's stack, as the Effect controls panel holds it.
///
/// A **detached copy**, not a live handle: reading the stack clones it out of the
/// document, and [`Self::set_value`] edits that clone without committing
/// anything. That is what makes a drag cheap — Dart stages a value, shows it
/// through a staged `LayerReference::set_effects`, and touches the
/// document, the undo history and the disk exactly once, on release, through
/// `LayerReference::set_effects` (docs/17 ABI v11/v12; GUIDE "Staging versus
/// committing").
#[frb(opaque)]
pub struct BridgeEffectInstance {
    // `pub(crate)` because the Roto brush's stroke accessors live in
    // `api::roto`, next to the rest of that effect's surface, and stage on the
    // same copy every other row stages on.
    pub(crate) effect: EffectInstance,
    /// Where the owning layer's own zero sits on the composition's clock, so a
    /// handle read out of a layer still knows how to speak comp time about its
    /// keyframes. Carried rather than looked up: the handle is a
    /// snapshot, and the layer it came from is the only place this is known.
    offset: Rational,
    /// The derived rows [`fill_derived`] put on this copy that the **document
    /// does not hold** — offered, not yet adopted (docs/impl/custom-shader.md
    /// §1.5). The handle is the only place the difference survives: once the
    /// row is on `effect.params` it looks like every other row, and
    /// [`Self::parameter_sync`] has to say which ones the user has not said
    /// yes to yet, while [`Self::get_effects`] has to leave them out of the
    /// commit. A row leaves this list when the user writes to it or presses
    /// Sync.
    offered: Vec<String>,
    /// Whether the layer it came from has a picture of its own, which an LFX
    /// effect's `@enabled_if(input)` rows read.
    picture: bool,
}

/// What the Sync and Remove affordances would do to one instance
/// (docs/impl/custom-shader.md §1.5, docs/impl/effect-registry.md §4), read
/// before either is pressed so the row can name its counts and the removal
/// can say what it will break.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BridgeParamSync {
    /// Rows the instance's own state derives that the document does not
    /// carry, in derived order: what [`BridgeEffectInstance::sync_parameters`]
    /// adds.
    pub adds: Vec<String>,
    /// Rows the document carries that neither the declaration nor the
    /// derivation names any more, in stored order: what
    /// [`BridgeEffectInstance::remove_unused_parameters`] removes.
    pub removes: Vec<BridgeUnusedParam>,
}

/// One stored row nothing declares any more, and what removing it would cost.
///
/// Rule 1 (registry §4): nothing is removed behind the user's back, and the
/// action that does remove it says what it will break first. What it can
/// break is what the row itself holds: keyframes and an expression. An
/// expression **elsewhere** that reads this id by name is not walked — that
/// is a whole-document search for a sentence, and the expression degrades to
/// its own missing-name rule rather than to a crash.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeUnusedParam {
    pub id: String,
    /// Whether any of its channels carries keyframes.
    pub keyframed: bool,
    /// Whether any of its channels is driven by an expression.
    pub expression: bool,
}

/// One parameter's current value, as [`BridgeEffectInstance::get_info`]
/// carries it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeParamValue {
    pub id: String,
    pub value: BridgeEffectValue,
}

/// Everything a panel draws for one effect instance, in one crossing:
/// its id, match name, bypass state, and every parameter's current value. The
/// instance is an opaque handle, so `id()`/`name()`/`get_value()` each cross
/// the bridge — a card that read them one at a time cost a call per field per
/// parameter per rebuild.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeEffectInstanceInfo {
    pub id: Uuid,
    pub name: String,
    /// The user's own name for the instance, or `None` to show the
    /// effect's label. `name` stays the `match_name` either way — it is the
    /// schema key, not a display string.
    pub custom_name: Option<String>,
    pub part_of: Option<Uuid>,
    pub enabled: bool,
    /// Whether this instance is **sound** rather than picture: a built-in in
    /// the Audio category, or a hosted audio plugin.
    ///
    /// Answered here so a panel holding an instance never has to read its match
    /// name to find out. The name's `clap:`/`vst3:` prefix says where a plugin
    /// came from, which is not the same question, and it has nothing to say
    /// about an effect Lumit wrote itself.
    pub audio: bool,
    pub values: Vec<BridgeParamValue>,
    /// The stems of the vector pairs this instance has chained, sorted.
    /// Empty is "every pair unlinked", which is what every older project means.
    ///
    /// In the read model rather than asked per pair, for the reason every other
    /// field here is: a chain glyph is drawn per point row per rebuild, and a
    /// call apiece is exactly the hover-hot traffic the budget test forbids.
    pub linked_pairs: Vec<String>,
    /// Why this instance is not doing its own work, or what it lost when it was
    /// converted (docs/12 §1, §2.3): one of [`BADGE_REASONS`], or `None`.
    ///
    /// A **key**, not a sentence: the panel draws the calm badge in the user's
    /// own language. The plugin failed, is switched off or is not installed, or
    /// this build has never heard of the effect. The last two are the
    /// placeholder docs/12 §1 requires: the instance is kept, values and all,
    /// so saving cannot lose it.
    pub badge_reason: Option<String>,
    /// The engine's or the plugin's own words about the failure, where there
    /// are any — shown beneath the badge, verbatim and untranslated, because it
    /// is somebody else's sentence about somebody else's code.
    pub badge_detail: Option<String>,
    /// The rows **this instance** has beyond its effect's schema
    /// (docs/impl/custom-shader.md §1.5) — the Custom shader's own uniforms,
    /// read off the source it holds, and empty for every other effect.
    ///
    /// Here rather than asked for per card, and for the reason every other
    /// field of this struct is: the panel draws its rows on every rebuild, and
    /// a call apiece is exactly the traffic `bridge_call_budget_test` forbids.
    /// The declared half stays memoised Dart-side under the match name
    /// ([`list_parameters`]); this is the half that cannot be, because it is a
    /// fact about the instance. The two concatenated are what
    /// [`BridgeEffectInstance::list_parameters`] answers in one piece.
    pub derived_params: Vec<BridgeParamInfo>,
    /// The rows this instance is not showing right now, by id: a plugin's
    /// own hidden controls, as it last answered an edit (docs/12 §2.2). Empty
    /// for every built-in. Here for the same reason as the rest: the panel
    /// draws on every rebuild and may not call.
    pub hidden_rows: Vec<String>,
    /// The rows a plugin has greyed, by id. Drawn, and not editable.
    pub disabled_rows: Vec<String>,
    pub hide_disabled_rows: bool,
    /// The choice rows whose list a plugin has replaced, with the list to
    /// draw in place of the schema's.
    pub row_options: Vec<BridgeRowOptions>,
    /// The rows drawn under another name right now, with that name.
    pub row_labels: Vec<BridgeRowLabel>,
    /// The node graph this instance applies (docs/impl/node-graph-comp.md
    /// §4.4), and `None` for every other effect.
    ///
    /// Beside [`Self::derived_params`] because it is the same class of fact: the
    /// card draws the graph's name in its heading on every rebuild, and asking
    /// the instance for its binding per card is the call in a build the budget
    /// test forbids.
    pub node_graph_comp: Option<Uuid>,
}

/// Every value [`BridgeEffectInstanceInfo::badge_reason`] can take.
///
/// A closed list, spelled once, so the frontend's table of sentences can be
/// held against it — `test/l10n/engine_labels_test.dart` reads this very
/// declaration and fails if a reason has no translation, exactly as it does for
/// the import report's reasons and the colour config's refusals.
pub const BADGE_REASONS: &[&str] = &[
    "plugin_failed",
    "audio_plugin_failed",
    "plugin_disabled",
    "plugin_missing",
    "unknown_effect",
    "shader_failed",
    "addon_missing",
    "lfx_missing",
    "lfx_struck_off",
    "too_long",
    "classic_lost",
    "file_unusable",
];

/// What became of the shader one Custom shader instance holds
/// (docs/impl/custom-shader.md §2.2).
///
/// # In plain terms
///
/// Somebody typed a program. Either it works, or the compiler has something to
/// say about it — and the words are the compiler's own, untranslated, because it
/// is somebody else's sentence about somebody else's code. The line
/// numbers in it have been moved back onto the text the user is looking at, so
/// "line 3" means the third line they typed rather than the third line of the
/// wrapper Lumit put around it.
///
/// A shader that is merely *unfinished* is not a failure: `error` is `None` for
/// an instance with no source, which renders as a passthrough and wears no badge.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderStatus {
    /// The refusal or the compiler's message, or `None` when the shader draws.
    pub error: Option<String>,
    /// One calm sentence per annotation that would not parse. A typo in a doc
    /// comment costs that row and not the other eight (§2.2), so these are
    /// notes beside working rows rather than an error instead of them.
    pub notes: Vec<String>,
}

// --- The inner shader graph (docs/impl/custom-shader.md §4, CS4) ------------

/// What a wire in the inner graph carries, for the canvas to colour sockets
/// by. Widths one to three are numbers, a vec4 is a colour, and a picture is
/// the identity of a texture only the Sample box can read. No colour crosses
/// the bridge; the frontend maps type to theme token, exactly as the layer
/// graph's `BridgePortType` does.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeShaderTy {
    F32,
    Vec2,
    Vec3,
    Vec4,
    Picture,
}

#[frb(ignore)]
fn bridge_shader_ty(ty: lumit_core::fx::shader::graph::GraphTy) -> BridgeShaderTy {
    use lumit_core::fx::shader::graph::GraphTy;
    match ty {
        GraphTy::F32 => BridgeShaderTy::F32,
        GraphTy::Vec2 => BridgeShaderTy::Vec2,
        GraphTy::Vec3 => BridgeShaderTy::Vec3,
        GraphTy::Vec4 => BridgeShaderTy::Vec4,
        GraphTy::Picture => BridgeShaderTy::Picture,
    }
}

/// One port as the inner canvas draws it: its name (an id the frontend
/// translates — the engine sends no English here) and its nominal type.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderPort {
    pub id: String,
    pub ty: BridgeShaderTy,
}

/// One box of the inner graph, resolved for drawing. `label` is the user's own
/// name for the box, shown as-is and never translated, and a Parameter box
/// always has one; the frontend names every box from `kind` beside it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderGraphNode {
    pub id: u32,
    pub kind: String,
    pub label: Option<String>,
    pub inputs: Vec<BridgeShaderPort>,
    pub outputs: Vec<BridgeShaderPort>,
}

/// A stored inner graph as the canvas draws it, plus why it will not compile
/// when it will not. The canvas draws a broken graph exactly as it draws a
/// working one, since being broken is a state to work in and the badge is the
/// messenger (§2.2), so the boxes and the fault travel together.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderGraphView {
    pub nodes: Vec<BridgeShaderGraphNode>,
    pub error: Option<BridgeShaderGraphError>,
}

/// One entry of the inner graph's add-search: a kind the frontend translates,
/// filed under its family.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeShaderNodeKind {
    pub kind: String,
    pub category: String,
}

/// The v1 node vocabulary (custom-shader.md §4.3), in listing order. Static:
/// asked once and memoised Dart-side like every other catalogue.
#[frb(sync)]
pub fn list_shader_nodes() -> Vec<BridgeShaderNodeKind> {
    lumit_core::fx::shader::graph::NODE_SPECS
        .iter()
        .map(|spec| BridgeShaderNodeKind {
            kind: spec.kind.to_owned(),
            category: spec.category.to_owned(),
        })
        .collect()
}

/// Resolve one graph document for drawing: every box's ports and types, and
/// whether the whole thing compiles.
///
/// A pure question — nothing is staged and no document moves — which is also
/// how the canvas refuses a drop: build the candidate graph, ask, and decline
/// visually when the answer names a mismatch or a cycle. The engine stays the
/// single validator; the panel never learns the type rules (display and
/// forward, decide in Rust). Called on gestures and reloads, never in a
/// rebuild.
#[frb(sync)]
pub fn shader_graph_view(graph: String) -> BridgeShaderGraphView {
    use lumit_core::fx::shader::graph::{ports_of, ShaderGraph};
    let parsed: Result<ShaderGraph, _> = serde_json::from_str(&graph);
    let Ok(g) = parsed else {
        return BridgeShaderGraphView {
            nodes: Vec::new(),
            error: Some(BridgeShaderFault::Unreadable.into()),
        };
    };
    let error = lumit_core::fx::shader::compile::compile(&g)
        .err()
        .map(Into::into);
    let nodes = g
        .nodes
        .iter()
        .map(|node| {
            let (inputs, outputs) = ports_of(node);
            let port = |(id, ty): &(&'static str, lumit_core::fx::shader::graph::GraphTy)| {
                BridgeShaderPort {
                    id: (*id).to_owned(),
                    ty: bridge_shader_ty(*ty),
                }
            };
            BridgeShaderGraphNode {
                id: node.id,
                kind: node.kind.clone(),
                label: node
                    .settings
                    .get("label")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        (node.kind == "param").then(|| {
                            let id = node.settings.get("id").and_then(|v| v.as_str());
                            id.unwrap_or("?").to_owned()
                        })
                    }),
                inputs: inputs.iter().map(port).collect(),
                outputs: outputs.iter().map(port).collect(),
            }
        })
        .collect();
    BridgeShaderGraphView { nodes, error }
}

/// Why this instance's shader will not draw, in the compiler's own words, or
/// `None` when it will (docs/impl/custom-shader.md §2.1, §2.2).
///
/// Two failures, and the seam reports them as one sentence because the person
/// reading it is looking at one text box:
///
/// - a **refusal** — the source binds its own group, shadows a host name,
///   declares no `shade`, or declares a parameter the grammar cannot carry.
///   Read straight off the §1.4 line reader, so it answers on a machine with no
///   graphics card.
/// - a **compile error** — naga's own message about the assembled module, with
///   its line numbers moved back onto the user's own text, which is the only
///   numbering the person typing has.
///
/// A fresh instance with no source is **not** a failure: an effect the user has
/// not filled in yet is a passthrough, not a fault, and it wears no
/// badge.
#[frb(ignore)]
fn shader_error(effect: &EffectInstance) -> Option<String> {
    use lumit_core::fx::effects::custom_shader as cs;
    // The graph is master when it is there (§4.1, CS4): the sentence the badge
    // wears is about what will actually render, which is the graph's compile —
    // never the cached text beside it.
    let source: &str = match cs::graph_of(effect) {
        Some(graph) => match lumit_core::fx::shader::compile::source_for(graph) {
            Ok(text) => text,
            Err(why) => return Some(why.to_owned()),
        },
        None => cs::source_of(effect)?,
    };
    if source.trim().is_empty() {
        return None;
    }
    let program = match lumit_core::fx::shader::program_for(source) {
        Ok(program) => program,
        Err(refusal) => return Some(refusal.to_string()),
    };
    validated(program).clone()
}

/// Whether an assembled module compiles, answered once per distinct source.
///
/// The read model rebuilds on every document change and asks this per Custom
/// shader instance; a naga parse and validation is milliseconds, which is a
/// frame's whole budget, so a stack of two instances sharing a source would pay
/// it twice per refresh for an answer that cannot have moved. Keyed by the
/// source hash, exactly as the pipeline cache is (§3.1).
///
/// ponytail: never evicts, one small entry per distinct source this session —
/// the same ceiling `program_for`'s own parse cache carries, and it is bounded
/// by the same thing (how many shaders one sitting types). Bound the two
/// together if a heap profile ever names either.
#[frb(ignore)]
fn validated(program: &lumit_core::fx::shader::ShaderProgram) -> &'static Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static SEEN: OnceLock<Mutex<HashMap<u64, &'static Option<String>>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = seen.lock() {
        if let Some(hit) = map.get(&program.source_hash) {
            return hit;
        }
    }
    let answer: &'static Option<String> = Box::leak(Box::new(
        lumit_gpu::fx::custom_shader::validate(&program.assembled)
            .err()
            .map(|message| program.remap_error(&message)),
    ));
    if let Ok(mut map) = seen.lock() {
        map.insert(program.source_hash, answer);
    }
    answer
}

/// Give a **staged or displayed** copy of an instance the derived rows its own
/// source declares (docs/impl/custom-shader.md §1.5), at their defaults.
///
/// The sibling of `backfill_builtin_params`, and deliberately not part of it:
/// that one is also the project reader's forward migration, and a derived row
/// written into the document at load would be the parameter set changing with
/// nobody's edit behind it — the one thing §1.5 forbids. Here it reaches only
/// the two copies the bridge makes: the clone `read_instance_info` reads, so a
/// derived row draws its value rather than a dash, and the staged copy a handle
/// holds, so `set_value` can write one. The commit road
/// ([`BridgeEffectInstance::get_effects`]) leaves a filled row behind unless
/// the user wrote to it or pressed Sync, which is what makes adopting a row
/// the user's act rather than the panel's.
///
/// Answers the ids it added, in derived order, so a handle can remember which
/// of its rows are offered rather than stored.
#[frb(ignore)]
fn fill_derived(effect: &mut EffectInstance) -> Vec<String> {
    let Some(def) = lumit_core::fx::builtins::def(effect.effect.match_name.as_str()) else {
        return Vec::new();
    };
    let mut added = Vec::new();
    // The ids the instance holds, once: a Mesh warp's grid derives thousands
    // of rows, and asking the list for each one was millions of comparisons
    // on every read of the model.
    let held: std::collections::HashMap<String, usize> = effect
        .params
        .iter()
        .enumerate()
        .map(|(at, p)| (p.id.clone(), at))
        .collect();
    // `derived` answers `&'static [ParamSchema]` — a session-lived parse cache,
    // not a borrow of the instance — so the read is over before the write.
    for param in def.derived(effect) {
        let Some(value) = lumit_core::fx::builtins::default_param_value(&param.kind) else {
            continue; // a button has nothing to fill
        };
        match held.get(param.id).map(|at| &mut effect.params[*at].value) {
            Some(kept) if std::mem::discriminant(kept) != std::mem::discriminant(&value) => {
                *kept = value;
            }
            Some(_) => {}
            None => {
                effect.params.push(EffectParam::new(param.id, value));
                added.push(param.id.to_owned());
            }
        }
    }
    added
}

/// The rows an instance's own source declares, as the panel reads them.
#[frb(ignore)]
fn derived_params_of(effect: &EffectInstance) -> Vec<BridgeParamInfo> {
    lumit_core::fx::builtins::def(effect.effect.match_name.as_str())
        .map(|def| {
            def.derived(effect)
                .iter()
                .map(bridge_derived_param)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether any channel of a stored value carries keyframes, and whether any
/// is driven by an expression — the two things removing the row would take
/// with it.
#[frb(ignore)]
fn animation_of(param: &EffectParam) -> (bool, bool) {
    use lumit_core::anim::Animation;
    use lumit_core::model::EffectValue;
    let channels: Vec<&lumit_core::anim::Property> = match &param.value {
        EffectValue::Float(p) => vec![p],
        EffectValue::Point(x, y) => vec![x, y],
        EffectValue::Colour(c) => c.iter().collect(),
        _ => param.keyed_seed().into_iter().collect(),
    };
    let keyframed = channels.iter().any(|p| p.is_animated());
    let expression = channels
        .iter()
        .any(|p| matches!(p.animation, Animation::Expression(_)));
    (keyframed, expression)
}

/// `effect` with a **Node graph** instance's Inputs copy brought up to the
/// graph it names (docs/impl/node-graph-comp.md §1.5).
///
/// Offered, never adopted: the refresh reaches only the copies the bridge hands
/// out, so a row added inside the graph appears the next time the stack is read
/// and lands in the document with the user's next edit. Borrowed rather than
/// cloned for every other effect, this being on the comp read model's path.
#[frb(ignore)]
pub(crate) fn with_live_inputs<'a>(
    effect: &'a EffectInstance,
    doc: &lumit_core::model::Document,
) -> std::borrow::Cow<'a, EffectInstance> {
    let mut refreshed = std::borrow::Cow::Borrowed(effect);
    if lumit_core::fx::effects::node_graph::comp_of(effect).is_some() {
        lumit_core::fx::effects::node_graph::refresh(refreshed.to_mut(), doc);
    }
    refreshed
}

/// Build one instance's [`BridgeEffectInstanceInfo`] — the shared body of
/// [`BridgeEffectInstance::get_info`] and the comp read model.
#[frb(ignore)]
pub(crate) fn read_instance_info(
    effect: &EffectInstance,
    offset: Rational,
    picture: bool,
) -> BridgeEffectInstanceInfo {
    // Report every parameter the schema declares, not only the ones this
    // instance happens to carry — the same filling [`BridgeEffectInstance::new`]
    // does, for the other way in: the comp read model hands raw
    // `EffectInstance`s straight here without a handle. Without it a parameter
    // added after the instance was saved draws a blank row.
    //
    // Filled on a clone, because reading may not edit the document. The value
    // lands for real when the user changes it, through the staged copy.
    let mut filled = effect.clone();
    lumit_core::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut filled));
    fill_derived(&mut filled);
    let effect = &filled;
    let (badge_reason, badge_detail) = badge::badge_of(effect);
    // What the instance's plugin has done to its own rows, or nothing for a
    // built-in. `picture`: the layer it is on has a picture of its own (not an
    // adjustment), which an LFX effect's `@enabled_if` rows read.
    let def = lumit_core::fx::builtins::def(effect.effect.match_name.as_str());
    let rows = def
        .map(|def| def.row_state_on(effect, picture))
        .unwrap_or_default();
    let owned = |ids: Vec<&'static str>| ids.into_iter().map(str::to_owned).collect();
    BridgeEffectInstanceInfo {
        id: effect.id,
        name: effect.effect.match_name.clone(),
        custom_name: effect.custom_name.clone(),
        part_of: lumit_core::fx::effects::particulate::systems::part_of(effect),
        enabled: effect.enabled,
        audio: is_audio_effect(&effect.effect.match_name),
        values: effect
            .params
            .iter()
            .map(|p| BridgeParamValue {
                id: p.id.to_string(),
                value: BridgeEffectValue::read_at(p, offset),
            })
            .collect(),
        linked_pairs: effect.linked_pairs.clone(),
        badge_reason,
        badge_detail,
        derived_params: derived_params_of(effect),
        hidden_rows: owned(rows.hidden),
        disabled_rows: owned(rows.disabled),
        hide_disabled_rows: def.is_some_and(|def| def.hides_disabled_rows(effect)),
        row_options: rows
            .options
            .into_iter()
            .map(|(id, options)| BridgeRowOptions {
                id: id.to_owned(),
                options,
            })
            .collect(),
        row_labels: rows
            .labels
            .into_iter()
            .map(|(id, label)| BridgeRowLabel {
                id: id.to_owned(),
                label: label.to_owned(),
            })
            .collect(),
        node_graph_comp: lumit_core::fx::effects::node_graph::comp_of(effect),
    }
}

/// One choice row's list, as its plugin has it now.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRowOptions {
    pub id: String,
    pub options: Vec<String>,
}

/// A row drawn under another name (`RowState::labels`): Type fill's rows
/// when its Direction is Columns.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeRowLabel {
    pub id: String,
    pub label: String,
}

impl BridgeEffectInstance {
    /// Rust-side only (`frb(ignore)`): a handle is made *from a layer*, which is
    /// where the keyframe offset comes from. It was exposed to Dart and
    /// never called from there — an instance can only be got from the layer
    /// that owns it — and a Dart constructor with no layer would have no
    /// honest offset to take.
    #[frb(ignore)]
    pub fn new(effect: EffectInstance, offset: Rational) -> BridgeEffectInstance {
        // Give the staged copy every parameter its schema declares before the
        // frontend touches it. `instantiate` copies the schema at the
        // moment an effect is created and nothing has ever brought an older
        // instance up to a schema that grew afterwards, so a parameter added
        // later read as absent and refused writes — the row drew blank and the
        // control was dead. Filling here rather than in each accessor is what
        // makes that true for `get_info`, `get_value`, `get_parameters` and
        // `set_value` alike, since all four read this one field.
        //
        // This is a staged copy: `LayerReference::set_effects` is what commits,
        // so a filled parameter reaches the document only alongside an edit the
        // user actually made. An effect with no built-in schema (OFX, a
        // placeholder) is left exactly as it is.
        let mut effect = effect;
        lumit_core::fx::builtins::backfill_builtin_params(std::slice::from_mut(&mut effect));
        // And the rows this instance's *own* source declares (§1.5), so a
        // derived control is as live as a declared one: `get_value` answers it,
        // `set_value` writes it, and the commit is the ordinary one.
        let offered = fill_derived(&mut effect);
        BridgeEffectInstance {
            effect,
            offset,
            offered,
            picture: false,
        }
    }

    /// This handle, read off a layer that has a picture of its own when
    /// `picture` is set.
    #[frb(ignore)]
    pub(crate) fn on_picture(mut self, picture: bool) -> Self {
        self.picture = picture;
        self
    }

    /// One read for everything a card draws — see [`BridgeEffectInstanceInfo`].
    #[frb(sync)]
    pub fn get_info(&self) -> BridgeEffectInstanceInfo {
        read_instance_info(&self.effect, self.offset, self.picture)
    }

    /// This instance's own id — what the stack ops on
    /// [`crate::api::layer::LayerReference`] address it by.
    #[frb(sync)]
    pub fn id(&self) -> Uuid {
        self.effect.id
    }

    #[frb(sync)]
    pub fn name(&self) -> String {
        self.effect.effect.match_name.clone()
    }

    /// False when the effect is individually bypassed (docs/08 §1.5) — the state
    /// of the checkbox in its title bar.
    #[frb(sync)]
    pub fn enabled(&self) -> bool {
        self.effect.enabled
    }

    /// Stage the user's own name for this instance — an empty or
    /// whitespace name clears it back to the effect's label. Staging only, like
    /// `set_value`: `LayerReference::set_effects` is the commit.
    #[frb(sync)]
    pub fn set_custom_name(&mut self, name: String) {
        let trimmed = name.trim();
        self.effect.custom_name = (!trimmed.is_empty()).then(|| trimmed.to_string());
    }

    /// Bypass or enable this instance on the **staged** copy, like
    /// `set_custom_name`. The commit is `LayerReference::set_graph` for a
    /// driver node, whose `B` badge this is; a stack effect has its own
    /// committing op (`LayerReference::set_effect_enabled`) and does not need
    /// this.
    #[frb(sync)]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.effect.enabled = enabled;
    }

    /// Whether the vector pair keyed by `stem` is chained. A stem this
    /// effect has no pair for is unlinked, never an error.
    #[frb(sync)]
    pub fn pair_linked(&self, stem: String) -> bool {
        self.effect.pair_linked(&stem)
    }

    /// Chain or unchain the vector pair keyed by `stem`, on the **staged**
    /// copy — `LayerReference::set_effects` is the commit, exactly as
    /// `set_custom_name` and `set_value` are, so a toggle is one op and one
    /// undo step like every other effect-stack edit.
    ///
    /// Answers whether anything moved, so a caller can skip a commit that
    /// would undo to itself. The proportional drag a chained pair takes is
    /// deliberately **not** here: it is UI-time arithmetic while a gesture is
    /// live, and the document's business is only which pairs are tied.
    #[frb(sync)]
    pub fn set_pair_linked(&mut self, stem: String, linked: bool) -> bool {
        self.effect.set_pair_linked(&stem, linked)
    }

    /// Every row **this instance** draws, in order: the rows its effect
    /// declares, then the rows its own state derives (docs/impl/custom-shader.md
    /// §1.5, docs/impl/effect-registry.md §4).
    ///
    /// The owed half of [`list_parameters`], which is keyed by match name and so
    /// can only ever answer the first half. For every effect but the Custom
    /// shader the two lists are the same list; for a Custom shader the tail is
    /// the uniforms the source it holds declares, and nothing downstream can
    /// tell a derived row from a declared one — same widgets, same keyframes,
    /// same expressions.
    ///
    /// **Not the panel's per-rebuild road.** The panel reads the declared half
    /// from its Dart-side memo and the derived half off
    /// [`BridgeEffectInstanceInfo::derived_params`], which it already holds; this
    /// is the one-piece answer for a caller that has a handle and no read model.
    #[frb(sync)]
    pub fn list_parameters(&self) -> Vec<BridgeParamInfo> {
        let Some(def) = lumit_core::fx::builtins::def(self.effect.effect.match_name.as_str())
        else {
            return Vec::new();
        };
        bridge_params(def.schema().params)
            .into_iter()
            .chain(def.derived(&self.effect).iter().map(bridge_derived_param))
            .collect()
    }

    /// What Sync and Remove would do to this instance, as it stands on this
    /// handle (docs/impl/custom-shader.md §1.5): the derived rows the document
    /// has not adopted, and the stored rows nothing names any more.
    ///
    /// Read on the gesture that draws the affordance, never per rebuild. The
    /// answer is about the **document**, not this copy: a row
    /// [`fill_derived`] put here at construction is still `new` until
    /// [`Self::sync_parameters`] says otherwise, and a source staged by
    /// [`Self::set_shader_source`] on this same handle counts as the instance's
    /// state, so the editor can ask what Apply will leave behind.
    ///
    /// An effect this build does not know answers nothing either way: with no
    /// declaration to hold the stored rows against, none of them is unused.
    #[frb(sync)]
    pub fn parameter_sync(&self) -> BridgeParamSync {
        let Some(def) = lumit_core::fx::builtins::def(self.effect.effect.match_name.as_str())
        else {
            return BridgeParamSync::default();
        };
        let derived = def.derived(&self.effect);
        let declared = &def.schema().params;
        let names =
            |id: &str| declared.iter().any(|p| p.id == id) || derived.iter().any(|p| p.id == id);
        let stored = |id: &str| !self.offered.iter().any(|o| o == id);
        BridgeParamSync {
            adds: derived
                .iter()
                .filter(|p| lumit_core::fx::builtins::default_param_value(&p.kind).is_some())
                .filter(|p| {
                    !self
                        .effect
                        .params
                        .iter()
                        .any(|have| have.id == p.id && stored(&have.id))
                })
                .map(|p| p.id.to_owned())
                .collect(),
            removes: self
                .effect
                .params
                .iter()
                .filter(|p| stored(&p.id) && !names(&p.id))
                .map(|p| {
                    let (keyframed, expression) = animation_of(p);
                    BridgeUnusedParam {
                        id: p.id.clone(),
                        keyframed,
                        expression,
                    }
                })
                .collect(),
        }
    }

    /// **Sync parameters** (registry §4 rule 2): adopt every row this
    /// instance's state derives and the document lacks, at its default, on
    /// the **staged** copy. `LayerReference::set_effects` is the commit, so the
    /// adoption is one `SetLayerEffects` and one undo step, and it is the
    /// user's act: nothing here runs on a read or on a render.
    ///
    /// Answers the ids adopted, in derived order — what the affordance
    /// reports. Empty when there was nothing to adopt, so a caller can skip a
    /// commit that would undo to itself. Rows the document already holds are
    /// untouched: their values are the document's, not the source's defaults.
    #[frb(sync)]
    pub fn sync_parameters(&mut self) -> Vec<String> {
        let adopted = self.parameter_sync().adds;
        self.drop_stale_offers();
        fill_derived(&mut self.effect);
        self.offered.clear();
        adopted
    }

    /// Forget the offered rows the instance's current state no longer derives.
    ///
    /// A source staged on this handle can stop naming a uniform the fill put
    /// here for the source before it. That row is neither the document's nor
    /// the new source's, and it must not ride the commit as if the user had
    /// asked for it — which is a different thing from rule 1: a row the
    /// **document** holds is never touched here.
    #[frb(ignore)]
    fn drop_stale_offers(&mut self) {
        if self.offered.is_empty() {
            return;
        }
        let derived_now: Vec<String> =
            lumit_core::fx::builtins::def(self.effect.effect.match_name.as_str())
                .map(|def| {
                    def.derived(&self.effect)
                        .iter()
                        .map(|p| p.id.to_owned())
                        .collect()
                })
                .unwrap_or_default();
        let offered = std::mem::take(&mut self.offered);
        self.effect
            .params
            .retain(|p| !offered.contains(&p.id) || derived_now.contains(&p.id));
        self.offered = offered
            .into_iter()
            .filter(|id| derived_now.contains(id))
            .collect();
    }

    /// **Remove unused parameters** (registry §4 rule 1): take away every
    /// stored row that neither the declaration nor the derivation names, on
    /// the **staged** copy, keyframes and expression and all.
    /// `LayerReference::set_effects` is the commit — one op, one undo step,
    /// which is also the way back.
    ///
    /// Deliberate by construction: it is the only road that removes a row, it
    /// runs on nobody's read, and [`Self::parameter_sync`] says beforehand
    /// what each removal will break. Answers the ids removed, in stored order.
    #[frb(sync)]
    pub fn remove_unused_parameters(&mut self) -> Vec<String> {
        let unused: Vec<String> = self
            .parameter_sync()
            .removes
            .into_iter()
            .map(|p| p.id)
            .collect();
        self.effect.params.retain(|p| !unused.contains(&p.id));
        unused
    }

    /// The WGSL text this instance holds, or `None` when it holds none
    /// (docs/impl/custom-shader.md §1.2).
    ///
    /// The source is **instance state, not a parameter**: `Value` is `Copy` and
    /// hashed field by field, a kilobyte of text is neither, and two shader
    /// sources cannot be interpolated. So it does not ride
    /// [`BridgeEffectInstanceInfo::values`] with the numbers; it is read here,
    /// on the gesture that opens an editor, rather than per rebuild.
    #[frb(sync)]
    pub fn shader_source(&self) -> Option<String> {
        lumit_core::fx::effects::custom_shader::source_of(&self.effect).map(str::to_owned)
    }

    /// Where the text came from, when it was loaded from a file — remembered for
    /// reload and **never read at render**: a project must be one file that opens
    /// on another machine.
    #[frb(sync)]
    pub fn shader_origin(&self) -> Option<String> {
        self.effect
            .extra
            .get(lumit_core::fx::effects::custom_shader::EXTRA_KEY)?
            .get("origin")?
            .as_str()
            .map(str::to_owned)
    }

    /// Stage this instance's shader source on the **staged** copy, exactly as
    /// `set_custom_name` and `set_value` do: `LayerReference::set_effects` is the
    /// commit, so a shader edit is one `SetLayerEffects` and one undo step like
    /// every other effect-stack edit.
    ///
    /// `origin` is the file the text was read from, or `None` for text the user
    /// typed — which is the honest answer once they have typed it, since it no
    /// longer says what that file says. An empty `source` clears the block back
    /// to a fresh instance: a passthrough with no badge.
    ///
    /// The rows the new source declares are **offered**, not adopted: the
    /// document keeps the values it has, an id that has gone keeps its row and
    /// its expression, and an id that is new draws at its default until the user
    /// touches it (§1.5).
    #[frb(sync)]
    pub fn set_shader_source(&mut self, source: String, origin: Option<String>) {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        if source.trim().is_empty() {
            self.effect.extra.remove(EXTRA_KEY);
            return;
        }
        let mut block = serde_json::Map::new();
        // Written from the first commit and read by nothing yet (§5): the day
        // `glsl-in` is turned on, an older project says which language its text
        // is in rather than being guessed at.
        block.insert("language".to_owned(), json!("wgsl"));
        block.insert("source".to_owned(), json!(source));
        if let Some(path) = origin {
            block.insert("origin".to_owned(), json!(path));
        }
        // A field a newer Lumit wrote is kept. The graph is not: it draws in
        // place of the text, so the new text would never be seen.
        if let Some(serde_json::Value::Object(had)) = self.effect.extra.get(EXTRA_KEY) {
            for (key, value) in had.iter().filter(|(key, _)| *key != "graph") {
                block.entry(key.clone()).or_insert_with(|| value.clone());
            }
        }
        self.effect
            .extra
            .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
        self.drop_stale_offers();
    }

    /// Whether this instance's shader will draw, and why not when it will not
    /// (docs/impl/custom-shader.md §2.1, §2.2).
    ///
    /// The per-instance answer the badge wears and the editor anchors its
    /// message to. `error` is `None` for a shader that compiles **and** for an
    /// instance with no source at all, because an effect the user has not filled
    /// in yet is a passthrough rather than a failure.
    #[frb(sync)]
    pub fn shader_status(&self) -> BridgeShaderStatus {
        BridgeShaderStatus {
            error: shader_error(&self.effect),
            // `program_of` is graph-aware (§4.1), so the notes are about the
            // text that will actually render whichever view authored it.
            notes: lumit_core::fx::effects::custom_shader::program_of(&self.effect)
                .map(|program| program.notes.clone())
                .unwrap_or_default(),
        }
    }

    /// The stored inner graph, as its JSON text, or `None` for a hand-written
    /// (or empty) shader (docs/impl/custom-shader.md §4, CS4).
    ///
    /// Read on the gesture that enters the graph, never per rebuild — the same
    /// contract `shader_source` has, and for the same reason.
    #[frb(sync)]
    pub fn shader_graph(&self) -> Option<String> {
        lumit_core::fx::effects::custom_shader::graph_of(&self.effect)
            .map(std::string::ToString::to_string)
    }

    /// Stage a whole inner graph on this instance (§4.1, CS4), exactly as
    /// `set_shader_source` stages text: `LayerReference::set_effects` is the
    /// commit, so a graph edit is one `SetLayerEffects` and one undo step.
    ///
    /// The graph becomes master. When it compiles, the compiled WGSL is written
    /// into `source` in the same staging — the cached text §4.1 keeps so a
    /// build that cannot compile the graph can still render it — and `origin`
    /// is dropped, the text no longer being any file's. When it does not
    /// compile, the graph is stored anyway with the last text left standing:
    /// being broken is a normal state to pass through, and the badge says so.
    ///
    /// # Errors
    /// [`BridgeError::InvalidShaderGraph`] when the text is not a graph
    /// document at all — a caller bug, not a user state.
    #[frb(sync)]
    pub fn set_shader_graph(&mut self, graph: String) -> Result<(), BridgeError> {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        let parsed: serde_json::Value =
            serde_json::from_str(&graph).map_err(|_| BridgeError::InvalidShaderGraph)?;
        if serde_json::from_value::<lumit_core::fx::shader::graph::ShaderGraph>(parsed.clone())
            .is_err()
        {
            return Err(BridgeError::InvalidShaderGraph);
        }
        let compiled = lumit_core::fx::shader::compile::source_for(&parsed).ok();
        let mut block = match self.effect.extra.remove(EXTRA_KEY) {
            Some(serde_json::Value::Object(had)) => had,
            _ => serde_json::Map::new(),
        };
        block.insert("language".to_owned(), json!("wgsl"));
        block.insert("graph".to_owned(), parsed);
        if let Some(text) = compiled {
            block.insert("source".to_owned(), json!(text));
            block.remove("origin");
        }
        self.effect
            .extra
            .insert(EXTRA_KEY.to_owned(), serde_json::Value::Object(block));
        Ok(())
    }

    /// Detach the inner graph (§4.1): keep the compiled text, drop the `graph`
    /// key, and leave an ordinary hand-written shader behind. One staged edit,
    /// committed with the stack, so it is one undo step — and it is not
    /// reversible by another button, which is the honest shape: the graph is
    /// gone because the user said so.
    #[frb(sync)]
    pub fn detach_shader_graph(&mut self) {
        use lumit_core::fx::effects::custom_shader::EXTRA_KEY;
        let Some(serde_json::Value::Object(block)) = self.effect.extra.get_mut(EXTRA_KEY) else {
            return;
        };
        // The kept text is compiled afresh rather than trusted from the cache
        // field (§4.1 — the cached text is a convenience, not an authority).
        let compiled = block
            .get("graph")
            .and_then(|g| lumit_core::fx::shader::compile::source_for(g).ok());
        if let Some(text) = compiled {
            block.insert("source".to_owned(), json!(text));
        }
        block.remove("graph");
    }

    /// The text an Expression box runs, empty for a fresh one. Read when its
    /// editor opens, never in a rebuild.
    #[frb(sync)]
    pub fn expression_source(&self) -> String {
        lumit_core::fx::drivers::expression::source_of(&self.effect).to_owned()
    }

    /// Stage new text on an Expression box. The graph's own commit writes it, so
    /// an edit is one undo step.
    #[frb(sync)]
    pub fn set_expression_source(&mut self, source: String) {
        lumit_core::fx::drivers::expression::set_source(&mut self.effect, &source);
    }

    /// The language an Expression box's text is written in. Rhai for every
    /// other instance, which holds no text.
    #[frb(sync)]
    pub fn expression_language(&self) -> BridgeExpressionLanguage {
        BridgeExpressionLanguage::of(lumit_core::fx::drivers::expression::language_of(
            &self.effect,
        ))
    }

    /// Stage a change of the language an Expression box's text is written in,
    /// beside [`Self::set_expression_source`] and committed the same way.
    #[frb(sync)]
    pub fn set_expression_language(&mut self, language: BridgeExpressionLanguage) {
        lumit_core::fx::drivers::expression::set_language(&mut self.effect, language.read());
    }

    /// Stage one more number input on an Expression box and answer its name,
    /// which is the word the expression reads it by. `None` when the box holds
    /// as many as it can. The graph's own commit writes it.
    #[frb(sync)]
    pub fn add_expression_input(&mut self) -> Option<String> {
        let name = lumit_core::fx::drivers::expression::add_input(&mut self.effect)?;
        self.offered.extend(fill_derived(&mut self.effect));
        Some(name.to_owned())
    }

    /// Stage the removal of an Expression box's last input and answer its
    /// name, so the caller can take its wire off in the same commit. `None`
    /// for a box with no inputs.
    #[frb(sync)]
    pub fn remove_expression_input(&mut self) -> Option<String> {
        let name = lumit_core::fx::drivers::expression::remove_input(&mut self.effect)?;
        self.offered.retain(|id| id != name);
        Some(name.to_owned())
    }

    /// The node graph composition this instance applies, for a **Node graph**
    /// effect, and `None` for every other effect and for one nobody has bound.
    ///
    /// What the Effect controls card draws in its header and what its Open
    /// action fronts. An id rather than a reference, because the card already
    /// holds the project it is looking at.
    #[frb(sync)]
    pub fn node_graph_comp_id(&self) -> Option<Uuid> {
        lumit_core::fx::effects::node_graph::comp_of(&self.effect)
    }

    /// The instance as the **commit** takes it: every row the document holds
    /// or the user has written to, and none of the rows [`fill_derived`] put
    /// here that nobody has touched. Those are offered, and rule 2 (registry
    /// §4) says adopting one is an act — a write to it, or
    /// [`Self::sync_parameters`] — not a side effect of committing something
    /// else. `get_info` still draws them, at their defaults, off the copy that
    /// keeps them.
    #[frb(ignore)]
    pub fn get_effects(&self) -> EffectInstance {
        let mut effect = self.effect.clone();
        if !self.offered.is_empty() {
            effect.params.retain(|p| !self.offered.contains(&p.id));
        }
        effect
    }

    #[frb(sync)]
    pub fn serialize(&self) -> String {
        let serialized = json!(&self.effect);
        serialized.to_string()
    }

    #[frb(sync)]
    pub fn get_parameters(&self) -> Vec<String> {
        self.effect
            .params
            .iter()
            .map(|f| f.id.to_string())
            .collect()
    }

    /// A parameter's value, whatever kind it is. An unknown `id` is an error;
    /// every parameter an instance actually carries is expressible, so there is
    /// no "cannot represent this one" answer any more.
    #[frb(sync)]
    pub fn get_value(&self, id: String) -> Result<BridgeEffectValue, BridgeError> {
        Ok(BridgeEffectValue::read_at(self.param(&id)?, self.offset))
    }

    /// Overwrite a parameter on this staged copy. Nothing is committed — see the
    /// type's own documentation; `LayerReference::set_effects` is the commit.
    ///
    /// Refused when `value` is of a different kind from the parameter, so a
    /// control can never quietly change what a parameter *is*.
    ///
    /// **The hard range is enforced here, not in the panel** (docs/08 §1.2).
    /// Every way a number reaches an effect parameter — typed, scrubbed,
    /// dragged in the graph editor, picked off the Viewer, wired from a node,
    /// pasted, loaded from a preset — passes through this one call, and both the
    /// preview and the commit stage through it, so clamping once here is what
    /// makes the picture a scrub shows and the value it lands on the same number.
    /// A control that also clamps its own reading is agreeing with the engine,
    /// not deciding for it; a control that forgets to can no longer render a
    /// value the parameter does not have.
    #[frb(sync)]
    pub fn set_value(&mut self, id: String, value: BridgeEffectValue) -> Result<(), BridgeError> {
        // An effect this build does not know has no schema to consult, so its
        // parameters stay unbounded rather than refused: a project carrying one
        // still opens and still edits, exactly as `list_parameters` allows.
        let kind = lumit_core::fx::builtins::schema(&self.effect.effect.match_name)
            .and_then(|schema| schema.params.iter().find(|p| p.id == id))
            .map(|p| p.kind);
        let bounds = kind.as_ref().map_or((None, None), hard_bounds);

        // Every parameter the schema declares is already present: `new` fills
        // the staged copy. A name that is still missing is one no schema
        // declares — a caller bug, not an old project — and stays refused.
        let offset = self.offset;
        let param = self
            .effect
            .params
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or(BridgeError::InvalidParam)?;
        use lumit_core::expression::script::SLOT_KEY;
        let noted = |p: &lumit_core::anim::Property| p.extra.contains_key(SLOT_KEY);
        let fresh = match &param.value {
            EffectValue::Float(p) => !noted(p),
            EffectValue::Colour(channels) => !channels.iter().any(noted),
            _ => true,
        };

        value.write_at(param, offset, bounds)?;
        // A typed text is held to its cap here, as a number is to its range.
        if let (Some(lumit_core::fx::schema::ParamKind::Text { .. }), EffectValue::Text(text)) =
            (kind, &mut param.value)
        {
            text.truncate(lumit_core::fx::params::capped_text(text).len());
        }
        // A new expression on half of a point reads the whole point.
        if fresh {
            lumit_core::expression::note_effect_point(&mut self.effect, &id);
        }
        // Writing to an offered row is the act that adopts it (§1.5): from
        // here it rides the commit like every row the document holds.
        self.offered.retain(|o| *o != id);
        Ok(())
    }

    #[frb(ignore)]
    fn param(&self, id: &str) -> Result<&EffectParam, BridgeError> {
        self.effect
            .params
            .iter()
            .find(|p| p.id == id)
            .ok_or(BridgeError::InvalidParam)
    }
}

mod badge;
pub mod dynamic_side;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
