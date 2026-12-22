import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

class KeyHold {
  KeyHold() {
    _lifecycle = AppLifecycleListener(onStateChange: (state) {
      if (state != AppLifecycleState.resumed) cancel();
    });
  }

  static const Duration wait = Duration(milliseconds: 250);

  late final AppLifecycleListener _lifecycle;

  final Map<PhysicalKeyboardKey, _Press> _down = {};

  void start(
    KeyDownEvent event, {
    required VoidCallback tap,
    required VoidCallback hold,
  }) {
    _down.remove(event.physicalKey)?.waiting.cancel();
    _down[event.physicalKey] = _Press(tap, Timer(wait, hold));
  }

  bool takes(KeyEvent event) {
    if (event is KeyDownEvent) return false;
    final press = _down[event.physicalKey];
    if (press == null) return false;
    if (event is KeyUpEvent) {
      _down.remove(event.physicalKey);
      final tapped = press.waiting.isActive;
      press.waiting.cancel();
      if (tapped && !event.synthesized) press.tap();
    }
    return true;
  }

  void cancel() {
    for (final press in _down.values) {
      press.waiting.cancel();
    }
    _down.clear();
  }

  void dispose() {
    cancel();
    _lifecycle.dispose();
  }
}

class _Press {
  _Press(this.tap, this.waiting);

  final VoidCallback tap;
  final Timer waiting;
}
