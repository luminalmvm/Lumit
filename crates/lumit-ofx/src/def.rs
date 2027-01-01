//! A described plugin, turned into an entry in the effect catalogue.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use lumit_core::anim::{Animation, Property};
use lumit_core::fx::points::stepped;
use lumit_core::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::PressFrame,
    registry::Pressed, registry::ResolveCx, registry::RowState, schema::EffectSchema,
};
use lumit_core::model::{EffectInstance, EffectValue};
use parking_lot::Mutex;
use uuid::Uuid;

use crate::bundle::{Bundle, PluginRef};
use crate::describe::{Context, PluginDescriptor};
use crate::ffi::param_types;
use crate::image::Frame16;
use crate::instance::{Controls, Instance, ParamSnapshot, Settled};
use crate::ipc::broker::Broker;
use crate::ipc::proto::InstanceId;
use crate::props::PropValue;
use crate::render::{RenderRequest, Rendered};
use crate::schema::{value_routes, ValueRoute};

pub struct Rendering {
    /// The picture. On a failure this is the input, unchanged — identity, so
    /// the comp still composites (docs/12 §2.3).
    pub frame: Frame16,
    pub error: Option<String>,
}

/// Where a plugin effect's frames actually come from.
///
/// Two implementations, and the difference between them is which side of a
/// process boundary the plugin sits on: [`BrokerHost`] talks to the broker
/// process docs/12 §2.3 requires, and [`LocalHost`] drives a bundle loaded into
/// this one. The definition above does not care, which is what lets the tests
/// prove the catalogue seam without a second process and lets the shipping path
/// keep the plugin at arm's length.
///
/// **Never called with any lock held**, and never from a rebuild path: these
/// are the render and the frames-needed question, both of which may block on
/// somebody else's code.
pub trait PluginHost: Send + Sync {
    /// Render one frame of one instance.
    fn render(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
    ) -> Rendering;

    fn render_shared(
        &self,
        id: Uuid,
        time: f64,
        params: &ParamSnapshot,
        planes: &lumit_core::fx::registry::working::Shared,
    ) -> Result<Option<usize>, String> {
        let _ = (id, time, params, planes);
        Ok(None)
    }

    fn render_inputs(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        if target.is_some() {
            return Rendering {
                frame: source,
                error: Some("this host does not take a second picture".to_owned()),
            };
        }
        self.render(instance, time, params, source, neighbours)
    }

