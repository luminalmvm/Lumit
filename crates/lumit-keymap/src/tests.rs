#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::defaults::*;
use super::*;

fn chord(s: &str) -> Chord {
    s.parse().unwrap()
}

#[test]
fn chords_parse_case_and_order_insensitively_and_round_trip() {
    assert_eq!(chord("mod+shift+d"), chord("Shift+Mod+D"));
    assert_eq!(chord("Ctrl+D"), chord("Cmd+D"));
    assert_eq!(chord("Ctrl+D"), chord("Mod+D"));
    let shift_key = chord("Shift");
    assert!(!shift_key.mods.shift && shift_key.key == "Shift");
    for s in [
        "Space",
        "Mod+D",
        "Shift+F3",
        "Mod+Alt+Shift+K",
        "=",
        "+",
        "Shift++",
        "Numpad 1",
    ] {
        let c = chord(s);
        assert_eq!(chord(&c.to_string()), c, "round-trip failed for {s}");
    }
    assert_eq!("".parse::<Chord>(), Err(ChordError::Empty));
    assert!(matches!(
        "Hyper+A".parse::<Chord>(),
        Err(ChordError::UnknownModifier(_))
    ));
}

#[test]
fn conflicts_flag_same_context_and_global_overlap_but_not_disjoint_contexts() {
    let mut km = Keymap::default();
    km.bind(KeyContext::Timeline, chord("Mod+E"), "a".into());
    // bind() replaces the exact (context, chord), so push a second directly.
    km.bindings.push(Binding {
        context: KeyContext::Timeline,
        chord: chord("Mod+E"),
        action: "b".into(),
    });
    assert_eq!(km.conflicts().len(), 1);

    let mut km = Keymap::default();
    km.bind(KeyContext::Global, chord("G"), "global".into());
    km.bind(KeyContext::Timeline, chord("G"), "timeline".into());
    assert!(km.conflicts().is_empty());
    let shadows = km.shadows();
    assert_eq!(shadows.len(), 1);
    assert_eq!(shadows[0].context, KeyContext::Timeline);
    assert_eq!(shadows[0].action, ActionId::from("timeline"));
    assert_eq!(shadows[0].shadowed, ActionId::from("global"));
    assert_eq!(
        km.lookup(KeyContext::Timeline, &chord("G")),
        Some(&ActionId::from("timeline"))
    );
    assert_eq!(
        km.lookup(KeyContext::Viewer, &chord("G")),
        Some(&ActionId::from("global"))
    );

    let mut km = Keymap::default();
    km.bind(KeyContext::Timeline, chord("H"), "timeline".into());
    km.bind(KeyContext::Viewer, chord("H"), "viewer".into());
    assert!(km.conflicts().is_empty());

    let mut km = Keymap::default();
    km.bind(KeyContext::Global, chord("Mod+S"), "file.save".into());
    km.bind(KeyContext::Timeline, chord("Mod+S"), "file.save".into());
    assert!(km.conflicts().is_empty());
    assert!(km.shadows().is_empty());
}

#[test]
fn the_default_keeps_both_shuttle_pairs_available_in_the_timelines() {
    let km = default_keymap();
    for context in [KeyContext::Timeline, KeyContext::Viewer, KeyContext::Cut] {
        for (key, action) in [
            ("J", "playback.shuttle.reverse"),
            ("L", "playback.shuttle.forward"),
            ("Shift+J", "playback.shuttle.fine.reverse"),
            ("Shift+L", "playback.shuttle.fine.forward"),
        ] {
            assert_eq!(
                km.lookup(context, &chord(key)),
                Some(&ActionId::from(action))
            );
        }
    }
    assert_eq!(
        km.lookup(KeyContext::Timeline, &chord("Alt+Shift+L")),
        Some(&ActionId::from("reveal.audio"))
    );
    let shadows = km.shadows();
    let mut expected: Vec<String> = [
        "Mod+Shift+F",
        "I",
        "O",
        ",",
        ".",
        "B",
        "N",
        "Mod+K",
        "Mod+Shift+K",
        "Delete",
        "Backspace",
        ",",
        ".",
        "Shift+F3",
        "Mod+Shift+F",
        "Alt+L",
        "Home",
        "End",
        "Home",
    ]
    .map(String::from)
    .to_vec();
    for d in 1..=9 {
        expected.extend([d.to_string(), d.to_string()]);
    }
    assert_eq!(
        shadows
            .iter()
            .map(|s| s.chord.to_string())
            .collect::<Vec<_>>(),
        expected,
        "the deliberate shadows, and no others"
    );
}

