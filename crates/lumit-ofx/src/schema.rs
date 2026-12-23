//! A described plugin, turned into the declaration a built-in effect carries.
//!
//! # In plain terms
//!
//! Lumit's own effects are declared once, in a struct that says what the effect
//! is called, what family it belongs to, how expensive it is, and what its
//! controls are (docs/impl/effect-registry.md). Everything downstream — the
//! Add-effect menu, the Effect Controls panel, keyframes, expressions, the
//! cache key — reads that one declaration. A plugin has just told us the same
//! facts in OFX's words. This module writes them down in Lumit's, so a plugin
//! effect and a built-in are the same kind of thing to everything that comes
//! after (docs/12 §1).
//!
//! # The mapping decisions, written down once
//!
//! * **Units.** A double whose `kOfxParamPropDoubleType` is one of the
//!   *absolute* spatial kinds — `X`/`Y`/`XY`, absolute or not — is a distance,
//!   and every distance in Lumit is px@comp ([`Unit::Px`]). An angle is
//!   [`Unit::Degrees`]. A normalised X or Y is a share of the frame,
//!   [`Unit::FrameWidth`] or [`Unit::FrameHeight`]: it runs 0 to 1 where
//!   Lumit's per cent runs 0 to 100, so it is not [`Unit::Percent`].
//!   **Everything else is [`Unit::Raw`]**.
//! * **A 2-D or 3-D parameter becomes two or three rows**, `foo_x` / `foo_y` /
//!   `foo_z`. Lumit has no point *kind*: a point is two adjacent number rows
//!   the panel folds into one, which is why
//!   [`EffectSchema::pairs`](lumit_core::fx::schema::EffectSchema::pairs) reads the
//!   suffixes. A plugin's Centre therefore draws exactly as a
//!   built-in's does, link glyph and all.
//! * **A choice keeps its option labels**, in the plugin's order, with no
//!   dividers.
//! * **A custom parameter is opaque and stays opaque** (docs/12 §2.2): it has
//!   no schema row, because there is no control that could draw a vendor blob,
//!   and it is round-tripped uninterpreted from the descriptor. Text
//!   parameters that are not paths are in the same position — Lumit has no text
//!   row — and both are listed by
//!   [`PluginDescriptor::unrepresented`](crate::describe::PluginDescriptor::unrepresented)
//!   so the omission is a line in the report rather than a silence.
//! * **Groups and pages become the panel's layout** (docs/12 §2.2). A group is
//!   a run of rows behind a twirl. A page is the same thing with a flatter
//!   name — the host advertises `kOfxParamHostPropMaxPages` = 0, so a
//!   well-behaved plugin uses groups, and a plugin that defines a page anyway
//!   gets its page drawn as a group rather than dropped. Rows follow the
//!   pages' order, then their group's, so a group is drawn once.
//! * **Traits.** `cost = Heavy`, because a plugin is somebody else's code
//!   crossing a process boundary and the degradation ordering should give it up
//!   first; `roi = FullFrame`, because the host advertises no tile support and
//!   a schema that claimed a padding would be claiming it on the plugin's
//!   behalf. `temporal` follows the plugin's own declared frame access, and P5
//!   replaces it per instance from `getFramesNeeded`.
//! * **No matte row.** The injected Matte, its Invert and its Channel are
//!   for **built-ins**, where the row means something the dispatch seam can
//!   carry out. A plugin's rows are its own: injecting a Matte would put a
//!   control on the panel that the plugin has never heard of and nothing would
//!   consume. So `matte = MatteRole::None`.
//!
//! **The strings are leaked, once.** [`EffectSchema`] is a `'static`
//! declaration because a built-in's is a compile-time constant; a plugin's is
//! discovered at start-up and then lives as long as the session, so leaking it
//! is the honest spelling of that lifetime rather than a leak in the sense that
//! matters. Recorded ceiling: a rescan re-leaks, so the rescan path P6 builds
//! reuses the schema it already has for an identifier and version it has
//! already seen.

use std::collections::{BTreeMap, BTreeSet};

use lumit_core::fx::{
    params::ParamId, params::Unit, schema::CostClass, schema::EffectSchema, schema::EffectTraits,
    schema::FxCategory, schema::MatteRole, schema::ParamGroup, schema::ParamKind,
    schema::ParamSchema, schema::Roi,
};