    /// The source-relative frame offsets this instance reads at this time —
    /// `getFramesNeeded`, as offsets rather than as OFX's absolute range.
    ///
    /// `None` when the plugin has nothing more specific to say than its
    /// declaration, which is every plugin that is not a retimer.
    fn frames_needed(&self, instance: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>>;

    /// Press one of an instance's buttons, with the picture its own window may
    /// ask for, and hand back what the plugin holds afterwards.
    ///
    /// Blocks for as long as the plugin does, which for a plugin with an editor
    /// is until the user closes it.
    fn press(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String>;

    /// Tell an instance that `handed` is an edit at the panel, between
    /// renders, and hand back what the plugin holds once it has reacted.
    /// `made_with` is what the instance is created holding when this is the
    /// first anyone has asked of it: the values before the edit, so the edit
    /// is still news.
    ///
    /// Waits for a render in flight.
    fn settle(
        &self,
        _instance: Uuid,
        _made_with: &ParamSnapshot,
        _handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        Err("this host does not settle".to_owned())
    }

    fn switched_off(&self) -> bool {
        false
    }
}

thread_local! {
    /// Why the render this thread most recently ran was a placeholder.
    ///
    /// Thread-local rather than a field, because it is read by the dispatch
    /// seam immediately after the call that set it, on the thread that made it:
    /// a shared field would let two frames in flight report each other's
    /// failure. Taken when read, so a stale reason can never badge a later frame
    /// that went perfectly well.
    static LAST_ERROR: std::cell::RefCell<Option<String>> = const {
        std::cell::RefCell::new(None)
    };
}

mod files;
mod fit;
pub mod settling;

#[derive(Clone)]
pub struct OfxEffectDef {
    transition: bool,
    schema: &'static EffectSchema,
    routes: Vec<ValueRoute>,
    /// One bag id per route, set by [`EffectDef::resolve_derived`] while that
    /// row is keyframed or driven by an expression, so the snapshot can say
    /// which values are the playhead's rather than a person's.
    quiet_ids: Vec<ParamId>,
    /// The rows as the plugin described them, which is what an instance draws
    /// until its plugin has answered once: the describe-time secret flags,
    /// through the same groups and pages a live answer goes through.
    described: RowState,
    /// Each parameter's group or page, by name, so a hidden group hides its
    /// rows.
    owners: BTreeMap<String, String>,
    /// The values the plugin declared, which is what a row Lumit cannot carry
    /// (a path, a vendor blob) keeps.
    defaults: ParamSnapshot,
    host: Arc<dyn PluginHost>,
    plugin: (String, (u32, u32)),
    shared_unavailable: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) build: u64,
}

impl OfxEffectDef {
    /// Build the definition for one described plugin.
    ///
    /// `schema` is the leaked declaration [`crate::schema::schema_of`] made from
    /// the same descriptor; the two are passed separately rather than derived
    /// here because the scan already has the schema in hand and leaking a second
    /// copy of it would be a second answer to the same question.
    #[must_use]
    pub fn new(
        descriptor: &PluginDescriptor,
        schema: &'static EffectSchema,
        host: Arc<dyn PluginHost>,
    ) -> Self {
        let routes = value_routes(descriptor);
        let quiet_ids = routes
            .iter()
            .map(|route| ParamId::new(&format!("derived.quiet.{}", route.row)))
            .collect();
        let owners = crate::schema::owner_names(descriptor);
        let described = RowState {
            hidden: rows_under(&routes, &owners, &crate::schema::secret_names(descriptor)),
            ..RowState::default()
        };
        Self {
            transition: descriptor.contexts.first() == Some(&crate::describe::Context::Transition),
            schema,
            routes,
            quiet_ids,
            described,
            owners,
            defaults: ParamSnapshot::from_defaults(descriptor),
            host,
            plugin: (descriptor.identifier.clone(), descriptor.version),
            shared_unavailable: Default::default(),
            build: 0,
        }
    }

    /// Give this definition the `'static` lifetime the catalogue holds.
    ///
    /// The leak is the honest spelling of that lifetime: an effect discovered at
    /// scan time lives as long as the session. Registering it is the caller's
    /// next move, and it is deliberately not done here — the catalogue entry and
    /// the render pass have to arrive together (`lumit-render`'s
    /// `gpufx::ofx::register`), and a definition that registered itself would
    /// make half of that pair happen out of the composition root's sight.
    #[must_use]
    pub fn leak(self) -> &'static dyn EffectDef {
        Box::leak(Box::new(self))
    }

    fn snapshot(&self, p: Params<'_>) -> ParamSnapshot {
        let mut snapshot = self.assemble(|route| p.get(route.id));
        files::out_of_bag(&self.routes, p, &mut snapshot);
        for (route, id) in self.routes.iter().zip(&self.quiet_ids) {
            if p.get(*id) == Some(Value::Bool(true)) {
                snapshot.quiet.insert(route.name.clone());
            }
        }
        snapshot
    }