#[test]
fn the_default_keymap_duplicates_layers_and_searches_panels() {
    let km = default_keymap();
    assert_eq!(
        km.lookup(KeyContext::Timeline, &chord("Mod+D")),
        Some(&"layer.duplicate".into())
    );
    assert_eq!(
        km.lookup(KeyContext::Panels, &chord("Mod+F")),
        Some(&"panel.search.focus".into())
    );
}

/// **A keymap stored by an older build must not hide a new action**. This
/// is the bug the owner hit: `Ctrl+C` did nothing in their app while every
/// test passed, because their saved keymap — written before `edit.copy`
/// existed — replaced the whole map on start, and an action that is not in
/// the file had no chord at all.
#[test]
fn a_stored_keymap_keeps_the_defaults_for_actions_it_never_heard_of() {
    let mut older = default_keymap();
    older
        .bindings
        .retain(|b| !matches!(b.action.0.as_str(), "edit.copy" | "edit.cut" | "edit.paste"));
    older
        .bindings
        .retain(|b| b.context != KeyContext::Transcript);
    older.rebind_action(
        KeyContext::Global,
        &"edit.undo".into(),
        "Mod+Alt+Z".parse().unwrap(),
    );
    older.unbind_action(KeyContext::Global, &"marker.add".into());
    // Written when Ctrl+D added the default transition in Cut, before Duplicate.
    let old_d: Chord = "Mod+D".parse().unwrap();
    older
        .bindings
        .retain(|b| !(b.context == KeyContext::Cut && b.action.0 == "cut.duplicate"));
    older.rebind_action(
        KeyContext::Cut,
        &"cut.transition.default".into(),
        old_d.clone(),
    );
    // A file that named Duplicate and left Ctrl+D elsewhere moved it on purpose.
    let mut moved = older.clone();
    moved.unbind_action(KeyContext::Cut, &"cut.duplicate".into());

    let restored = with_new_defaults(older);
    assert_eq!(
        restored.lookup(KeyContext::Cut, &old_d),
        Some(&"cut.duplicate".into()),
        "a retired default does not sit ahead of the key's new action"
    );
    assert_eq!(
        with_new_defaults(moved).lookup(KeyContext::Cut, &old_d),
        Some(&"cut.transition.default".into()),
        "but a file that already knew Duplicate keeps its own choice"
    );
    assert_eq!(
        restored.lookup(KeyContext::Global, &"Mod+C".parse().unwrap()),
        Some(&"edit.copy".into()),
        "an action added since the file was written takes its default"
    );
    assert_eq!(
        restored.lookup(KeyContext::Transcript, &"Backspace".parse().unwrap()),
        Some(&"transcript.extract".into()),
        "and every one of its chords, not only the first"
    );
    assert_eq!(
        restored.binding_for(KeyContext::Global, &"edit.undo".into()),
        Some(&"Mod+Alt+Z".parse().unwrap()),
        "and the file's own rebinding still wins"
    );
    assert_eq!(
        restored.binding_for(KeyContext::Global, &"marker.add".into()),
        None,
        "a key taken away on purpose stays away — that is what unbound is for"
    );
}