use crate::describe::{ParamDescription, PluginDescriptor, Rejection};
use crate::ffi::{coordinates, double_types, param_types, prop_keys as keys, string_modes};
use crate::instance::DEFAULT_PROJECT;
use crate::props::{PropValue, PropertySet};

/// Turn a described plugin into the declaration Lumit's own effects carry.
///
/// # Errors
///
/// [`Rejection::DuplicateParamId`] if two rows would land on the same
/// [`ParamId`] — the silent collision docs/impl/effect-registry.md §5 warns
/// about, made loud here because a plugin's parameter names are not ours to
/// choose.
pub fn schema_of(plugin: &PluginDescriptor) -> Result<EffectSchema, Rejection> {
    let groups = group_owners(&plugin.params);
    let pages = page_owners(&plugin.params);

    let mut entries: Vec<(usize, ParamSchema, Option<Owner>, &str)> = Vec::new();
    for param in &plugin.params {
        let owner = owner_of(param, &groups, &pages);
        for row in rows_of(param) {
            entries.push((entries.len(), row, owner.clone(), param.name.as_str()));
        }
    }

    // Laid out the way Resolve lays them out: by the page that lists the row
    // or its group, then by group, each group as one run. spektrafilm declares
    // its groups in stretches, and the panel drew Film and Print twice each.
    let page_of = page_ranks(&plugin.params);
    let mut first_seen: BTreeMap<String, usize> = BTreeMap::new();
    for (index, _, owner, _) in &entries {
        if let Some(owner) = owner {
            first_seen.entry(owner.name.clone()).or_insert(*index);
        }
    }
    entries.sort_by_cached_key(|(index, _, owner, name)| {
        let owner = owner.as_ref().map_or("", |owner| owner.name.as_str());
        let page = page_of
            .get(*name)
            .or_else(|| page_of.get(owner))
            .copied()
            .unwrap_or(usize::MAX);
        // A row with no group keeps its own place; a grouped row joins its
        // group where the group first appeared.
        let run = first_seen.get(owner).copied().unwrap_or(*index);
        (page, run, *index)
    });
    let (rows, owners): (Vec<ParamSchema>, Vec<Option<Owner>>) = entries
        .into_iter()
        .map(|(_, row, owner, _)| (row, owner))
        .unzip();

    // Two rows under one id is two controls the panel cannot tell apart and one
    // value in the bag. Refuse the effect rather than ship the ambiguity.
    for (index, row) in rows.iter().enumerate() {
        let id = ParamId::new(row.id);
        if let Some(first) = rows[..index]
            .iter()
            .find(|other| ParamId::new(other.id) == id)
        {
            return Err(Rejection::DuplicateParamId {
                first: first.id.to_owned(),
                second: row.id.to_owned(),
            });
        }
    }

    let runs = groups_of(&rows, &owners);
    let params: &'static [ParamSchema] = leak_slice(rows);

    Ok(EffectSchema {
        match_name: leak(&format!("ofx:{}", plugin.identifier)),
        label: leak(&plugin.label),
        version: plugin.version.0,
        // A plugin's own menu path is its grouping, kept on the descriptor and
        // shown by Effects & Presets (docs/12 §2.6). None of Lumit's ten
        // categories is a claim about somebody else's effect, so the schema's
        // category is the unclassified one and the grouping does the placing.
        category: FxCategory::Utility,
        traits: EffectTraits {
            cost: CostClass::Heavy,
            roi: Roi::FullFrame,
            temporal: if plugin.temporal {
                // The plugin says it reads other frames but not yet *which* —
                // `getFramesNeeded` answers that per instance, and P5 asks it.
                // Widening is the safe direction meanwhile: an offset we
                // include and the plugin never asks for costs one hash input,
                // one we leave out costs a wrong frame served from the cache.
                &[-1, 0, 1]
            } else {
                &[0]
            },
            premultiplied: true,
            seeded: false,
            beat_input: false,
        },
        params,
        groups: leak_slice(runs),
        // Greying rules are a built-in's declaration about its own controls.
        // OFX has no equivalent a host may read at describe time — a plugin
        // greys its own rows by calling back during `instanceChanged` — so
        // there is nothing here to translate.
        enabled_when: &[],
        matte: MatteRole::None,
    })
}

