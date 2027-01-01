// The keyboard: turning a real keypress into a chord, and asking the engine
// what that chord means here (docs/07-UI-SPEC.md §15).
//
// **What lives here and what does not.** This file knows how a Flutter
// `KeyEvent` spells itself — that `LogicalKeyboardKey.pageUp` is the key the
// keymap calls `PageUp`, and that the primary modifier is Cmd on a Mac and Ctrl
// everywhere else. That is platform knowledge, and it belongs on the platform's
// side of the seam. Everything after that is the engine's: which action a chord
// runs, whether the focused panel outranks the app-wide binding, what clashes
// with what, and what the keymap file says. `crates/lumit-bridge/src/api/keymap.rs`
// answers all of those and this file only asks.
//
// The keymap itself is kept by the engine for the session. Its *file* is ours,
// because a keymap is machine-local settings and the workspace file is where
// those live — [KeymapState] stores the engine's JSON verbatim and never looks
// inside it.

import 'dart:io' hide Platform;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart'
    show GestureBinding, PointerScrollEvent, PointerSignalEvent;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show SingleActivator;
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../src/rust/api/keymap.dart';
import 'faults.dart' show recordFault;
import 'key_layout.dart';
import 'os_keys.dart';
import 'workspace.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// The keys the keymap names in words, by the logical key Flutter reports.
///
/// Only the ones whose Lumit name differs from what `keyLabel` would give, or
/// where `keyLabel` is unreliable across layouts. Letters, digits and
/// punctuation fall through to the label, which is already what the keymap
/// spells them as.
final Map<LogicalKeyboardKey, String> _namedKeys = {
  LogicalKeyboardKey.space: 'Space',
  LogicalKeyboardKey.pageUp: 'PageUp',
  LogicalKeyboardKey.pageDown: 'PageDown',
  LogicalKeyboardKey.home: 'Home',
  LogicalKeyboardKey.end: 'End',
  LogicalKeyboardKey.enter: 'Enter',
  LogicalKeyboardKey.numpadEnter: 'Enter',
  LogicalKeyboardKey.backspace: 'Backspace',
  LogicalKeyboardKey.delete: 'Delete',
  LogicalKeyboardKey.escape: 'Escape',
  LogicalKeyboardKey.tab: 'Tab',
  LogicalKeyboardKey.arrowUp: 'ArrowUp',
  LogicalKeyboardKey.arrowDown: 'ArrowDown',
  LogicalKeyboardKey.arrowLeft: 'ArrowLeft',
  LogicalKeyboardKey.arrowRight: 'ArrowRight',
  // The marker key is AE's numpad asterisk. On the main rows `*` is Shift+8,
  // which is a different chord and deliberately not folded into this one.
  LogicalKeyboardKey.numpadMultiply: '*',
  LogicalKeyboardKey.numpadAdd: '+',
  LogicalKeyboardKey.numpadSubtract: '-',
  LogicalKeyboardKey.numpadDecimal: '.',
};

/// The modifier keys themselves, which are never a chord on their own — holding
/// Shift is not a shortcut, it is half of one.
final Set<LogicalKeyboardKey> _modifierKeys = {
  LogicalKeyboardKey.shift,
  LogicalKeyboardKey.shiftLeft,
  LogicalKeyboardKey.shiftRight,
  LogicalKeyboardKey.control,
  LogicalKeyboardKey.controlLeft,
  LogicalKeyboardKey.controlRight,
  LogicalKeyboardKey.alt,
  LogicalKeyboardKey.altLeft,
  LogicalKeyboardKey.altRight,
  LogicalKeyboardKey.meta,
  LogicalKeyboardKey.metaLeft,
  LogicalKeyboardKey.metaRight,
  LogicalKeyboardKey.capsLock,
};

/// The keymap's name for one logical key, or null when it has none we can
/// spell — a dead key, or a media key no shortcut should claim.
String? keyName(LogicalKeyboardKey key) {
  if (_modifierKeys.contains(key)) return null;
  final named = _namedKeys[key];
  if (named != null) return named;
  final label = key.keyLabel;
  if (label.isEmpty) return null;
  // A single letter is upper-cased, which is how the keymap stores it; anything
  // else (a digit, punctuation, "F9") is already in its own canonical form.
  return label.length == 1 ? label.toUpperCase() : label;
}

