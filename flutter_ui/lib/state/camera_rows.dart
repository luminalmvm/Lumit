import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';

typedef CameraValues = Map<String, BridgeEffectValue>;

bool takesCamera(BridgeEffectInstanceInfo info) =>
    info.values.any((v) => v.id == 'ignore_camera');

CameraValues readCamera(LayerReference? layer, int frame) {
  if (layer == null) return const {};
  try {
    return {
      for (final v in layer.cameraLensRows(atFrame: frame)) v.id: v.value,
    };
  } catch (_) {
    return const {};
  }
}

CameraValues cameraTaken(BridgeEffectInstanceInfo info, CameraValues camera) =>
    {
      if (camera.isNotEmpty)
        for (final v in info.values)
          if (camera['${info.id}/${v.id}'] case final value?) v.id: value,
    };

class CameraRows extends ValueNotifier<CameraValues> {
  CameraRows(this._layer,
      {required this.model, required this.frame, required this.playing})
      : super(const {});

  final LayerReference _layer;
  final Listenable model;
  final ValueListenable<int> frame;
  final ValueListenable<bool> playing;
  Timer? _rest;

  @override
  void addListener(VoidCallback listener) {
    if (!hasListeners) {
      model.addListener(_read);
      frame.addListener(_onFrame);
      playing.addListener(_onFrame);
      _read();
    }
    super.addListener(listener);
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    if (hasListeners) return;
    model.removeListener(_read);
    frame.removeListener(_onFrame);
    playing.removeListener(_onFrame);
    _rest?.cancel();
  }

  void _onFrame() {
    _rest?.cancel();
    if (!playing.value) _rest = Timer(const Duration(milliseconds: 250), _read);
  }

  void _read() {
    final next = readCamera(_layer, frame.value);
    if (!mapEquals(next, value)) value = next;
  }
}
