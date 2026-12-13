//! A described plugin, turned into the declaration a built-in effect carries.
//!
//! # In plain terms
//!
//! Lumit's own effects are declared once, in a struct that says what the effect
//! is called, what family it belongs to and what its controls are
//! (docs/impl/effect-registry.md). Everything downstream — the Add-effect menu,
//! Effect controls, keyframes, expressions — reads that one declaration. A CLAP
//! plugin has just told us the same facts in CLAP's words. This module writes
//! them in Lumit's, so an audio plugin's Threshold keyframes exactly as a
//! built-in's Radius does. "The stack is the rack": there is no separate audio
//! effect list to write a second kind of declaration for
//! (docs/impl/audio-plugins.md §2).
//!
//! # The mapping decisions, written down once
//!
//! * **The row id is the plugin's own parameter id, spelled `p<number>`.**
//!   Both standards' stable key is a `u32`, not a name — plugins rename knobs across
//!   versions and reorder them freely, and §4 is explicit that the id is the
//!   key and the index never is. So `p1234` is what the project file stores
//!   and what an expression addresses. It is not pretty. The alternative —
//!   deriving the id from the name — is a saved project silently losing a
//!   keyframed value the first time a vendor rewords a label, which is worse
//!   than ugly.
//! * **Every parameter is one row.** Neither standard has vectors: a knob is a
//!   `double` between a minimum and a maximum, so nothing spreads into `_x`/`_y`
//!   the way an OFX 2-D parameter does. VST3's own values are normalised nought
//!   to one, but the range this sees is the **plain** one the controller
//!   converts to, because a plain number is what a person reads and keyframes
//!   (docs/impl/audio-plugins.md §4).
//! * **A closed range is a [`ParamKind::Slider`].** CLAP's minimum and maximum
//!   are the only legal values a parameter has, which is exactly what a Slider
//!   declares — a Float would offer a box to type a number the plugin will
//!   clamp. A **stepped** parameter is an [`ParamKind::Int`], and a stepped one
//!   whose whole range is nought to one is a [`ParamKind::Bool`], which is what
//!   a CLAP switch is.
//! * **[`Unit::Raw`], always.** CLAP carries no unit metadata at all — a
//!   parameter's units live in its `value_to_text`, which is prose for a
//!   readout rather than a dimension the resolve step could rescale. Declaring
//!   a wrong unit would be worse than declaring none.
//! * **Hidden, read-only, bypass and non-automatable parameters get no rows**
//!   (§4). They live in the state blob, which is round-tripped whole.
//! * **The plugin's `module` path becomes the panel's groups**: a run of
//!   parameters sharing a module is a run of rows behind one twirl, the way an
//!   OFX group is.
//! * **Traits.** `cost = Heavy`, because a plugin is somebody else's code and
//!   the degradation ordering should give it up first; `roi = FullFrame` and
//!   `temporal = [0]`, because an audio effect touches no picture at all and a
//!   claim about frames would be a claim about something it never sees. No
//!   matte row: a plugin's rows are its own.
//!

use lumit_core::fx::{
    params::{ParamId, Unit},
    schema::{
        CostClass, EffectTraits, FxCategory, MatteRole, ParamKind, Parameter, PluginGroup,
        PluginSchema, Roi,
    },
};

use crate::describe::{ParamDescription, PluginDescriptor, Rejection};

/// The catalogue name prefix a **CLAP** plugin's effect answers to — spelled
/// once, in the engine, so the crate that mints the name and the walks that
/// read it cannot drift. VST3's is beside it and
/// [`Abi::prefix`](crate::abi::Abi::prefix) chooses between them.
pub const MATCH_PREFIX: &str = lumit_core::fx::builtins::CLAP_MATCH_PREFIX;

/// The name one described plugin's effect answers to: its standard's prefix and
/// its own identifier.
///
/// One function, so the scan that offers the effect and the schema that declares
/// it cannot spell the same name two ways.
#[must_use]
pub fn match_name(plugin: &PluginDescriptor) -> String {
    format!("{}{}", plugin.abi.prefix(), plugin.id)
}

#[must_use]
pub fn row_id(param: &ParamDescription) -> String {
    format!("p{}", param.id)
}

/// One schema row's way **back** to the CLAP parameter it came from.
///
/// The trip out is [`schema_of`]; the trip home is this. A resolved bag is
/// keyed by [`ParamId`] hashes and the names are gone, so the routes are worked
/// out once, from the same enumeration that minted the rows, and nothing has to
/// guess at the reverse of the spelling rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueRoute {
    pub index: usize,
    pub id: ParamId,
    pub row: String,
    pub param: u32,
}

