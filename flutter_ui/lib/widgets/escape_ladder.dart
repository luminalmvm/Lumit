// One Escape, one step back: the ladder every surface registers on.
//
// Every handler added to `HardwareKeyboard.instance` runs on every key press
// *regardless of what the ones before it returned*, and the focus and shortcut
// path runs afterwards as well. So there is one handler on the keyboard, and
// each surface registers a *claim* on the rung it belongs to; the first claim
// that says it took the press wins. The order is the spec's
// (docs/07-UI-SPEC.md §14.1).

import 'package:flutter/services.dart';

import 'controls/text_field.dart' show composingInField;

/// The rungs, in the order Escape climbs them: earlier wins.
enum EscapeRung {
  /// A gesture in flight — a drag, a pick, a path being drawn, a chord being
  /// captured. Nothing was written yet, so cancelling writes nothing.
  gesture,

  popup,

  dialog,

  selection,

  /// The Viewer's 3D view, back to the last one: only once nothing above
  /// had a use for the press.
  view,
}

/// Where the surfaces register. Static because Escape is one key and there is
/// one keyboard.
///
/// A focused text editor is deliberately not on this ladder: it answers Escape
/// on its own focus node, which Flutter runs after this.
abstract final class EscapeLadder {
  static final Map<EscapeRung, List<bool Function()>> _claims = {
    for (final rung in EscapeRung.values) rung: <bool Function()>[],
  };

  /// Claim Escape at [rung]. [claim] returns whether it took the press — false
  /// when the surface has nothing to take back just now, which passes the press
  /// down the ladder. Call the returned function to stand down (a `dispose`, a
  /// gesture ending).
  static VoidCallback register(EscapeRung rung, bool Function() claim) {
    _claims[rung]!.add(claim);
    // Removed and added rather than added once behind a flag: the binding
    // empties its handler list between widget tests, and a flag would leave the
    // ladder deaf from the second test on.
    HardwareKeyboard.instance
      ..removeHandler(_onKey)
      ..addHandler(_onKey);
    return () => _release(rung, claim);
  }

  static void _release(EscapeRung rung, bool Function() claim) {
    _claims[rung]!.remove(claim);
    if (_claims.values.every((list) => list.isEmpty)) {
      HardwareKeyboard.instance.removeHandler(_onKey);
    }
  }

  /// Climb the ladder once and say whether anything took the press. Public for
  /// the tests, and for anything that wants Escape's meaning without the key.
  ///
  /// Within a rung the newest claim is asked first: two surfaces on the same
  /// rung means the one raised last is the inner one.
  static bool press() {
    for (final rung in EscapeRung.values) {
      for (final claim in _claims[rung]!.reversed.toList()) {
        if (claim()) return true;
      }
    }
    return false;
  }

  static bool _onKey(KeyEvent event) =>
      event is KeyDownEvent &&
      event.logicalKey == LogicalKeyboardKey.escape &&
      !composingInField &&
      press();
}