/// The chord [event] spells, in the engine's canonical `Mod+Alt+Shift+Key`
/// form — or null when this keypress cannot be one (a modifier held alone, or
/// a key with no name).
///
/// `Mod` is the platform's primary modifier: Cmd on macOS, Ctrl elsewhere. The
/// keymap and its shareable file stay platform-neutral because of that
/// translation, so a keymap written on a Mac still reads on Windows.
String? chordText(KeyEvent event) {
  keyLayout.follow();
  final name = _chordKeyName(event.logicalKey, event.physicalKey);
  if (name == null) return null;
  final keys = HardwareKeyboard.instance.logicalKeysPressed;
  bool held(LogicalKeyboardKey a, LogicalKeyboardKey b) =>
      keys.contains(a) || keys.contains(b);
  final mac = defaultTargetPlatform == TargetPlatform.macOS;
  final control =
      held(LogicalKeyboardKey.controlLeft, LogicalKeyboardKey.controlRight);
  if (mac && control) return null;
  final primary = mac
      ? held(LogicalKeyboardKey.metaLeft, LogicalKeyboardKey.metaRight)
      : control;
  final alt = held(LogicalKeyboardKey.altLeft, LogicalKeyboardKey.altRight);
  final shift =
      held(LogicalKeyboardKey.shiftLeft, LogicalKeyboardKey.shiftRight);
  return [
    if (primary) 'Mod',
    if (alt) 'Alt',
    if (shift) 'Shift',
    name,
  ].join('+');
}

String? _chordKeyName(
    LogicalKeyboardKey logical, PhysicalKeyboardKey physical) {
  final label = logical.keyLabel;
  return _namedKeys[logical] ??
      (label.length == 1 && RegExp('[A-Za-z]').hasMatch(label)
          ? label.toUpperCase()
          : null) ??
      keyLayout.nameAt(physical) ??
      keyName(logical);
}

bool _chordHeld(String chord) {
  final key = _keyOf(chord);
  final mods = chord.substring(0, chord.length - key.length).split('+');
  final keys = HardwareKeyboard.instance;
  final primary = defaultTargetPlatform == TargetPlatform.macOS
      ? keys.isMetaPressed
      : keys.isControlPressed;
  if (mods.contains('Mod') != primary ||
      mods.contains('Alt') != altActuallyHeld() ||
      mods.contains('Shift') != keys.isShiftPressed) {
    return false;
  }
  return keys.physicalKeysPressed.any((physical) {
    final logical = keys.lookUpLayout(physical);
    return logical != null && _chordKeyName(logical, physical) == key;
  });
}

/// The logical key each keymap name stands for — [_namedKeys] read backwards.
/// Where two keys share a name (`Enter` is both), the first declared wins, so
/// the main-row key is the one a menu shows.
final Map<String, LogicalKeyboardKey> _keysByName = {
  for (final e in _namedKeys.entries.toList().reversed) e.value: e.key,
};

const keymapModifiers = {'Mod', 'Alt', 'Shift'};

Set<String> boardKeysAfter(Set<String> chosen, String key) =>
    chosen.contains(key)
        ? chosen.difference({key})
        : {
            ...keymapModifiers.contains(key)
                ? chosen
                : chosen.intersection(keymapModifiers),
            key,
          };

String _keyOf(String chord) =>
    // `Mod++` would split into an empty last part; the trailing `+` *is* the key.
    chord == '+' || chord.endsWith('++') ? '+' : chord.split('+').last;

/// A chord as macOS's own menu bar wants it: a [SingleActivator] for the native
/// `PlatformMenuItem` to draw beside its row.
///
/// Only the native menu needs this — everywhere else the keyboard is the
/// engine's business and a chord is text. `Mod` becomes Cmd, because macOS is
/// the only place this is asked. Null when the chord names a key we cannot
/// spell as a logical key, so a row shows no shortcut rather than the wrong one.
SingleActivator? activatorForChord(String chord) {
  if (chord.isEmpty) return null;
  final keyText = _keyOf(chord);
  final mods = chord.substring(0, chord.length - keyText.length).split('+');
  final legend = keyLayout.legend(keyText);
  final key = _keysByName[keyText] ??
      (legend.length == 1
          ? LogicalKeyboardKey(legend.toLowerCase().codeUnitAt(0))
          : null);
  if (key == null) return null;
  return SingleActivator(
    key,
    meta: mods.contains('Mod'),
    alt: mods.contains('Alt'),
    shift: mods.contains('Shift'),
  );
}

