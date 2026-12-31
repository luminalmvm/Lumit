import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';

class ModelWatch extends ChangeNotifier {
  ModelWatch(this._drawAgain);

  final VoidCallback _drawAgain;
  final Map<String, BridgeBlenderState> states = {};
  final Map<String, FootageReference> _watched = {};
  final Set<String> _reading = {};
  Timer? _timer;
  bool _done = false;

  bool get busy => _watched.isNotEmpty;

  Future<List<String>> read(String id, FootageReference footage) {
    _watched[id] = footage;
    _reading.add(id);
    _keepTime();
    return footage.getModelMissing().whenComplete(() {
      _reading.remove(id);
      look();
    });
  }

  void look() {
    if (_done) return;
    var moved = false;
    for (final MapEntry(key: id, value: footage) in _watched.entries.toList()) {
      BridgeBlenderState? state;
      var here = true;
      try {
        state = footage.blenderState();
      } catch (_) {
        here = false;
      }
      final before = states[id];
      if (state != before) {
        moved = true;
        state == null ? states.remove(id) : states[id] = state;
      }
      if (here && state == null && before is BridgeBlenderState_NoBlender) {
        unawaited(read(id, footage).then((_) {}, onError: (_) {}));
        _drawAgain();
        continue;
      }
      final settled = state == null ||
          state is BridgeBlenderState_Failed ||
          state is BridgeBlenderState_NoImporter ||
          state is BridgeBlenderState_Stopped;
      if (settled && !_reading.contains(id)) _watched.remove(id);
    }
    _keepTime();
    if (moved) notifyListeners();
  }

  void forget(String id) {
    if (states.remove(id) != null) notifyListeners();
  }

  void _keepTime() {
    if (busy && hasListeners && !_done) {
      _timer ??=
          Timer.periodic(const Duration(milliseconds: 500), (_) => look());
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }

  @override
  void addListener(VoidCallback listener) {
    super.addListener(listener);
    _keepTime();
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    _keepTime();
  }

  @override
  void dispose() {
    _done = true;
    _keepTime();
    super.dispose();
  }
}
