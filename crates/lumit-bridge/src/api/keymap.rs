//! The remappable keymap: the table Settings → Keymap draws, and the lookup
//! every keypress goes through (docs/07-UI-SPEC.md §15).
//!
//! # In plain terms
//!
//! A *chord* is a key with its modifiers — `Space`, `Mod+D`, `Shift+F3`. A
//! *context* is where you are: the whole app, or one focused panel. A *binding*
//! ties a chord in a context to an *action*, named by a stable string like
//! `"playback.toggle"`. Pressing a key asks [`keymap_lookup`] which action that
//! chord means where you are, and the frontend runs it.
//!
//! **Why the model lives here and not in Dart.** Everything that has to be
//! *decided* — what a chord means, whether the focused panel outranks the
//! app-wide binding, whether two bindings clash, what the shareable file says —
//! is a rule, and rules live in the engine. The frontend turns a real
//! key event into chord text, draws the table, and forwards the edits. It holds
//! no opinion about any of it. `lumit-keymap` is the crate that knows; this
//! module is its window.
//!
//! **Where it is kept.** In memory here for the session, behind one lock. The
//! *file* is the frontend's, because a keymap is machine-local settings and the
//! frontend already owns that file (the workspace JSON): [`keymap_to_json`]
//! hands out the whole map as text and [`keymap_from_json`] takes it back, and
//! Dart never looks inside the string it stored. Same split as the shareable
//! export a user mails to a friend — one format, two reasons to write it.

use flutter_rust_bridge::frb;
use lumit_keymap::{
    ActionId, Chord, HandleModifier, KeyContext, Keymap, WheelAction, WheelModifier,
};
use std::sync::{Mutex, OnceLock};

use crate::api::BridgeError;

const HIDDEN: &str = "portfolio.open";

/// Where a binding is live. Mirrors `lumit_keymap::KeyContext` across the seam.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeKeyContext {
    Global,
    Tools,
    Project,
    Timeline,
    Viewer,
    Graph,
    Nodes,
    Panels,
    Effects,
    Cut,
    Captions,
    Transcript,
    Colour,
    /// The Mixer, where keys act on the picked strips.
    Mixer,
}

impl From<BridgeKeyContext> for KeyContext {
    fn from(c: BridgeKeyContext) -> Self {
        match c {
            BridgeKeyContext::Global => KeyContext::Global,
            BridgeKeyContext::Tools => KeyContext::Tools,
            BridgeKeyContext::Project => KeyContext::Project,
            BridgeKeyContext::Timeline => KeyContext::Timeline,
            BridgeKeyContext::Viewer => KeyContext::Viewer,
            BridgeKeyContext::Graph => KeyContext::Graph,
            BridgeKeyContext::Nodes => KeyContext::Nodes,
            BridgeKeyContext::Panels => KeyContext::Panels,
            BridgeKeyContext::Effects => KeyContext::Effects,
            BridgeKeyContext::Cut => KeyContext::Cut,
            BridgeKeyContext::Captions => KeyContext::Captions,
            BridgeKeyContext::Transcript => KeyContext::Transcript,
            BridgeKeyContext::Colour => KeyContext::Colour,
            BridgeKeyContext::Mixer => KeyContext::Mixer,
        }
    }
}

impl From<KeyContext> for BridgeKeyContext {
    fn from(c: KeyContext) -> Self {
        match c {
            KeyContext::Global => BridgeKeyContext::Global,
            KeyContext::Tools => BridgeKeyContext::Tools,
            KeyContext::Project => BridgeKeyContext::Project,
            KeyContext::Timeline => BridgeKeyContext::Timeline,
            KeyContext::Viewer => BridgeKeyContext::Viewer,
            KeyContext::Graph => BridgeKeyContext::Graph,
            KeyContext::Nodes => BridgeKeyContext::Nodes,
            KeyContext::Panels => BridgeKeyContext::Panels,
            KeyContext::Effects => BridgeKeyContext::Effects,
            KeyContext::Cut => BridgeKeyContext::Cut,
            KeyContext::Captions => BridgeKeyContext::Captions,
            KeyContext::Transcript => BridgeKeyContext::Transcript,
            KeyContext::Colour => BridgeKeyContext::Colour,
            KeyContext::Mixer => BridgeKeyContext::Mixer,
        }
    }
}