    /// The document's own rows at `lt`, with the plugin's memory laid over
    /// them. This is what a press or an edit starts from, since both happen
    /// outside a render and so have no bag. A keyframed or expression row is
    /// the playhead's, so the plugin is not told about it, as in a render.
    // ponytail: an expression on a row reads as its plain evaluation here, the
    // resolve walk is the thing that knows the layer's context.
    fn snapshot_of(&self, inst: &EffectInstance, lt: f64) -> ParamSnapshot {
        let mut snapshot = self.assemble(|route| {
            let param = inst.params.iter().find(|param| param.id == route.row)?;
            Some(match &param.value {
                // A whole number goes over whole: a seed is past what single
                // precision holds.
                EffectValue::Float(property) if is_whole(&route.param_type) => {
                    Value::Int(property.value_at(lt).round() as i32)
                }
                EffectValue::Float(property) => Value::Float(property.value_at(lt) as f32),
                EffectValue::Bool(value) => Value::Bool(*value),
                EffectValue::Choice(value) => Value::Choice(*value),
                EffectValue::Colour(channels) => {
                    let at = |index: usize| channels[index].value_at(lt) as f32;
                    Value::Colour([at(0), at(1), at(2), at(3)])
                }
                _ => return None,
            })
        });
        files::of_instance(&self.routes, inst, lt, &mut snapshot);
        if let Some(kept) = inst.plugin_state_bytes().and_then(|bytes| unpack(&bytes)) {
            recall(&self.routes, &mut snapshot, &kept.memory);
        }
        for route in &self.routes {
            if self.moving(inst, route) {
                snapshot.quiet.insert(route.name.clone());
            }
        }
        snapshot
    }

    fn moving(&self, inst: &EffectInstance, route: &ValueRoute) -> bool {
        inst.params
            .iter()
            .find(|param| param.id == route.row)
            .is_some_and(|param| moves(&param.value))
    }

    fn answer(
        &self,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
        after: &EffectInstance,
    ) -> Option<Pressed> {
        let settled = self.host.settle(after.id, made_with, handed).ok()?;
        let mut kept = self.kept_from(handed, &settled);
        kept.rows.retain(|(row, _)| {
            !self
                .routes
                .iter()
                .any(|route| route.row == *row && self.moving(after, route))
        });
        Some(kept)
    }

    fn kept_from(&self, handed: &ParamSnapshot, after: &Settled) -> Pressed {
        Pressed {
            rows: self.rows_written(handed, &after.params),
            memory: self.pack(after),
        }
    }

    fn rows_of(&self, controls: &Controls) -> RowState {
        RowState {
            hidden: rows_under(&self.routes, &self.owners, &controls.secret),
            disabled: rows_under(&self.routes, &self.owners, &controls.disabled),
            options: self
                .routes
                .iter()
                .filter_map(|route| Some((route.row, controls.options.get(&route.name)?.clone())))
                .collect(),
            labels: Vec::new(),
        }
    }

    fn rows_written(
        &self,
        before: &ParamSnapshot,
        after: &ParamSnapshot,
    ) -> Vec<(&'static str, Value)> {
        let mut rows = Vec::new();
        for route in &self.routes {
            if route.param_type == param_types::PUSH_BUTTON {
                continue;
            }
            let Some(value) = after.get(&route.name) else {
                continue;
            };
            if Some(value) == before.get(&route.name) {
                continue;
            }
            if let Some(value) = read_component(value, route) {
                rows.push((route.row, value));
            }
        }
        rows
    }

    /// Everything the plugin holds that no row carries, packed for
    /// `EffectInstance::plugin_state`: a vendor blob or a text, then what it
    /// has done to its controls. `None` when there is nothing of either.
    fn pack(&self, after: &Settled) -> Option<Vec<u8>> {
        let mut memory = ParamSnapshot::new();
        for (name, value) in after.params.iter() {
            if self.routes.iter().any(|route| &route.name == name) {
                continue;
            }
            memory.set(name, value.clone());
        }
        // Nothing to keep only when the controls stand as the plugin described
        // them. A row it described as hidden and has since shown is a change,
        // though it leaves nothing hidden.
        if memory.is_empty() && self.rows_of(&after.controls) == self.described {
            return None;
        }
        let mut bytes = bincode::serialize(&memory).ok()?;
        bytes.extend(bincode::serialize(&after.controls).ok()?);
        Some(bytes)
    }