/// Every schema row's route home, in schema order.
///
/// Parameters with no row — hidden, read-only, bypass, non-automatable —
/// appear nowhere here, for the same reason they appear in no bag: there is no
/// value of theirs for Lumit to carry.
#[must_use]
pub fn value_routes(plugin: &PluginDescriptor) -> Vec<ValueRoute> {
    plugin
        .rows()
        .enumerate()
        .map(|(index, param)| {
            let row = row_id(param);
            ValueRoute {
                index,
                id: ParamId::new(&row),
                row,
                param: param.id,
            }
        })
        .collect()
}

/// Turn a described plugin into the declaration Lumit's own effects carry.
///
/// # Errors
///
/// [`Rejection::DuplicateParamId`] if two rows would land on the same
/// [`ParamId`]. CLAP ids are unique by contract, so this is a plugin bug rather
/// than an expected shape — but it is a plugin bug that would otherwise show up
/// as one control quietly driving another.
pub fn schema_of(plugin: &PluginDescriptor) -> Result<PluginSchema, Rejection> {
    validate(plugin)?;
    let mut params = Vec::new();
    let mut groups = Vec::<PluginGroup>::new();
    let mut owner = "";
    for param in plugin.rows() {
        let id = row_id(param);
        if param.module != owner {
            owner = &param.module;
            if !owner.is_empty() {
                groups.push(PluginGroup {
                    label: owner.rsplit('/').next().unwrap_or(owner).to_owned(),
                    params: Vec::new(),
                    collapsed: false,
                    visible_when: None,
                    visible_when_lens_elements: None,
                });
            }
        }
        if !owner.is_empty() {
            if let Some(group) = groups.last_mut() {
                group.params.push(id.clone());
            }
        }
        params.push(Parameter {
            id,
            label: label_of(param),
            kind: kind_of(param),
            unit: Unit::Raw,
        });
    }
    Ok(PluginSchema {
        match_name: match_name(plugin),
        label: plugin.label.clone(),
        version: major_of(&plugin.version),
        category: FxCategory::Audio,
        traits: EffectTraits {
            cost: CostClass::Heavy,
            roi: Roi::FullFrame,
            temporal: &[0],
            premultiplied: true,
            seeded: false,
            beat_input: false,
        },
        params,
        groups,
        enabled_when: &[],
        matte: MatteRole::None,
    })
}

fn label_of(param: &ParamDescription) -> String {
    if param.name.trim().is_empty() {
        format!("Parameter {}", param.id)
    } else {
        param.name.clone()
    }
}

fn kind_of(param: &ParamDescription) -> ParamKind {
    let (min, max, default) = (param.min, param.max, param.default);
    if !min.is_finite() || !max.is_finite() || max <= min {
        // A plugin that declares no usable range gets an unbounded number
        // rather than a slider with no travel. Not a rejection: the parameter
        // still works, it just cannot be dragged between two ends.
        return ParamKind::Float {
            default: if default.is_finite() { default } else { 0.0 },
            slider: (0.0, 1.0),
            hard: (None, None),
        };
    }
    let default = default.clamp(min, max);
    if param.stepped() {
        if min == 0.0 && max == 1.0 {
            return ParamKind::Bool {
                default: default >= 0.5,
            };
        }
        let low = min as i64;
        let high = max as i64;
        return ParamKind::Int {
            default: default as i64,
            slider: (low, high),
            hard: (Some(low), Some(high)),
        };
    }
    ParamKind::Slider {
        default,
        range: (min, max),
        // Neither standard says a parameter is logarithmic, so a plugin's row
        // is drawn as the plugin describes it: linear travel over its range.
        log: false,
    }
}

fn major_of(version: &str) -> u32 {
    version
        .split(['.', '-', ' '])
        .next()
        .and_then(|head| head.parse::<u32>().ok())
        .unwrap_or(1)
}

pub(crate) fn validate(plugin: &PluginDescriptor) -> Result<(), Rejection> {
    let mut ids = std::collections::BTreeMap::new();
    for row in plugin.rows() {
        let text = row_id(row);
        if let Some(first) = ids.insert(ParamId::new(&text), text) {
            return Err(Rejection::DuplicateParamId {
                first,
                second: row_id(row),
            });
        }
    }
    Ok(())
}