/// One row of the Settings → Keymap table: what the action is called, what it
/// is called internally, and the chord that runs it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeKeyBinding {
    pub context: BridgeKeyContext,
    /// The stable id, e.g. `"playback.toggle"` — what the frontend switches on.
    pub action: String,
    /// What the table shows in its left-hand column, e.g. "Play or pause".
    pub description: String,
    /// The chord in its canonical text form, e.g. `"Mod+Shift+P"`. Empty when
    /// the action is currently unbound, which is a state the table shows
    /// rather than hides. One chord per row — no shipped action carries two,
    /// so a list here would be structure with nothing to hold.
    pub chord: String,
    /// The chord Lumit ships it with, empty when it ships unbound: what the
    /// row's Reset puts back, so the page can mark a row that differs.
    pub stock: String,
}

/// One context's worth of rows, with the heading to put above them — the shape
/// the settings page draws top to bottom.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeKeymapGroup {
    pub context: BridgeKeyContext,
    /// The heading, e.g. "Timeline" or "Anywhere".
    pub label: String,
    pub bindings: Vec<BridgeKeyBinding>,
}

/// One chord that could fire more than one action where both are live — what
/// the page warns about, and what the user resolves by rebinding one of them.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeKeyConflict {
    pub chord: String,
    /// The competing actions, already described for display.
    pub actions: Vec<String>,
}

/// One chord a panel takes over from an app-wide binding.
///
/// **Not a clash.** The focused panel gets first refusal and the app-wide
/// binding is the fallback, so the chord runs exactly one action and which one
/// is never in doubt. It is reported because the app-wide meaning does stop
/// working in that one panel, and somebody reading their keymap should be able
/// to see that rather than discover it by pressing the key.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeKeyShadow {
    pub chord: String,
    /// Where the takeover applies, e.g. "Timeline".
    pub context: String,
    /// What the chord does there, described for display.
    pub action: String,
    /// What it does everywhere else.
    pub shadowed: String,
}

/// Which shipped keymap to load wholesale.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeKeymapPreset {
    /// Lumit's own defaults (docs/07 §15).
    Lumit,
    /// The After Effects muscle-memory alternate.
    AfterEffects,
    /// The Vegas Pro muscle-memory alternate.
    Vegas,
}

/// The session's keymap. One window means one keymap, and every call here is a
/// handful of string comparisons, so a plain mutex is the whole story — it is
/// never held across a render, an await or the document lock.
static KEYMAP: OnceLock<Mutex<Keymap>> = OnceLock::new();

/// Run `f` against the session keymap, starting from the shipped default the
/// first time. A poisoned lock is recovered rather than propagated: a keymap is
/// settings, and losing every shortcut because some other call panicked would
/// be a far worse outcome than carrying on with the map as it stands.
#[frb(ignore)]
fn with_keymap<R>(f: impl FnOnce(&mut Keymap) -> R) -> R {
    let mutex = KEYMAP.get_or_init(|| Mutex::new(lumit_keymap::defaults::default_keymap()));
    let mut guard = mutex.lock().unwrap_or_else(|poison| poison.into_inner());
    f(&mut guard)
}

#[frb(ignore)]
fn row(km: &Keymap, stock: &Keymap, context: KeyContext, action: &ActionId) -> BridgeKeyBinding {
    let chord = |map: &Keymap| {
        map.binding_for(context, action)
            .map(ToString::to_string)
            .unwrap_or_default()
    };
    BridgeKeyBinding {
        context: context.into(),
        action: action.0.clone(),
        description: action.description(),
        chord: chord(km),
        stock: chord(stock),
    }
}

/// Every binding, grouped by context in the order the page lists them — the
/// whole table in one call.
///
/// Rebuilt from the map each time rather than cached: it is a few hundred short
/// strings, it is read once when the page opens and once per edit, and a cache
/// here would be one more thing that can disagree with the truth.
#[frb(sync)]
#[must_use]
pub fn keymap_groups() -> Vec<BridgeKeymapGroup> {
    let defaults = lumit_keymap::defaults::default_keymap();
    with_keymap(|km| {
        KeyContext::ALL
            .iter()
            .map(|context| {
                // One row per action in this context, in the map's own order,
                // which is the order docs/07 §15 lists them. Then any it has
                // lost the key to, from the defaults or left unbound: a row
                // that goes when its chord is taken can never be given one
                // again.
                let mut actions: Vec<ActionId> = Vec::new();
                let known = km
                    .bindings
                    .iter()
                    .chain(&defaults.bindings)
                    .map(|b| (b.context, &b.action))
                    .chain(km.unbound.iter().map(|(c, a)| (*c, a)));
                for (c, action) in known {
                    if c == *context && action.0 != HIDDEN && !actions.contains(action) {
                        actions.push(action.clone());
                    }
                }
                BridgeKeymapGroup {
                    context: (*context).into(),
                    label: context.label().to_string(),
                    bindings: actions
                        .iter()
                        .map(|a| row(km, &defaults, *context, a))
                        .collect(),
                }
            })
            .filter(|g| !g.bindings.is_empty())
            .collect()
    })
}