#[test]
fn a_stored_keymap_keeps_the_keys_the_new_defaults_moved() {
    let mut old = vegas_preset();
    old.rebind_action(KeyContext::Cut, &"cut.tool.slide".into(), chord("U"));
    old.bindings.retain(|b| {
        !matches!(
            b.action.0.as_str(),
            "cut.playhead.cursor" | "cut.paste.ripple"
        )
    });
    old.bind(KeyContext::Cut, chord("C"), "cut.tool.razor".into());
    old.bind(KeyContext::Cut, chord("R"), "marker.add.region".into());
    old.bind(
        KeyContext::Cut,
        chord("Mod+Shift+V"),
        "cut.paste.attributes".into(),
    );
    let kept = with_new_defaults(old.clone());
    for (key, action) in [
        ("C", "cut.tool.razor"),
        ("U", "cut.tool.slide"),
        ("R", "marker.add.region"),
        ("Mod+Shift+V", "cut.paste.attributes"),
    ] {
        assert_eq!(
            kept.lookup(KeyContext::Cut, &chord(key)),
            Some(&action.into()),
            "{key}"
        );
    }
    assert!(kept.conflicts().is_empty());
    assert_eq!(with_new_defaults(kept.clone()), kept);

    old.bind(KeyContext::Cut, chord("C"), "cut.group".into());
    old.bind(KeyContext::Cut, chord("Alt+J"), "cut.tool.razor".into());
    let migrated = with_new_defaults(old);
    assert_eq!(
        migrated.lookup(KeyContext::Cut, &chord("C")),
        Some(&"cut.group".into())
    );
    assert_eq!(
        migrated.lookup(KeyContext::Cut, &chord("Alt+J")),
        Some(&"cut.tool.razor".into())
    );
    assert_eq!(
        migrated.binding_for(KeyContext::Cut, &"cut.playhead.cursor".into()),
        None
    );
    assert_eq!(with_new_defaults(migrated.clone()), migrated);
}

#[test]
fn the_earlier_keymap_is_the_old_keys_and_loads_back_unchanged() {
    let km = earlier_keymap();
    for (context, key, action) in [
        (KeyContext::Cut, "C", "cut.tool.razor"),
        (KeyContext::Cut, "U", "cut.tool.slide"),
        (KeyContext::Cut, "R", "marker.add.region"),
        (KeyContext::Cut, "Shift+L", "cut.linked.toggle"),
        (KeyContext::Timeline, "L", "reveal.audio"),
        (KeyContext::Timeline, "Shift+L", "reveal.audio"),
        (KeyContext::Viewer, "L", "playback.shuttle.forward"),
        (KeyContext::Tools, "C", "tool.razor"),
    ] {
        assert_eq!(
            km.lookup(context, &chord(key)),
            Some(&action.into()),
            "{key}"
        );
    }
    assert!(km.conflicts().is_empty());
    assert_eq!(with_new_defaults(km.clone()), km);
}

#[test]
fn region_edits_follow_the_selection_bindings_after_upgrade() {
    let mut km = default_keymap();
    km.bind(
        KeyContext::Cut,
        chord("Mod+X"),
        "cut.region.ripple_cut".into(),
    );
    km.bind(KeyContext::Cut, chord("Alt+F8"), "cut.extract".into());
    let mut km = with_new_defaults(km);
    assert_eq!(
        km.lookup(KeyContext::Cut, &chord("Mod+X")),
        Some(&"edit.cut".into())
    );
    let ripple: ActionId = "cut.delete.ripple".into();
    assert_eq!(km.lookup(KeyContext::Cut, &chord("Alt+F8")), Some(&ripple));
    km.rebind_action(KeyContext::Cut, &ripple, chord("Mod+X"));
    let km = with_new_defaults(km);
    assert_eq!(km.lookup(KeyContext::Cut, &chord("Mod+X")), Some(&ripple));
    assert!(km.lookup(KeyContext::Cut, &chord("Alt+F8")).is_none());
}

#[test]
fn the_default_keymap_is_conflict_free() {
    assert!(
        default_keymap().conflicts().is_empty(),
        "the shipped default must not ship with clashes"
    );
}

/// The After Effects preset takes the shuttle off J/K/L, and a restart
/// must not hand it back on top of the keyframe keys.
#[test]
fn the_presets_survive_the_stored_file() {
    let restored = with_new_defaults(after_effects_preset());
    assert!(restored.conflicts().is_empty());
    assert_eq!(
        restored.lookup(KeyContext::Viewer, &chord("L")),
        None,
        "the shuttle stays off"
    );
    assert_eq!(restored, after_effects_preset());

    let restored = with_new_defaults(vegas_preset());
    assert!(restored.conflicts().is_empty());
    assert_eq!(restored, vegas_preset());
}