/// How a chord is *shown* on this machine: `Mod` becomes the symbol or word the
/// platform's own menus use, so a Windows user reads Ctrl and a Mac user reads
/// ⌘. The stored form never changes — only the reading of it.
///
/// The keys the keymap names in one word read the way their caps do: an arrow
/// is an arrow, and PageUp is Page Up. `*` is only ever the number pad's star
/// ([_namedKeys]), and alone in a menu it would read as a footnote.
String chordLabel(String chord) {
  if (chord.isEmpty) return '';
  final mac = defaultTargetPlatform == TargetPlatform.macOS;
  final key = _keyOf(chord);
  final legend = keyLayout.legend(key);
  return chord
          .substring(0, chord.length - key.length)
          .replaceAll('Mod+', mac ? '⌘' : 'Ctrl+')
          .replaceAll('Alt+', mac ? '⌥' : 'Alt+')
          .replaceAll('Shift+', mac ? '⇧' : 'Shift+') +
      switch (key) {
        '*' => 'Numpad *',
        'ArrowLeft' => '←',
        'ArrowRight' => '→',
        'ArrowUp' => '↑',
        'ArrowDown' => '↓',
        'PageUp' => 'Page Up',
        'PageDown' => 'Page Down',
        // The mark alone is a speck at a menu's size.
        _ when legend == '`' => 'Backtick',
        _ => legend,
      };
}

const Map<String, String> _modifierWords = {
  'mod': 'Mod',
  'cmd': 'Mod',
  'command': 'Mod',
  'ctrl': 'Mod',
  'control': 'Mod',
  'alt': 'Alt',
  'opt': 'Alt',
  'option': 'Alt',
  'shift': 'Shift',
};

typedef ChordAsked = ({Set<String> mods, String key});

ChordAsked? chordAsked(String typed) {
  final spelt = typed
      .toLowerCase()
      .replaceAll('⌘', 'cmd ')
      .replaceAll('⌥', 'alt ')
      .replaceAll('⇧', 'shift ')
      .trim();
  final plus = spelt == '+' || RegExp(r'[+\s]\+$').hasMatch(spelt);
  final words = spelt.split(RegExp(r'[+\s]+')).where((w) => w.isNotEmpty);
  final mods = {for (final w in words) _modifierWords[w]}.nonNulls.toSet();
  final key = [
    for (final w in words)
      if (!_modifierWords.containsKey(w)) w,
    if (plus) '+',
  ].join(' ');
  return mods.isEmpty && key.length != 1 ? null : (mods: mods, key: key);
}

bool chordAnswers(String chord, ChordAsked asked) {
  if (chord.isEmpty) return false;
  final key = _keyOf(chord);
  final mods = chord.substring(0, chord.length - key.length).split('+');
  if (!asked.mods.every(mods.contains)) return false;
  final names = [key.toLowerCase(), chordLabel(key).toLowerCase()];
  return asked.key.length == 1
      ? names.contains(asked.key)
      : names.any((name) => name.contains(asked.key));
}

/// How far a wheel event moved, on whichever axis carries it. Some platforms
/// turn a Shift+wheel sideways, and the modifier can be any of the three.
double wheelDelta(PointerScrollEvent event) {
  final d = event.scrollDelta;
  return d.dy.abs() >= d.dx.abs() ? d.dy : d.dx;
}

void claimWheel(
    PointerSignalEvent event, void Function(PointerScrollEvent) then) {
  if (event is! PointerScrollEvent) return;
  GestureBinding.instance.pointerSignalResolver
      .register(event, (_) => then(event));
}

/// The live keymap: the table Settings → Keymap draws, and the lookup every
/// keypress goes through.
///
/// Holds no bindings of its own — [groups] and [conflicts] are what the engine
/// last answered, refreshed whenever an edit changes them. Every edit here
/// writes through to the engine first and stores the result second, so the
/// keymap that dispatches and the keymap on disk cannot drift apart.
class KeymapState extends ChangeNotifier {
  KeymapState({Workspace? workspace}) : _workspace = workspace {
    final restored = _restore();
    refresh();
    keyLayout.override = workspace?.keyLayout;
    keyLayout.addListener(notifyListeners);
    Future.wait([keyLayout.refresh(), restored]).then((_) => _placeKeys());
  }