/// The rows matching `query` across every context — the search box above the
/// table. An empty query matches everything.
#[frb(sync)]
#[must_use]
pub fn keymap_search(query: String) -> Vec<BridgeKeyBinding> {
    let defaults = lumit_keymap::defaults::default_keymap();
    with_keymap(|km| {
        km.search(&query)
            .into_iter()
            .filter(|b| b.action.0 != HIDDEN)
            .map(|b| BridgeKeyBinding {
                context: b.context.into(),
                action: b.action.0.clone(),
                description: b.action.description(),
                chord: b.chord.to_string(),
                stock: defaults
                    .binding_for(b.context, &b.action)
                    .map(ToString::to_string)
                    .unwrap_or_default(),
            })
            .collect()
    })
}

/// Every chord that could fire two actions at once, described for display.
/// Empty when the keymap is unambiguous, which is the shipped state.
#[frb(sync)]
#[must_use]
pub fn keymap_conflicts() -> Vec<BridgeKeyConflict> {
    with_keymap(|km| {
        km.conflicts()
            .into_iter()
            .map(|c| BridgeKeyConflict {
                chord: c.chord.to_string(),
                actions: c.actions.iter().map(ActionId::description).collect(),
            })
            .collect()
    })
}

/// Every chord a panel takes over from an app-wide binding, described for
/// display. Said out loud beside the table rather than flagged as
/// something to fix — the shipped default carries one on purpose (`L`).
#[frb(sync)]
#[must_use]
pub fn keymap_shadows() -> Vec<BridgeKeyShadow> {
    with_keymap(|km| {
        km.shadows()
            .into_iter()
            .map(|s| BridgeKeyShadow {
                chord: s.chord.to_string(),
                context: s.context.label().to_string(),
                action: s.action.description(),
                shadowed: s.shadowed.description(),
            })
            .collect()
    })
}

/// What `chord` does while `context` is focused, or `None` for nothing bound.
///
/// This is the dispatch path: every keypress the frontend sees becomes chord
/// text and comes through here. Sync and lock-light for that reason — it is a
/// linear scan of a few hundred bindings, which is nothing beside the frame it
/// happens in, and it must never be the reason a keypress feels late.
#[frb(sync)]
#[must_use]
pub fn keymap_lookup(context: BridgeKeyContext, chord: String) -> Option<String> {
    let Ok(parsed) = chord.parse::<Chord>() else {
        return None;
    };
    with_keymap(|km| km.lookup(context.into(), &parsed).map(|a| a.0.clone()))
}

/// Point an action at a new chord, and hand back the table as it now stands.
///
/// Rejects only chord text that is not a chord; a chord another action already
/// holds is accepted deliberately, because refusing it would make swapping two
/// actions' keys impossible. Within one context the previous owner is left
/// unbound and its row goes blank; a panel-scoped binding taking an app-wide
/// chord leaves both alive, the panel's winning where it is focused, and
/// [`keymap_shadows`] says so.
pub fn keymap_rebind(
    context: BridgeKeyContext,
    action: String,
    chord: String,
) -> Result<Vec<BridgeKeymapGroup>, BridgeError> {
    let parsed = chord
        .parse::<Chord>()
        .map_err(|e| BridgeError::InvalidKeyChord(e.to_string()))?;
    with_keymap(|km| km.rebind_action(context.into(), &ActionId(action), parsed));
    Ok(keymap_groups())
}

/// Leave an action with no chord at all, and hand back the table.
pub fn keymap_unbind(context: BridgeKeyContext, action: String) -> Vec<BridgeKeymapGroup> {
    let action = ActionId(action);
    let context: KeyContext = context.into();
    with_keymap(|km| km.unbind_action(context, &action));
    keymap_groups()
}