    /// The plugin's values, one route at a time, from wherever `get` reads
    /// them. Starts from what the plugin defaulted every control to, so a
    /// control Lumit has no row for keeps the plugin's own value rather than
    /// nothing.
    fn assemble(&self, get: impl Fn(&ValueRoute) -> Option<Value>) -> ParamSnapshot {
        let mut assembled: BTreeMap<&str, PropValue> = BTreeMap::new();
        for route in &self.routes {
            let Some(value) = get(route) else {
                continue;
            };
            let slot = assembled
                .entry(route.name.as_str())
                .or_insert_with(|| blank(&route.param_type, route.dimension));
            write_component(slot, route, value);
        }
        let mut snapshot = self.defaults.clone();
        for (name, value) in assembled {
            snapshot.set(name, value);
        }
        snapshot
    }
}

/// An empty value of the right shape and width for one OFX parameter.
///
/// A colour is the one that is not one row per component: it crosses as three
/// or four doubles under a single id, so its width comes from the type rather
/// than from the row count.
fn blank(param_type: &str, dimension: usize) -> PropValue {
    match param_type {
        param_types::INTEGER
        | param_types::INTEGER_2D
        | param_types::INTEGER_3D
        | param_types::BOOLEAN
        | param_types::CHOICE => PropValue::Int(vec![0; dimension.max(1)]),
        param_types::RGB => PropValue::Double(vec![0.0; 3]),
        param_types::RGBA => PropValue::Double(vec![0.0; 4]),
        _ => PropValue::Double(vec![0.0; dimension.max(1)]),
    }
}

/// Write one resolved row into the plugin's value for the parameter it is part
/// of. Anything that does not fit the shape is left alone, which leaves the
/// plugin's own default standing — a wrong kind is never a fault (docs/14 §4).
fn write_component(slot: &mut PropValue, route: &ValueRoute, value: Value) {
    match (slot, value) {
        (PropValue::Double(into), Value::Colour(rgba) | Value::Vec4(rgba)) => {
            for (channel, out) in rgba.iter().zip(into.iter_mut()) {
                *out = f64::from(*channel);
            }
        }
        (PropValue::Double(into), Value::Float(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = f64::from(v);
            }
        }
        (PropValue::Double(into), Value::Int(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = f64::from(v);
            }
        }
        (PropValue::Int(into), Value::Int(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = v;
            }
        }
        (PropValue::Int(into), Value::Float(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = v.round() as i32;
            }
        }
        (PropValue::Int(into), Value::Bool(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = i32::from(v);
            }
        }
        (PropValue::Int(into), Value::Choice(v)) => {
            if let Some(out) = into.get_mut(route.component) {
                *out = i32::try_from(v).unwrap_or(0);
            }
        }
        _ => {}
    }
}

/// One row's value out of the plugin's parameter, the reverse of
/// [`write_component`]. A colour is one row for all its channels, everything
/// else is one row per component.
fn read_component(slot: &PropValue, route: &ValueRoute) -> Option<Value> {
    match (slot, route.param_type.as_str()) {
        (PropValue::Double(channels), param_types::RGB | param_types::RGBA) => {
            // An RGB has no fourth channel, and reads as opaque.
            let at = |index: usize| channels.get(index).copied().unwrap_or(1.0) as f32;
            let colour = [at(0), at(1), at(2), at(3)];
            colour
                .iter()
                .all(|channel| channel.is_finite())
                .then_some(Value::Colour(colour))
        }
        // A plugin can hand back anything, a "no limit" far past what a row
        // holds included. A number that is not one never becomes a row: it
        // would save as nothing, and the project would not open again.
        (PropValue::Double(values), _) => {
            let value = *values.get(route.component)? as f32;
            value.is_finite().then_some(Value::Float(value))
        }
        (PropValue::Int(values), param_types::BOOLEAN) => Some(Value::Bool(*values.first()? != 0)),
        (PropValue::Int(values), param_types::CHOICE) => {
            Some(Value::Choice(u32::try_from(*values.first()?).unwrap_or(0)))
        }
        (PropValue::Int(values), _) => Some(Value::Int(*values.get(route.component)?)),
        _ => None,
    }
}