/// One schema row's way **back** to the OFX parameter it came from.
///
/// The trip out is [`schema_of`]: a plugin's parameters become Lumit rows, and
/// a 2-D control becomes two of them. The trip home is this: a resolved bag,
/// keyed by [`ParamId`], has to become the `ParamSnapshot` the plugin reads its
/// values out of, and the bag has only the hashes — the names are gone. So the
/// routes are worked out once, from the same [`rows_of`] that minted the rows,
/// and nothing has to guess at the reverse of a suffix rule.
#[derive(Clone, Debug)]
pub struct ValueRoute {
    pub id: ParamId,
    pub row: &'static str,
    pub name: String,
    pub param_type: String,
    /// Which component of the plugin's parameter this row is; nought for the
    /// scalar kinds, which is most of them.
    pub component: usize,
    pub dimension: usize,
    pub share: Option<Side>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Width,
    Height,
}

impl Side {
    #[must_use]
    pub const fn nominal(self) -> f64 {
        match self {
            Self::Width => DEFAULT_PROJECT.0,
            Self::Height => DEFAULT_PROJECT.1,
        }
    }
}

fn share_at(props: &PropertySet, component: usize) -> Option<Side> {
    if string_at(props, keys::PARAM_DEFAULT_COORDINATES, 0)? != coordinates::NORMALISED {
        return None;
    }
    let along = [Side::Width, Side::Height].get(component).copied();
    match string_at(props, keys::PARAM_DOUBLE_TYPE, 0)?.as_str() {
        double_types::X | double_types::X_ABSOLUTE => Some(Side::Width),
        double_types::Y | double_types::Y_ABSOLUTE => Some(Side::Height),
        double_types::XY | double_types::XY_ABSOLUTE => along,
        _ => None,
    }
}

pub(crate) fn default_of(props: &PropertySet) -> Option<PropValue> {
    let mut default = props.get(keys::PARAM_DEFAULT).ok()?.clone();
    if let PropValue::Double(values) = &mut default {
        for (component, value) in values.iter_mut().enumerate() {
            *value *= share_at(props, component).map_or(1.0, Side::nominal);
        }
    }
    Some(default)
}

/// Every schema row's route home, in schema order.
///
/// Parameters with no row — groups, pages, vendor blobs, text, parametric
/// curves — appear nowhere here, for the same reason they appear in no bag:
/// there is no value of theirs for Lumit to carry.
#[must_use]
pub fn value_routes(plugin: &PluginDescriptor) -> Vec<ValueRoute> {
    let mut routes = Vec::new();
    for param in &plugin.params {
        let rows = rows_of(param);
        let dimension = rows.len();
        for (component, row) in rows.iter().enumerate() {
            routes.push(ValueRoute {
                id: ParamId::new(row.id),
                row: row.id,
                name: param.name.clone(),
                param_type: param.param_type.clone(),
                component,
                dimension,
                share: share_at(&param.props, component),
            });
        }
    }
    routes
}

/// Every parameter the plugin marks secret at describe time, by name: the
/// rows the panel starts without. A plugin hides and shows rows from inside
/// `createInstance` and `instanceChanged` too, so the live set is read when
/// it answers an edit (`Instance::settled`) and `OfxEffectDef::row_state`
/// follows it. The rows stay in the schema either way: a row that starts hidden
/// (spektrafilm's HDR output) has to be there to appear later.
#[must_use]
pub fn secret_names(plugin: &PluginDescriptor) -> BTreeSet<String> {
    plugin
        .params
        .iter()
        .filter(|param| int_at(&param.props, keys::PARAM_SECRET, 0) == Some(1))
        .map(|param| param.name.clone())
        .collect()
}

/// What each parameter sits inside, by name: its parent group, or the page
/// that lists it. A group is in here under its own parent too, which is how
/// a hidden group hides everything down to its last row.
#[must_use]
pub fn owner_names(plugin: &PluginDescriptor) -> BTreeMap<String, String> {
    let mut owners = BTreeMap::new();
    for page in plugin
        .params
        .iter()
        .filter(|param| param.param_type == param_types::PAGE)
    {
        for child in strings(&page.props, keys::PARAM_PAGE_CHILD) {
            owners.entry(child).or_insert_with(|| page.name.clone());
        }
    }
    for param in &plugin.params {
        let parent = string_at(&param.props, keys::PARAM_PARENT, 0).unwrap_or_default();
        if !parent.is_empty() {
            owners.insert(param.name.clone(), parent);
        }
    }
    owners
}

