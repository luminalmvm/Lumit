import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart';

import '../src/rust/api/system.dart';

OverlayEntry hiddenCursor() => OverlayEntry(
      builder: (_) => const Positioned.fill(
        child: MouseRegion(cursor: SystemMouseCursors.none),
      ),
    );

class PointerHold {
  Offset? _anchor;
  OverlayEntry? _cover;

  bool get held => _anchor != null;

  void begin(Offset at, PointerDeviceKind? kind) {
    end();
    if (kind != PointerDeviceKind.mouse ||
        kIsWeb ||
        Platform.environment.containsKey('FLUTTER_TEST')) {
      return;
    }
    if (freezeCursor()) _anchor = at;
  }

  void start(OverlayState? overlay) {
    if (!held) return;
    restoreFrozenCursor();
    if (overlay != null) overlay.insert(_cover = hiddenCursor());
  }

  Offset moved(Offset at, Offset delta) {
    final anchor = _anchor;
    if (anchor == null) return delta;
    final by = at - anchor;
    if (by != Offset.zero) restoreFrozenCursor();
    return by;
  }

  void end() {
    if (!held) return;
    _anchor = null;
    _cover?.remove();
    _cover = null;
    thawCursor();
  }
}