/// The bag id the memory's hash rides under, so a look the user changed
/// renames the frames it changes.
const DERIVED_MEMORY: ParamId = ParamId::new("derived.memory");

/// The bag id the layer's frame rides under: what the plugin is told the time
/// is, in the frames OFX counts in rather than the seconds the resolve walk
/// speaks. A plugin asks for the frames either side as `time ± 1`, and a
/// time in seconds would make that a second either side.
const DERIVED_FRAME: ParamId = ParamId::new("derived.frame");

/// The bag id the graphics card path rides under, so a frame the card drew and
/// one the CPU drew are two frames to the cache.
const DERIVED_PATH: ParamId = ParamId::new("derived.path");

const DERIVED_OFF: ParamId = ParamId::new("derived.off");

/// The frame the plugin is told, out of the bag, or `lt` as it stands when no
/// comp put one there, which is a stack built by hand.
fn frame_in_bag(p: Params<'_>, lt: f64) -> f64 {
    match p.get(DERIVED_FRAME) {
        Some(Value::Int(frame)) => f64::from(frame),
        _ => lt,
    }
}

struct Kept {
    memory: ParamSnapshot,
    /// What the plugin had done to its controls when it last answered, or
    /// `None` for an instance saved before that was kept.
    controls: Option<Controls>,
}

/// Read a plugin state back: the memory, then the controls if they are there.
///
/// The bytes come out of a project file, so nothing in them is believed about
/// its own size: a length longer than the bytes there are is refused before
/// anything is made to hold it.
fn unpack(bytes: &[u8]) -> Option<Kept> {
    use bincode::Options;
    // What `bincode::serialize` writes, read back with a ceiling.
    let reader = || {
        bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .with_limit(bytes.len() as u64)
    };
    let mut rest = bytes;
    let memory = reader().deserialize_from(&mut rest).ok()?;
    let controls = reader().deserialize_from(&mut rest).ok();
    Some(Kept { memory, controls })
}

/// What each instance's plugin keeps beyond its rows, decoded once per change
/// from `EffectInstance::plugin_state` and laid over the snapshot on every
/// render. Keyed by the effect instance, with the hash it was decoded from.
static MEMORY: Mutex<BTreeMap<Uuid, (u64, Arc<ParamSnapshot>)>> = Mutex::new(BTreeMap::new());

/// Keep `inst`'s memory where the render can find it, and answer its hash.
/// Nought for an instance whose plugin keeps nothing.
fn remember(inst: &EffectInstance) -> i32 {
    let mut table = MEMORY.lock();
    let Some(bytes) = inst.plugin_state_bytes() else {
        table.remove(&inst.id);
        return 0;
    };
    let hash = hash_of(&bytes);
    let known = matches!(table.get(&inst.id), Some((seen, _)) if *seen == hash);
    if !known {
        if let Some(kept) = unpack(&bytes) {
            table.insert(inst.id, (hash, Arc::new(kept.memory)));
        }
    }
    // Truncated on purpose: the bag carries an int, and any change in the
    // bytes is still a change in the number.
    hash as i32
}

/// Each instance's rows as its plugin state says they are, worked out once
/// per change. The panel asks on every read, and the render never does.
// ponytail: never pruned, a few hundred row names per instance the panel has
// ever drawn; prune with the memory table if it ever shows.
static ROWS: Mutex<BTreeMap<Uuid, (u64, RowState)>> = Mutex::new(BTreeMap::new());