  @override
  void dispose() {
    keyLayout.removeListener(notifyListeners);
    super.dispose();
  }

  void setKeyLayout(String? id) {
    _workspace
      ?..keyLayout = id
      ..save();
    keyLayout.override = id;
    keyLayout.refresh();
    notifyListeners();
  }

  static const Map<String, int> _virtualKeys = {
    ';': 0xBA, '=': 0xBB, ',': 0xBC, '-': 0xBD, '.': 0xBE, '/': 0xBF,
    '`': 0xC0, '[': 0xDB, r'\': 0xDC, ']': 0xDD, '"': 0xDE, 'ß': 0xDF,
    'SS': 0xDF, 'Â': 0xE2,
  };

  Future<void> _placeKeys() async {
    final workspace = _workspace;
    if (workspace == null ||
        workspace.keysByPlace ||
        keyLayout.windowsLayout == null) {
      return;
    }
    final moves = <(BridgeKeyBinding, String)>[];
    for (final group in _groups) {
      for (final b in group.bindings) {
        final key = _keyOf(b.chord);
        final virtualKey = _virtualKeys[key];
        final name =
            virtualKey == null ? null : keyLayout.nameOfVirtualKey(virtualKey);
        if (name != null && name != key && b.chord != b.stock) {
          moves.add(
              (b, b.chord.substring(0, b.chord.length - key.length) + name));
        }
      }
    }
    workspace
      ..keysByPlace = true
      ..save();
    for (final (b, chord) in moves) {
      await rebind(b.context, b.action, chord);
    }
  }

  final Workspace? _workspace;

  List<BridgeKeymapGroup> _groups = const [];
  List<BridgeKeyConflict> _conflicts = const [];
  List<BridgeKeyShadow> _shadows = const [];
  List<BridgeWheelBinding> _wheel = const [];
  BridgeHandleModifier _breakHandles = BridgeHandleModifier.alt;

  List<BridgeKeymapGroup> get groups => _groups;

  /// Chords that could fire two actions at once. Empty in the shipped keymap;
  /// the settings page warns when a rebind makes one.
  List<BridgeKeyConflict> get conflicts => _conflicts;

  /// Chords a panel has taken over from an app-wide binding. Not
  /// clashes — the focused panel wins by a stated rule — but worth saying,
  /// because the app-wide meaning stops working in that one panel. The shipped
  /// keymap carries one on purpose (`L` in the Timeline).
  List<BridgeKeyShadow> get shadows => _shadows;

  List<BridgeWheelBinding> get wheel => _wheel;

  /// Whether the modifier [action] answers to is held right now. Read from the
  /// cached rows, so a wheel event never waits on the engine.
  bool wheelHeld(BridgeWheelAction action) {
    final keys = HardwareKeyboard.instance;
    for (final row in _wheel) {
      if (row.action != action) continue;
      return switch (row.modifier) {
        BridgeWheelModifier.ctrl => keys.isControlPressed,
        BridgeWheelModifier.alt => altActuallyHeld(),
        BridgeWheelModifier.shift => keys.isShiftPressed,
        BridgeWheelModifier.bare => !keys.isControlPressed &&
            !keys.isShiftPressed &&
            !altActuallyHeld(),
      };
    }
    return false;
  }

  bool swipeHeld(BridgeWheelAction action) => _wheel.any((row) =>
          row.action == action && row.modifier == BridgeWheelModifier.bare)
      ? altActuallyHeld()
      : wheelHeld(action);

  /// Give a wheel action a new modifier. Whatever shares its panel swaps.
  Future<void> setWheel(
      BridgeWheelAction action, BridgeWheelModifier modifier) async {
    _wheel = await keymapSetWheel(action: action, modifier: modifier);
    _store();
    notifyListeners();
  }

  BridgeHandleModifier get breakHandles => _breakHandles;

  bool actionHeld(String action) =>
      _chordsByAction[action]?.any(_chordHeld) ?? false;

  bool get breakHandlesHeld => switch (_breakHandles) {
        BridgeHandleModifier.alt => altActuallyHeld(),
        BridgeHandleModifier.ctrl => HardwareKeyboard.instance.isControlPressed,
      };

  Future<void> setBreakHandles(BridgeHandleModifier modifier) async {
    _breakHandles = await keymapSetBreakHandles(modifier: modifier);
    _store();
    notifyListeners();
  }

  /// The search text above the table. Held here rather than in the page so it
  /// survives the page being closed and reopened.
  String _query = '';
  String get query => _query;
  set query(String value) {
    if (_query == value) return;
    _query = value;
    notifyListeners();
  }

  /// The rows matching [query], or the whole table when it is empty. The
  /// filtering is the engine's — it matches the description, the id and the
  /// chord, and only it knows all three.
  List<BridgeKeymapGroup> get visibleGroups {
    if (_query.trim().isEmpty) return _groups;
    final shown = _query.trim().toLowerCase();
    final asked = chordAsked(shown);
    final oneKey = shown.length == 1;
    final hits = oneKey
        ? const <String>{}
        : keymapSearch(query: shown)
            .map((b) => '${b.context}/${b.action}')
            .toSet();
    return _groups
        .map((g) => BridgeKeymapGroup(
              context: g.context,
              label: g.label,
              bindings: g.bindings
                  .where((b) =>
                      hits.contains('${b.context}/${b.action}') ||
                      (asked != null && chordAnswers(b.chord, asked)) ||
                      (!oneKey &&
                          (b.description.toLowerCase().contains(shown) ||
                              engineLabel(b.description)
                                  .toLowerCase()
                                  .contains(shown) ||
                              b.action.contains(shown) ||
                              chordLabel(b.chord)
                                  .toLowerCase()
                                  .contains(shown))))
                  .toList(),
            ))
        .where((g) => g.bindings.isNotEmpty)
        .toList();
  }

  static const String stopInPlace = 'playback.stop';

  bool Function()? playing;

  KeyEvent? stoppedBy;

  bool stops(KeyEvent event) {
    if (identical(event, stoppedBy)) return true;
    if (!(playing?.call() ?? false)) return false;
    final chord = chordText(event);
    return chord != null &&
        keymapLookup(context: BridgeKeyContext.global, chord: chord) ==
            stopInPlace;
  }

  /// What [event] does while [context] is the focused panel, or null for
  /// nothing bound. This is the dispatch path — one sync call per keypress.
  String? actionFor(BridgeKeyContext context, KeyEvent event) {
    final chord = chordText(event);
    if (chord == null) return null;
    final action = keymapLookup(context: context, chord: chord);
    if (action == stopInPlace) {
      return identical(event, stoppedBy) || (playing?.call() ?? false)
          ? action
          : null;
    }
    final names = action != null &&
        (action.endsWith('.rename') || action == 'transcript.correct');
    return names && stops(event) ? stopInPlace : action;
  }

  /// The chord [action] answers to, as this machine spells it — for a tooltip
  /// that teaches the shortcut (docs/07 §14: every icon control names itself
  /// and its current shortcut). Null when the action has no binding, so a
  /// caller shows the name alone rather than an empty bracket.
  ///
  /// Read from the table the engine last gave us rather than by asking per
  /// hover: this is drawn on every tooltip and the answer only changes when a
  /// rebind lands, which is exactly when [_adopt] refreshes it.
  String? chordFor(String action) {
    final raw = rawChordFor(action);
    return raw == null ? null : chordLabel(raw);
  }

  /// The same binding in the engine's own spelling (`Mod+Shift+Z`), for the one
  /// caller that needs the parts rather than the reading: the macOS native menu,
  /// which wants a [SingleActivator].
  String? rawChordFor(String action) {
    for (final group in _groups) {
      for (final binding in group.bindings) {
        if (binding.action == action && binding.chord.isNotEmpty) {
          return binding.chord;
        }
      }
    }
    return null;
  }

  Map<String, List<BridgeKeyBinding>> _byChord = const {};
  Map<String, List<String>> _chordsByAction = const {};

  /// Everything [chord] runs, in every context. The table shows one chord a
  /// row, so the keyboard picture reads this to light a key for an action's
  /// second chord too.
  List<BridgeKeyBinding> bindingsFor(String chord) =>
      _byChord[chord] ?? const [];

  List<String> chordsOf(BridgeKeyContext context, String action) => [
        for (final MapEntry(key: chord, value: bindings) in _byChord.entries)
          if (chord.isNotEmpty &&
              bindings.any((b) => b.context == context && b.action == action))
            chord,
      ];

  Map<(BridgeKeyContext, String), String> chordsOn(Set<String> keys) {
    final modifiers = keys.intersection(keymapModifiers);
    final key = keys.difference(keymapModifiers).firstOrNull;
    bool answers(String chord) {
      if (chord.isEmpty) return false;
      final last = _keyOf(chord);
      if (key != null && last != key) return false;
      if (key != null && modifiers.isEmpty) return true;
      return setEquals(
          chord.substring(0, chord.length - last.length).split('+').toSet()
            ..remove(''),
          modifiers);
    }

    final chords = <(BridgeKeyContext, String), String>{};
    for (final MapEntry(key: chord, value: bindings) in _byChord.entries) {
      if (!answers(chord)) continue;
      for (final b in bindings) {
        chords.putIfAbsent((b.context, b.action), () => chord);
      }
    }
    for (final b in _groups.expand((g) => g.bindings)) {
      if (answers(b.chord)) chords[(b.context, b.action)] = b.chord;
    }
    return chords;
  }

  /// An empty search is every binding the engine holds.
  void _indexChords() {
    final byChord = <String, List<BridgeKeyBinding>>{};
    final chordsByAction = <String, List<String>>{};
    for (final binding in keymapSearch(query: '')) {
      (byChord[binding.chord] ??= []).add(binding);
      if (binding.chord.isNotEmpty) {
        (chordsByAction[binding.action] ??= []).add(binding.chord);
      }
    }
    _byChord = byChord;
    _chordsByAction = chordsByAction;
  }

  void refresh() {
    _groups = keymapGroups();
    _conflicts = keymapConflicts();
    _shadows = keymapShadows();
    _wheel = keymapWheel();
    _breakHandles = keymapBreakHandles();
    _indexChords();
    notifyListeners();
  }

  /// [groups] in force, taken whole from [set] (as [Workspace.keymapSet]
  /// spells it) or from an edit when null.
  void _adopt(List<BridgeKeymapGroup> groups, {String? set}) {
    _groups = groups;
    _conflicts = keymapConflicts();
    _shadows = keymapShadows();
    _wheel = keymapWheel();
    _breakHandles = keymapBreakHandles();
    _indexChords();
    _store(set: set);
    notifyListeners();
  }

  /// Point an action at a new chord. Returns null on success, or the engine's
  /// own words when the text was not a chord — which the page shows rather
  /// than swallowing.
  Future<String?> rebind(
      BridgeKeyContext context, String action, String chord) async {
    try {
      _adopt(await keymapRebind(
          context: context, action: action, chord: chord));
      return null;
    } on AnyhowException catch (e) {
      return e.message;
    }
  }

  Future<void> unbind(BridgeKeyContext context, String action) async {
    _adopt(await keymapUnbind(context: context, action: action));
  }

  Future<void> resetBinding(BridgeKeyContext context, String action) async {
    _adopt(await keymapResetBinding(context: context, action: action));
  }

  Future<void> loadPreset(BridgeKeymapPreset preset) async {
    _adopt(await keymapLoadPreset(preset: preset), set: preset.name);
  }

  /// The shipped preset or the saved set's name the keymap was last taken
  /// from whole, or null when a binding has changed since or the set has
  /// gone.
  Object? get inForce {
    final set = _workspace?.keymapSet;
    if (set == null && _workspace?.keymapJson == null) {
      return BridgeKeymapPreset.lumit;
    }
    if (set == null) return null;
    if (set.endsWith('.$_setExtension')) {
      final name = set.substring(0, set.length - _setExtension.length - 1);
      return sets.contains(name) ? name : null;
    }
    return BridgeKeymapPreset.values.asNameMap()[set];
  }

  // --- Saved sets ----------------------------------------------------------
  //
  // A set is a keymap kept under a name, as a `.lumkeys` file in the
  // library's shortcuts folder, holding exactly what Export writes.

  static const String _setExtension = 'lumkeys';

  List<String> _sets = const [];
  String? _setsFrom;

  /// The saved sets by name, read again when the library has moved to
  /// another profile's folder.
  List<String> get sets {
    if (_setsFrom != Workspace.shortcutsFolder()) _readSets();
    return _sets;
  }

  void reloadSets() {
    _readSets();
    notifyListeners();
  }

  void _readSets() {
    final folder = Workspace.shortcutsFolder();
    _setsFrom = folder;
    try {
      _sets = [
        for (final file in Directory(folder).listSync().whereType<File>())
          if (file.path.endsWith('.$_setExtension'))
            file.path
                .split(RegExp(r'[\\/]'))
                .last
                .replaceFirst(RegExp('\\.$_setExtension\$'), ''),
      ]..sort((a, b) => a.toLowerCase().compareTo(b.toLowerCase()));
    } on FileSystemException {
      _sets = const [];
    }
  }

  File _setFile(String name) => File('${Workspace.shortcutsFolder()}'
      '${Platform.pathSeparator}$name.$_setExtension');

  static String _setName(String name) =>
      name.replaceAll(RegExp(r'[\\/:*?"<>|]'), '').trim();

  /// Keep the keymap in force as a set called [name], over one of that
  /// name. Returns the name it was saved under, or null when it could not
  /// be.
  String? saveSet(String name) {
    final named = _setName(name);
    if (named.isEmpty || named.startsWith('.')) return null;
    try {
      final file = _setFile(named);
      file.parent.createSync(recursive: true);
      writeWhole(file, keymapToJson());
    } on FileSystemException {
      return null;
    }
    _store(set: '$named.$_setExtension');
    reloadSets();
    return named;
  }

  Future<String?> useSet(String name) async {
    final String text;
    try {
      text = await _setFile(name).readAsString();
    } on FileSystemException catch (error) {
      recordFault('File unreadable: $error', null);
      return l10n.keymapFileUnreadable;
    }
    return fromJson(text, set: '$name.$_setExtension');
  }

  void deleteSet(String name) {
    try {
      _setFile(name).deleteSync();
    } on FileSystemException {
      // Already gone.
    }
    reloadSets();
  }

  /// Give a set a new name, never over another's. Returns the name it has.
  String renameSet(String from, String to) {
    final named = _setName(to);
    if (named.isEmpty || named.startsWith('.') || named == from) return from;
    // Only a change of case may land on a file that is there already: on
    // Windows that file is this one.
    if (named.toLowerCase() != from.toLowerCase() &&
        _setFile(named).existsSync()) {
      return from;
    }
    try {
      _setFile(from).renameSync(_setFile(named).path);
    } on FileSystemException {
      return from;
    }
    if (_workspace?.keymapSet == '$from.$_setExtension') {
      _store(set: '$named.$_setExtension');
    }
    reloadSets();
    return named;
  }

  /// The whole keymap as text, for "Export keymap…". The same format the
  /// workspace stores, so a file a user shares is a file that restores.
  String toJson() => keymapToJson();

  Future<String?> fromJson(String json, {String? set}) async {
    try {
      _adopt(await keymapFromJson(json: json), set: set);
      return null;
    } on AnyhowException catch (e) {
      return e.message;
    }
  }

  /// Take the shortcuts from an After Effects shortcut file. Returns how many
  /// actions took their keys from it, or null when the engine refused the
  /// text and left the keymap alone.
  Future<int?> importAfterEffects(String text) async {
    try {
      final result = await keymapImportAfterEffects(text: text);
      _adopt(result.groups);
      return result.actions;
    } catch (_) {
      return null;
    }
  }

  /// Hand the engine the workspace's shortcuts again, after a profile or a
  /// sync put different ones there. None stored is the shipped defaults.
  Future<void> restore() async {
    final stored = _workspace?.keymapJson;
    if (stored == null || stored.isEmpty) {
      if (_workspace?.earlierShortcuts == true) {
        _adopt(await keymapLoadEarlier());
      } else {
        await loadPreset(BridgeKeymapPreset.lumit);
      }
    } else {
      await fromJson(stored, set: _workspace?.keymapSet);
    }
  }

  /// Hand the engine whatever the workspace stored, if anything. A blob that
  /// no longer parses is ignored rather than fatal: the session starts on the
  /// shipped defaults, which is a working keyboard, and the next edit rewrites
  /// the store.
  Future<void> _restore() async {
    final stored = _workspace?.keymapJson;
    if (stored == null || stored.isEmpty) {
      if (_workspace?.earlierShortcuts == true) await restore();
      return;
    }
    try {
      await keymapFromJson(json: stored);
      refresh();
    } catch (_) {
      // Defaults it is.
    }
  }

  void _store({String? set}) {
    final workspace = _workspace;
    if (workspace == null) return;
    workspace.setKeymapJson(keymapToJson(), set: set);
  }
}