#[derive(Clone, PartialEq, Eq)]
struct Owner {
    /// The parameter name of the group, or the page. The identity, not the
    /// label: two groups may share a label.
    name: String,
    label: String,
    collapsed: bool,
}

/// Every group parameter, as the twirl it becomes.
///
/// A group is a parameter like any other in OFX: its label is the header, and
/// `kOfxParamPropGroupOpen` says whether it starts open. Reading them first is
/// what lets a member name its group by the group's *parameter name* — which
/// is what `kOfxParamPropParent` holds — and still get the group's label drawn.
fn group_owners(params: &[ParamDescription]) -> Vec<Owner> {
    params
        .iter()
        .filter(|param| param.param_type == param_types::GROUP)
        .map(|group| Owner {
            name: group.name.clone(),
            label: label_of(&group.props, &group.name),
            collapsed: int_at(&group.props, keys::PARAM_GROUP_OPEN, 0) == Some(0),
        })
        .collect()
}

fn page_ranks(params: &[ParamDescription]) -> BTreeMap<String, usize> {
    let mut ranks = BTreeMap::new();
    for (rank, page) in params
        .iter()
        .filter(|param| param.param_type == param_types::PAGE)
        .enumerate()
    {
        for child in strings(&page.props, keys::PARAM_PAGE_CHILD) {
            ranks.entry(child).or_insert(rank);
        }
    }
    ranks
}

fn page_owners(params: &[ParamDescription]) -> Vec<(String, Owner)> {
    let mut owners = Vec::new();
    for page in params
        .iter()
        .filter(|param| param.param_type == param_types::PAGE)
    {
        let owner = Owner {
            name: page.name.clone(),
            label: label_of(&page.props, &page.name),
            collapsed: false,
        };
        for child in strings(&page.props, keys::PARAM_PAGE_CHILD) {
            // A page's child list carries layout sentinels as well as names;
            // anything that is not a parameter simply names no parameter.
            owners.push((child, owner.clone()));
        }
    }
    owners
}

/// The group a parameter belongs to: its own group parent if it has one, and
/// otherwise the page that lists it.
fn owner_of(
    param: &ParamDescription,
    groups: &[Owner],
    pages: &[(String, Owner)],
) -> Option<Owner> {
    let parent = string_at(&param.props, keys::PARAM_PARENT, 0).unwrap_or_default();
    if !parent.is_empty() {
        // A parent that names no group is a plugin bug; the row then belongs
        // to nothing, which draws it at the top level rather than losing it.
        return groups.iter().find(|group| group.name == parent).cloned();
    }
    pages
        .iter()
        .find(|(child, _)| *child == param.name)
        .map(|(_, owner)| owner.clone())
}

/// Fill in each group's label and open state from the group parameter itself,
/// then cut the rows into contiguous runs.
///
/// A [`ParamGroup`]'s members must be a contiguous run in schema order, which
/// is how the panel draws them in place. [`schema_of`] has already put each
/// group's rows together, so one group is one run.
fn groups_of(rows: &[ParamSchema], owners: &[Option<Owner>]) -> Vec<ParamGroup> {
    let mut groups: Vec<ParamGroup> = Vec::new();
    let mut run: Vec<&'static str> = Vec::new();
    let mut current: Option<Owner> = None;

    for (row, owner) in rows.iter().zip(owners) {
        if owner.as_ref() != current.as_ref() {
            if let Some(owner) = current.take() {
                groups.push(group(&owner, std::mem::take(&mut run)));
            }
            current = owner.clone();
        }
        if current.is_some() {
            run.push(row.id);
        }
    }
    if let Some(owner) = current {
        groups.push(group(&owner, run));
    }
    groups
}