fn is_whole(param_type: &str) -> bool {
    matches!(
        param_type,
        param_types::INTEGER | param_types::INTEGER_2D | param_types::INTEGER_3D
    )
}

/// The rows under these parameters: the row's own parameter, or any group or
/// page above it. A hidden group hides its rows and a greyed one greys them.
fn rows_under(
    routes: &[ValueRoute],
    owners: &BTreeMap<String, String>,
    secret: &BTreeSet<String>,
) -> Vec<&'static str> {
    let hidden = |name: &str| {
        let mut name = name;
        // Bounded, so a plugin whose groups name each other cannot spin.
        for _ in 0..16 {
            if secret.contains(name) {
                return true;
            }
            match owners.get(name) {
                Some(parent) => name = parent,
                None => return false,
            }
        }
        false
    };
    routes
        .iter()
        .filter(|route| hidden(&route.name))
        .map(|route| route.row)
        .collect()
}

fn recall(routes: &[ValueRoute], snapshot: &mut ParamSnapshot, memory: &ParamSnapshot) {
    for (name, value) in memory.iter() {
        if routes.iter().any(|route| &route.name == name) {
            continue;
        }
        snapshot.set(name, value.clone());
    }
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// The pressed effect's picture as the plugin wants it: straight 8-bit rows
/// through the display curve back to linear, premultiplied, half floats.
fn frame_of(source: &PressFrame<'_>) -> Result<Frame16, String> {
    let (width, height) = (source.width as usize, source.height as usize);
    let wanted = width * height * 4;
    let Some(rgba) = source.rgba.get(..wanted) else {
        return Err("the preview frame is short".to_owned());
    };
    let mut pixels = Vec::with_capacity(wanted);
    for pixel in rgba.chunks_exact(4) {
        let alpha = f32::from(pixel[3]) / 255.0;
        for channel in &pixel[..3] {
            pixels.push(lumit_core::pixels::srgb_decode(*channel) * alpha);
        }
        pixels.push(alpha);
    }
    Frame16::from_f32(width, height, &pixels)
        .map_err(|status| format!("the preview frame would not convert ({status:?})"))
}

mod apply;

fn moves(value: &EffectValue) -> bool {
    let moving = |property: &Property| !matches!(property.animation, Animation::Static(_));
    match value {
        EffectValue::Float(property) => moving(property),
        EffectValue::Point(x, y) => moving(x) || moving(y),
        EffectValue::Colour(channels) => channels.iter().any(moving),
        EffectValue::File(file) => moving(&file.index),
        _ => false,
    }
}

/// A plugin hosted **in this process** — the bundle is loaded here and its code
/// runs on this thread.
///
/// Not the shipping arrangement: docs/12 §2.3 puts a third-party plugin in a
/// process of its own, and [`BrokerHost`] is that. This is the arrangement for a
/// bundle Lumit itself ships, and the one the catalogue tests use, because
/// proving that a plugin becomes an effect needs no second process.
pub struct LocalHost {
    bundle: Bundle,
    descriptor: PluginDescriptor,
    context: Context,
    /// One live plugin instance per effect instance, made on first use and kept
    /// for the session. A plugin may hold private state per instance, and
    /// rebuilding it every frame would throw that away once a frame.
    instances: Mutex<BTreeMap<Uuid, Instance>>,
}

impl LocalHost {
    /// Host one described plugin out of an already-loaded bundle.
    ///
    /// The context is the first one the describe found drivable, which is the
    /// order the descriptor's list is in.
    #[must_use]
    pub fn new(bundle: Bundle, descriptor: PluginDescriptor) -> Self {
        let context = descriptor
            .contexts
            .first()
            .copied()
            .unwrap_or(Context::Filter);
        Self {
            bundle,
            descriptor,
            context,
            instances: Mutex::new(BTreeMap::new()),
        }
    }

    fn attempt(
        &self,
        instance: Uuid,
        request: &RenderRequest,
        params: &ParamSnapshot,
    ) -> Result<Rendered, String> {
        self.with_instance(instance, params, params, |plugin, live| {
            let token = lumit_eval::epoch::Epoch::new().token();
            crate::render::render(plugin, live, request, &token).map_err(|error| error.to_string())
        })
    }

    /// The plugin and the live instance, made on first use with `made_with`
    /// in place and holding `params`, handed to `call`. A question about
    /// frames hands them over as a render does, since the answer can depend
    /// on them.
    fn with_instance<T>(
        &self,
        instance: Uuid,
        made_with: &ParamSnapshot,
        params: &ParamSnapshot,
        call: impl FnOnce(&PluginRef, &Instance) -> Result<T, String>,
    ) -> Result<T, String> {
        let plugin = self
            .bundle
            .plugins()
            .iter()
            .find(|plugin| plugin.identifier == self.descriptor.identifier)
            .ok_or_else(|| "the plugin is no longer in the bundle".to_owned())?;

        // The lock is over the **pool**, and the render inside it is what the
        // plugin's own declared thread safety serialises (`render_lock` is
        // where that happens). No host state lock is held across the call into
        // the plugin, which is docs/14 §7's rule.
        let mut pool = self.instances.lock();
        if let std::collections::btree_map::Entry::Vacant(slot) = pool.entry(instance) {
            let made = Instance::create(plugin, &self.descriptor, self.context, made_with)
                .map_err(|status| format!("the plugin refused an instance ({status:?})"))?;
            slot.insert(made);
        }
        let live = pool
            .get(&instance)
            .ok_or_else(|| "the instance vanished".to_owned())?;
        live.set_params(params.clone())
            .map_err(|status| format!("the values would not go in ({status:?})"))?;
        call(plugin, live)
    }
}

impl PluginHost for LocalHost {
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

    fn render_inputs(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        source: Frame16,
        neighbours: &[(i32, Frame16)],
        target: Option<Frame16>,
    ) -> Rendering {
        let mut request = RenderRequest::filter(time, source.clone());
        request.neighbours = neighbours.to_vec();
        if let Some(to) = target {
            request
                .inputs
                .insert(crate::render::SOURCE_TO_CLIP.to_owned(), to);
        }
        match self.attempt(instance, &request, params) {
            Ok(rendered) => Rendering {
                frame: rendered.frame,
                error: None,
            },
            Err(why) => Rendering {
                frame: source,
                error: Some(why),
            },
        }
    }

    fn frames_needed(&self, instance: Uuid, time: f64, params: &ParamSnapshot) -> Option<Vec<i32>> {
        self.with_instance(instance, params, params, |plugin, live| {
            crate::render::needed_offsets(plugin, live, time).map_err(|why| why.to_string())
        })
        .ok()
        .flatten()
    }

    fn press(
        &self,
        instance: Uuid,
        time: f64,
        params: &ParamSnapshot,
        name: &str,
        source: Frame16,
    ) -> Result<Settled, String> {
        self.with_instance(instance, params, params, |plugin, live| {
            live.press(plugin, name, time, &source)
                .map_err(|status| format!("the plugin refused the press ({status:?})"))
        })
    }

    fn settle(
        &self,
        instance: Uuid,
        made_with: &ParamSnapshot,
        handed: &ParamSnapshot,
    ) -> Result<Settled, String> {
        self.with_instance(instance, made_with, handed, |plugin, live| {
            live.settle(plugin, 0.0)
                .map_err(|status| format!("the plugin would not settle ({status:?})"))
        })
    }
}

pub struct SharedBroker {
    worker: Mutex<Option<Box<Worker>>>,
    ready: parking_lot::Condvar,
    pressing: AtomicBool,
}

struct Worker {
    broker: Broker,
    instances: BTreeMap<(u32, &'static str), crate::kept::Kept>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Access {
    Frame,
    Press,
    Exclusive,
    Idle,
}

struct Lease<'a> {
    owner: &'a SharedBroker,
    worker: Option<Box<Worker>>,
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut slot = self.owner.worker.lock();
        *slot = self.worker.take();
        self.owner.pressing.store(false, Ordering::Release);
        self.owner.ready.notify_all();
    }
}