#[test]
fn the_wheel_modifiers_travel_in_the_file() {
    let mut km = default_keymap();
    km.wheel.set(WheelAction::ZoomTime, WheelModifier::Alt);
    let json = serde_json::to_string(&km).unwrap();
    let back: Keymap = serde_json::from_str(&json).unwrap();
    assert_eq!(
        back.wheel.modifier(WheelAction::ZoomTime),
        WheelModifier::Alt
    );

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value.as_object_mut().unwrap().remove("wheel");
    let older: Keymap = serde_json::from_value(value).unwrap();
    assert_eq!(older.wheel, WheelKeys::default());

    let mut wheel = WheelKeys::default();
    wheel.set(WheelAction::ZoomValues, WheelModifier::Ctrl);
    wheel.set(WheelAction::ZoomTime, WheelModifier::Shift);
    let sideways = wheel.modifier(WheelAction::ScrollSideways);
    assert_eq!(sideways, WheelModifier::Alt);
}

#[test]
fn the_handle_modifier_ships_as_alt_and_travels_in_the_file() {
    let mut km = default_keymap();
    assert_eq!(km.break_handles, HandleModifier::Alt);

    km.break_handles = HandleModifier::Ctrl;
    let json = serde_json::to_string(&km).unwrap();
    let back: Keymap = serde_json::from_str(&json).unwrap();
    assert_eq!(back.break_handles, HandleModifier::Ctrl);

    let mut value: serde_json::Value = serde_json::from_str(&json).unwrap();
    value.as_object_mut().unwrap().remove("break_handles");
    let older: Keymap = serde_json::from_value(value).unwrap();
    assert_eq!(older.break_handles, HandleModifier::Alt);
}

/// Settings → Keymap shows a description, never a raw id, so every action
/// the app ships needs one. This is the test that fails when an action is
/// added and its row forgotten — the table would silently start showing
/// `layer.something.new` to a user who has never read the source.
#[test]
fn every_shipped_action_has_a_written_description() {
    for km in [default_keymap(), after_effects_preset(), vegas_preset()] {
        for b in &km.bindings {
            let described = b.action.description();
            assert_ne!(
                described, b.action.0,
                "{} falls through to its id; give it a description",
                b.action
            );
            assert!(
                !described.is_empty(),
                "{} has an empty description",
                b.action
            );
        }
    }
    assert_eq!(
        ActionId::from("some.future.action").description(),
        "some.future.action"
    );
    assert_eq!(
        ActionId::from("workspace.switch.4").description(),
        "Switch to workspace 4"
    );
}

/// The table is one row per (context, action), so rebinding a row must move
/// that action's chord — not add a second one. A `bind` here would leave the
/// old key working with nothing on screen to say so.
#[test]
fn rebinding_an_action_moves_its_chord_rather_than_adding_one() {
    let mut km = default_keymap();
    let action = ActionId::from("layer.duplicate");
    let was = km
        .binding_for(KeyContext::Timeline, &action)
        .expect("the default binds it")
        .clone();
    assert_eq!(was, chord("Mod+D"));

    km.rebind_action(KeyContext::Timeline, &action, chord("Mod+Alt+D"));
    assert_eq!(
        km.binding_for(KeyContext::Timeline, &action),
        Some(&chord("Mod+Alt+D"))
    );
    assert_eq!(
        km.lookup(KeyContext::Timeline, &was),
        None,
        "the old chord stopped working when the row changed"
    );
    assert_eq!(
        km.bindings
            .iter()
            .filter(|b| b.context == KeyContext::Timeline && b.action == action)
            .count(),
        1,
        "one row, one chord"
    );
}

/// The search box sits above a table of descriptions, so it has to match
/// what the reader can see, not only the ids underneath.
#[test]
fn search_matches_the_words_the_table_shows() {
    let km = default_keymap();
    let hits = km.search("command palette");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].action.0, "palette.open");
    assert!(km
        .search("Shift+F3")
        .iter()
        .any(|b| b.action.0 == "graph.toggle"));
    assert!(km
        .search("tool.pen")
        .iter()
        .any(|b| b.action.0 == "tool.pen"));
}