fn group(owner: &Owner, params: Vec<&'static str>) -> ParamGroup {
    ParamGroup {
        label: leak(&owner.label),
        params: leak_slice(params),
        collapsed: owner.collapsed,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

/// The schema rows one OFX parameter becomes: one for a scalar, two or three
/// for a point, none for the kinds Lumit has no control to draw.
fn rows_of(param: &ParamDescription) -> Vec<ParamSchema> {
    let props = &param.props;
    let label = label_of(props, &param.name);
    let unit = unit_of(props);

    let axes: &[&str] = &["x", "y", "z"];
    let axis_labels: &[&str] = &["X", "Y", "Z"];

    fn spread(
        name: &str,
        label: &str,
        unit: Unit,
        count: usize,
        axes: &[&str],
        axis_labels: &[&str],
        kind: impl Fn(usize) -> ParamKind,
    ) -> Vec<ParamSchema> {
        (0..count)
            .map(|index| ParamSchema {
                id: leak(&format!(
                    "{name}_{}",
                    axes.get(index).copied().unwrap_or("n")
                )),
                label: leak(&format!(
                    "{label} {}",
                    axis_labels.get(index).copied().unwrap_or("")
                )),
                kind: kind(index),
                unit,
            })
            .collect()
    }

    let one = |kind: ParamKind, unit: Unit| {
        vec![ParamSchema {
            id: leak(&param.name),
            label: leak(&label),
            kind,
            unit,
        }]
    };

    match param.param_type.as_str() {
        param_types::DOUBLE => {
            if unit == Unit::Degrees {
                return one(
                    ParamKind::Angle {
                        default: double_at(props, keys::PARAM_DEFAULT, 0).unwrap_or(0.0),
                        dial_step: 1.0,
                    },
                    Unit::Degrees,
                );
            }
            one(double_kind(props, 0), unit)
        }
        param_types::DOUBLE_2D | param_types::DOUBLE_3D => {
            let count = if param.param_type == param_types::DOUBLE_2D {
                2
            } else {
                3
            };
            spread(
                &param.name,
                &label,
                unit,
                count,
                axes,
                axis_labels,
                |index| double_kind(props, index),
            )
        }
        param_types::INTEGER => one(int_kind(props, 0), unit),
        param_types::INTEGER_2D | param_types::INTEGER_3D => {
            let count = if param.param_type == param_types::INTEGER_2D {
                2
            } else {
                3
            };
            spread(
                &param.name,
                &label,
                unit,
                count,
                axes,
                axis_labels,
                |index| int_kind(props, index),
            )
        }
        param_types::BOOLEAN => one(
            ParamKind::Bool {
                default: int_at(props, keys::PARAM_DEFAULT, 0).unwrap_or(0) != 0,
            },
            Unit::Raw,
        ),
        param_types::CHOICE => {
            let options: Vec<&'static str> = strings(props, keys::PARAM_CHOICE_OPTION)
                .iter()
                .map(|option| leak(option))
                .collect();
            one(
                ParamKind::Choice {
                    options: leak_slice(options),
                    default: u32::try_from(int_at(props, keys::PARAM_DEFAULT, 0).unwrap_or(0))
                        .unwrap_or(0),
                    dividers_after: &[],
                },
                Unit::Raw,
            )
        }
        param_types::RGB | param_types::RGBA => {
            let channel = |index: usize, fallback: f64| {
                double_at(props, keys::PARAM_DEFAULT, index).unwrap_or(fallback)
            };
            let alpha = if param.param_type == param_types::RGBA {
                channel(3, 1.0)
            } else {
                1.0
            };
            one(
                ParamKind::Colour {
                    default: [channel(0, 0.0), channel(1, 0.0), channel(2, 0.0), alpha],
                    range: (
                        double_at(props, keys::PARAM_MIN, 0)
                            .filter(|value| value.is_finite() && *value > -1e30)
                            .unwrap_or(0.0),
                        double_at(props, keys::PARAM_MAX, 0)
                            .filter(|value| value.is_finite() && *value < 1e30)
                            .unwrap_or(1.0),
                    ),
                },
                Unit::Raw,
            )
        }
        param_types::STRING if string_is_path(props) => one(
            ParamKind::File {
                filter: &[],
                filter_name: "All files",
            },
            Unit::Raw,
        ),
        param_types::PUSH_BUTTON => one(ParamKind::Action, Unit::Raw),
        // Group and page are layout, not values; custom is an opaque vendor
        // blob (docs/12 §2.2); a string that is not a path is text, and Lumit
        // has no text row; parametric is a function rather than the control
        // points Lumit's curve is made of.
        _ => Vec::new(),
    }
}

pub(crate) fn string_is_path(props: &PropertySet) -> bool {
    let mode = string_at(props, keys::PARAM_STRING_MODE, 0).unwrap_or_default();
    mode == string_modes::FILE_PATH || mode == string_modes::DIRECTORY_PATH
}

/// A double component's kind: the slider is the plugin's display range, the
/// hard bounds are its real ones, and a bound at the type's own extreme is no
/// bound at all.
fn double_kind(props: &PropertySet, index: usize) -> ParamKind {
    let default = double_at(props, keys::PARAM_DEFAULT, index).unwrap_or(0.0)
        * share_at(props, index).map_or(1.0, Side::nominal);
    let hard = (
        double_at(props, keys::PARAM_MIN, index)
            .filter(|value| value.is_finite() && *value > -1e30),
        double_at(props, keys::PARAM_MAX, index).filter(|value| value.is_finite() && *value < 1e30),
    );
    let slider = (
        double_at(props, keys::PARAM_DISPLAY_MIN, index).unwrap_or(hard.0.unwrap_or(0.0)),
        double_at(props, keys::PARAM_DISPLAY_MAX, index).unwrap_or(hard.1.unwrap_or(1.0)),
    );
    ParamKind::Float {
        default,
        slider,
        hard,
    }
}

fn int_kind(props: &PropertySet, index: usize) -> ParamKind {
    let default = i64::from(int_at(props, keys::PARAM_DEFAULT, index).unwrap_or(0));
    let hard = (
        int_at(props, keys::PARAM_MIN, index)
            .filter(|value| *value != i32::MIN && *value != -i32::MAX)
            .map(i64::from),
        int_at(props, keys::PARAM_MAX, index)
            .filter(|value| *value != i32::MAX)
            .map(i64::from),
    );
    let slider = (
        int_at(props, keys::PARAM_DISPLAY_MIN, index).map_or(hard.0.unwrap_or(0), i64::from),
        int_at(props, keys::PARAM_DISPLAY_MAX, index).map_or(hard.1.unwrap_or(100), i64::from),
    );
    ParamKind::Int {
        default,
        slider,
        hard,
    }
}

fn unit_of(props: &PropertySet) -> Unit {
    match string_at(props, keys::PARAM_DOUBLE_TYPE, 0)
        .unwrap_or_default()
        .as_str()
    {
        double_types::ANGLE => Unit::Degrees,
        double_types::X
        | double_types::X_ABSOLUTE
        | double_types::Y
        | double_types::Y_ABSOLUTE
        | double_types::XY
        | double_types::XY_ABSOLUTE => Unit::Px,
        double_types::NORMALISED_X => Unit::FrameWidth,
        double_types::NORMALISED_Y => Unit::FrameHeight,
        _ => Unit::Raw,
    }
}

fn label_of(props: &PropertySet, name: &str) -> String {
    for key in [keys::LABEL, keys::LONG_LABEL, keys::SHORT_LABEL] {
        if let Ok(text) = props.get_string(key, 0) {
            let text = text.to_string_lossy();
            if !text.is_empty() {
                return text.into_owned();
            }
        }
    }
    name.to_owned()
}

fn double_at(props: &PropertySet, key: &str, index: usize) -> Option<f64> {
    props.get_double(key, index).ok()
}

fn int_at(props: &PropertySet, key: &str, index: usize) -> Option<i32> {
    props.get_int(key, index).ok()
}

fn string_at(props: &PropertySet, key: &str, index: usize) -> Option<String> {
    props
        .get_string(key, index)
        .ok()
        .map(|text| text.to_string_lossy().into_owned())
}

fn strings(props: &PropertySet, key: &str) -> Vec<String> {
    match props.get(key) {
        Ok(PropValue::String(values)) => values
            .iter()
            .map(|value| value.to_string_lossy().into_owned())
            .collect(),
        _ => Vec::new(),
    }
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

fn leak_slice<T>(values: Vec<T>) -> &'static [T] {
    Box::leak(values.into_boxed_slice())
}