impl SharedBroker {
    #[must_use]
    pub fn new(broker: Broker) -> Self {
        Self {
            worker: Mutex::new(Some(Box::new(Worker {
                broker,
                instances: BTreeMap::new(),
            }))),
            pressing: AtomicBool::new(false),
            ready: parking_lot::Condvar::new(),
        }
    }

    fn lease(&self, access: Access) -> Result<Lease<'_>, String> {
        loop {
            if access == Access::Frame && stepped::stopping() {
                return Err(lumit_core::fx::registry::STOPPED.to_owned());
            }
            let mut slot = self.worker.lock();
            if access == Access::Frame
                && !stepped::waits_for_plugins()
                && self.pressing.load(Ordering::Acquire)
            {
                return Err(BUSY.to_owned());
            }
            if slot.is_some() {
                if access == Access::Press {
                    self.pressing.store(true, Ordering::Release);
                    self.ready.notify_all();
                }
                return Ok(Lease {
                    owner: self,
                    worker: slot.take(),
                });
            }
            if access == Access::Idle {
                return Err(BUSY.to_owned());
            }
            if access == Access::Frame {
                self.ready.wait_for(&mut slot, Duration::from_millis(8));
            } else {
                self.ready.wait(&mut slot);
            }
        }
    }

    pub(crate) fn exclusive(&self, f: impl FnOnce(&mut Broker)) {
        if let Ok(mut lease) = self.lease(Access::Exclusive) {
            if let Some(worker) = lease.worker.as_mut() {
                f(&mut worker.broker);
            }
        }
    }

    pub(crate) fn park_idle(&self) {
        if let Ok(mut lease) = self.lease(Access::Idle) {
            if let Some(worker) = lease.worker.as_mut() {
                worker.broker.park();
            }
        }
    }
}