// A chord taken by a rebind leaves its old action keyless, and that must
// survive a save and a restart rather than come back as a clash.
#[test]
fn a_rebind_that_takes_a_chord_leaves_the_loser_unbound_through_a_restart() {
    let mut km = default_keymap();
    let zoom_in: ActionId = "timeline.zoom.in".into();
    let zoom_out: ActionId = "timeline.zoom.out".into();
    let taken = km
        .binding_for(KeyContext::Timeline, &zoom_in)
        .cloned()
        .expect("zoom in has a default");
    km.rebind_action(KeyContext::Timeline, &zoom_out, taken.clone());
    assert_eq!(
        km.binding_for(KeyContext::Timeline, &zoom_out),
        Some(&taken)
    );
    assert_eq!(km.binding_for(KeyContext::Timeline, &zoom_in), None);

    let restored = with_new_defaults(km.clone());
    assert_eq!(restored.binding_for(KeyContext::Timeline, &zoom_in), None);
    assert_eq!(
        restored.binding_for(KeyContext::Timeline, &zoom_out),
        Some(&taken)
    );
}

#[test]
fn export_again_takes_the_key_export_had_and_no_one_elses() {
    use KeyContext::Global;
    let key = chord("Mod+Alt+M");
    let (again, export) = (
        ActionId::from("export.again"),
        ActionId::from("file.export"),
    );
    for km in [default_keymap(), after_effects_preset(), vegas_preset()] {
        assert_eq!(km.lookup(Global, &key), Some(&again));
        assert_eq!(
            km.lookup(Global, &chord("Mod+M")),
            Some(&"export.queue.add".into())
        );
        assert!(km.conflicts().is_empty());
    }
    let mut old = default_keymap();
    old.bindings.retain(|b| b.action != again);
    let with = |chord: Chord, action: &ActionId| {
        let mut stored = old.clone();
        stored.unbound.retain(|(_, a)| a != action);
        stored.bind(Global, chord, action.clone());
        with_new_defaults(stored)
    };
    let moved = with(key.clone(), &export);
    assert_eq!(moved.lookup(Global, &key), Some(&again), "the old default");
    assert_eq!(with_new_defaults(moved.clone()), moved);

    let own = with(chord("Mod+Alt+J"), &export);
    assert_eq!(own.lookup(Global, &chord("Mod+Alt+J")), Some(&export));
    assert_eq!(own.lookup(Global, &key), Some(&again));

    let taken = with(key.clone(), &"window.monitor".into());
    assert_eq!(taken.lookup(Global, &key), Some(&"window.monitor".into()));
    assert_eq!(taken.binding_for(Global, &again), None);
    assert_eq!(with_new_defaults(taken.clone()), taken);

    let mut chosen = default_keymap();
    chosen.rebind_action(Global, &export, key.clone());
    assert_eq!(
        with_new_defaults(chosen).lookup(Global, &key),
        Some(&export),
        "a file that knew Export again and gave the key back"
    );
}

#[test]
fn a_new_default_leaves_a_key_the_file_already_uses() {
    use KeyContext::{Global, Timeline};
    let add: ActionId = "reveal.add.position".into();
    let later: ActionId = "keyframe.shift.later".into();
    let mut old = default_keymap();
    old.bindings
        .retain(|b| b.action != add && b.action != later);
    old.bind(Timeline, chord("Shift+P"), "layer.duplicate".into());
    old.bind(Global, chord("Alt+ArrowRight"), "playback.comp.end".into());

    let km = with_new_defaults(old);
    assert_eq!(
        km.lookup(Timeline, &chord("Shift+P")),
        Some(&"layer.duplicate".into())
    );
    assert_eq!(
        km.lookup(Timeline, &chord("Alt+ArrowRight")),
        Some(&"playback.comp.end".into())
    );
    assert!(km.binding_for(Timeline, &add).is_none());
    assert!(km.binding_for(Timeline, &later).is_none());
    assert_eq!(
        km.lookup(Timeline, &chord("Shift+S")),
        Some(&"reveal.add.scale".into())
    );
    assert!(km.conflicts().is_empty());
    assert_eq!(with_new_defaults(km.clone()), km);
}