/// Put one action back to the chords the shipped default gives it, and hand
/// back the table. Nothing else in the map is touched — this is the per-row
/// reset, not [`keymap_load_preset`]. Always the Lumit default: "reset" on a
/// settings row means "what the app ships with", whichever preset was loaded
/// since.
pub fn keymap_reset_binding(context: BridgeKeyContext, action: String) -> Vec<BridgeKeymapGroup> {
    let action = ActionId(action);
    let ctx: KeyContext = context.into();
    let mut chords = lumit_keymap::defaults::default_keymap()
        .bindings
        .into_iter()
        .filter(|b| b.context == ctx && b.action == action)
        .map(|b| b.chord);
    match chords.next() {
        Some(chord) => with_keymap(|km| {
            km.rebind_action(ctx, &action, chord);
            for chord in chords {
                km.bind(ctx, chord, action.clone());
            }
        }),
        // The default does not bind it, so "reset" means unbound.
        None => return keymap_unbind(context, action.0),
    }
    keymap_groups()
}

/// Replace the whole keymap with a shipped preset, and hand back the table.
pub fn keymap_load_preset(preset: BridgeKeymapPreset) -> Vec<BridgeKeymapGroup> {
    let shipped = preset_map(preset);
    with_keymap(|km| *km = shipped);
    keymap_groups()
}

pub fn keymap_load_earlier() -> Vec<BridgeKeymapGroup> {
    with_keymap(|km| *km = lumit_keymap::defaults::earlier_keymap());
    keymap_groups()
}

#[frb(ignore)]
fn preset_map(preset: BridgeKeymapPreset) -> Keymap {
    match preset {
        BridgeKeymapPreset::Lumit => lumit_keymap::defaults::default_keymap(),
        BridgeKeymapPreset::AfterEffects => lumit_keymap::defaults::after_effects_preset(),
        BridgeKeymapPreset::Vegas => lumit_keymap::defaults::vegas_preset(),
    }
}

/// Something the scroll wheel does with a modifier held. Mirrors
/// `lumit_keymap::WheelAction`.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeWheelAction {
    ZoomTime,
    ScrollSideways,
    ZoomValues,
    DropperSample,
    CameraDolly,
}

/// A modifier held with the wheel. Ctrl is the Control key on every platform.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeWheelModifier {
    Ctrl,
    Alt,
    Shift,
    Bare,
}

/// One row of the Scroll wheel section.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeWheelBinding {
    pub action: BridgeWheelAction,
    pub modifier: BridgeWheelModifier,
}

#[frb(ignore)]
fn wheel_action(action: BridgeWheelAction) -> WheelAction {
    match action {
        BridgeWheelAction::ZoomTime => WheelAction::ZoomTime,
        BridgeWheelAction::ScrollSideways => WheelAction::ScrollSideways,
        BridgeWheelAction::ZoomValues => WheelAction::ZoomValues,
        BridgeWheelAction::DropperSample => WheelAction::DropperSample,
        BridgeWheelAction::CameraDolly => WheelAction::CameraDolly,
    }
}

/// Every wheel action with its modifier, in the order Settings lists them.
#[frb(sync)]
#[must_use]
pub fn keymap_wheel() -> Vec<BridgeWheelBinding> {
    let actions = [
        BridgeWheelAction::ZoomTime,
        BridgeWheelAction::ScrollSideways,
        BridgeWheelAction::ZoomValues,
        BridgeWheelAction::DropperSample,
        BridgeWheelAction::CameraDolly,
    ];
    with_keymap(|km| {
        actions
            .into_iter()
            .map(|action| BridgeWheelBinding {
                action,
                modifier: match km.wheel.modifier(wheel_action(action)) {
                    WheelModifier::Ctrl => BridgeWheelModifier::Ctrl,
                    WheelModifier::Alt => BridgeWheelModifier::Alt,
                    WheelModifier::Shift => BridgeWheelModifier::Shift,
                    WheelModifier::Bare => BridgeWheelModifier::Bare,
                },
            })
            .collect()
    })
}