const BUSY: &str = "the plugin is busy in its own window";

pub struct BrokerHost {
    broker: Arc<SharedBroker>,
    plugin: u32,
    context: Context,
}

impl BrokerHost {
    #[must_use]
    pub fn new(broker: Arc<SharedBroker>, plugin: u32, context: Context) -> Self {
        Self {
            broker,
            plugin,
            context,
        }
    }

    fn call<T>(
        &self,
        access: Access,
        instance: Uuid,
        params: &ParamSnapshot,
        f: impl FnOnce(&mut Broker, InstanceId) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut lease = self.broker.lease(access)?;
        let worker = lease.worker.as_mut().ok_or(BUSY)?;
        let broker = &mut worker.broker;
        let instances = worker
            .instances
            .entry((self.plugin, self.context.ofx_name()))
            .or_default();
        let result = instances
            .of(broker, (self.plugin, self.context), instance, params)
            .ok_or_else(|| "the plugin would not make an instance".to_owned())
            .and_then(|id| f(broker, id));
        let notes = broker.take_notes();
        drop(lease);
        file(notes);
        result
    }
}

/// Whatever the plugin asked us to *say*, filed after the broker is let go: the
/// message log is another process-wide lock, and taking two of those nested is
/// the deadlock shape (docs/14 §7) even when neither call reaches a plugin.
/// Never modal, the frontend draws these as a calm toast (docs/12 §2.2's open
/// question, answered this way for now).
fn file(notes: Vec<(String, String)>) {
    for (kind, text) in notes {
        crate::host::state().push_message(crate::host::HostMessage {
            message_type: kind,
            message_id: String::new(),
            text,
        });
    }
}

mod broker_host;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod waiting;
