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

  PhysicalKeyboardKey? _key;
  Timer? _waiting;
  VoidCallback? _tap;

  void start(
    KeyDownEvent event, {
    required VoidCallback tap,
    required VoidCallback hold,
  }) {
    cancel();
    _key = event.physicalKey;
    _tap = tap;
    _waiting = Timer(wait, () {
      _tap = null;
      hold();
    });
  }

  bool takes(KeyEvent event) {
    if (_key == null) return false;
    if (event is KeyDownEvent) {
      _finish();
      return false;
    }
    if (event.physicalKey != _key) return false;
    if (event is KeyUpEvent) event.synthesized ? cancel() : _finish();
    return true;
  }

  void _finish() {
    final tap = _tap;
    cancel();
    tap?.call();
  }

  void cancel() {
    _waiting?.cancel();
    _waiting = null;
    _tap = null;
    _key = null;
  }

  void dispose() {
    cancel();
    _lifecycle.dispose();
  }
}