/// Give a wheel action a new modifier and hand back the section. Anything in the
/// same panel already on that modifier swaps onto the old one.
pub fn keymap_set_wheel(
    action: BridgeWheelAction,
    modifier: BridgeWheelModifier,
) -> Vec<BridgeWheelBinding> {
    let modifier = match modifier {
        BridgeWheelModifier::Ctrl => WheelModifier::Ctrl,
        BridgeWheelModifier::Alt => WheelModifier::Alt,
        BridgeWheelModifier::Shift => WheelModifier::Shift,
        BridgeWheelModifier::Bare => WheelModifier::Bare,
    };
    with_keymap(|km| km.wheel.set(wheel_action(action), modifier));
    keymap_wheel()
}

/// A modifier held as a handle drag begins in the Graph editor. Mirrors
/// `lumit_keymap::HandleModifier`.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeHandleModifier {
    Alt,
    Ctrl,
}

/// The modifier that breaks or joins a keyframe's handles as a drag begins.
#[frb(sync)]
#[must_use]
pub fn keymap_break_handles() -> BridgeHandleModifier {
    with_keymap(|km| match km.break_handles {
        HandleModifier::Alt => BridgeHandleModifier::Alt,
        HandleModifier::Ctrl => BridgeHandleModifier::Ctrl,
    })
}

/// Choose the modifier that breaks or joins handles and hand back what is set.
pub fn keymap_set_break_handles(modifier: BridgeHandleModifier) -> BridgeHandleModifier {
    with_keymap(|km| {
        km.break_handles = match modifier {
            BridgeHandleModifier::Alt => HandleModifier::Alt,
            BridgeHandleModifier::Ctrl => HandleModifier::Ctrl,
        };
    });
    keymap_break_handles()
}

/// The whole keymap as JSON — what the frontend stores between sessions and
/// what "Export keymap…" writes to a file the user can share. One format for
/// both, so a keymap that survives a restart is the same keymap that travels.
#[frb(sync)]
#[must_use]
pub fn keymap_to_json() -> String {
    with_keymap(|km| serde_json::to_string_pretty(km).unwrap_or_else(|_| String::from("{}")))
}

/// Take a keymap back from JSON — a restored session, or an imported file — and
/// hand back the table.
///
/// Rejects anything that is not a keymap rather than half-applying it, so a
/// corrupt stored blob or somebody else's JSON leaves the current map alone.
///
/// **Laid over the shipped defaults, not swapped for them**. A file
/// only knows the actions that existed when it was written, and it used to
/// replace the map whole — so every action added since was left with no chord
/// at all for anyone who had ever saved a keymap. That is how `Ctrl+C` came to
/// do nothing in a build whose every test passed. An action the file names
/// keeps the file's chord and an action it deliberately unbound stays unbound;
/// only the ones it never heard of take their default.
pub fn keymap_from_json(json: String) -> Result<Vec<BridgeKeymapGroup>, BridgeError> {
    let parsed: Keymap =
        serde_json::from_str(&json).map_err(|e| BridgeError::InvalidKeymapFile(e.to_string()))?;
    if parsed.bindings.is_empty() {
        return Err(BridgeError::InvalidKeymapFile(
            "the file holds no bindings".to_string(),
        ));
    }
    with_keymap(|km| *km = lumit_keymap::defaults::with_new_defaults(parsed));
    Ok(keymap_groups())
}

/// What reading an After Effects shortcut file gave the keymap.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeAfterEffectsKeymap {
    /// The table as it now stands.
    pub groups: Vec<BridgeKeymapGroup>,
    /// How many actions took their keys from the file.
    pub actions: u32,
}

/// Take the shortcuts from an After Effects shortcut file, the `.txt` it keeps
/// in its `aeks` folder, and hand back the table.
///
/// Laid over the After Effects preset, so an action the file has no command
/// for keeps the preset's chord. Text with no After Effects command in it is
/// refused and the current map is left alone.
pub fn keymap_import_after_effects(text: String) -> Result<BridgeAfterEffectsKeymap, BridgeError> {
    let import = lumit_keymap::after_effects::import_after_effects_shortcuts(&text)
        .map_err(|e| BridgeError::InvalidKeymapFile(e.to_string()))?;
    // The file says which keys do what. The modifiers for the wheel and for
    // breaking handles are not in it, and stay as they were set.
    with_keymap(|km| {
        let was = std::mem::replace(km, import.keymap);
        km.wheel = was.wheel;
        km.break_handles = was.break_handles;
    });
    Ok(BridgeAfterEffectsKeymap {
        groups: keymap_groups(),
        actions: u32::try_from(import.actions).unwrap_or(u32::MAX),
    })
}
