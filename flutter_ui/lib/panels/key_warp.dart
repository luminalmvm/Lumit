import 'package:lumit_flutter/src/rust/api/effect.dart';

import 'key_block.dart' show clampStretch;

class KeyWarp {
  final double atFrame, atValue;
  final double time, value, skew;

  const KeyWarp({
    this.atFrame = 0,
    this.atValue = 0,
    this.time = 1,
    this.value = 1,
    this.skew = 0,
  });

  double frameOf(double frame) => atFrame + (frame - atFrame) * time;

  double valueOf(double frame, double v) =>
      atValue + (v - atValue) * value + skew * (frame - atFrame);

  BridgeSideInterp sideOf(BridgeSideInterp side,
      {required double fps, bool timeOnly = false}) {
    double speed(double was) =>
        (timeOnly ? was : was * value + skew * fps) / time;
    return switch (side) {
      BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
          BridgeBezierSide(
              speed: speed(field0.speed), influence: field0.influence)),
      BridgeSideInterp_Auto(:final field0) => BridgeSideInterp.auto(
          BridgeAutoSide(
              clamped: field0.clamped,
              speed: speed(field0.speed),
              influence: field0.influence)),
      _ => side,
    };
  }
}

(double time, double value) cornerScale({
  required (double, double) reach,
  required (double, double) travel,
  required double perFrame,
  required bool even,
}) {
  final (rx, ry) = reach;
  final (dx, dy) = travel;
  double held(double scale) {
    if (rx == 0 || perFrame <= 0) return scale;
    final from = rx / perFrame;
    return clampStretch(anchor: 0, from: from, to: from * scale) / from;
  }

  if (!even) {
    return (rx == 0 ? 1 : held(1 + dx / rx), ry == 0 ? 1 : 1 + dy / ry);
  }
  final length = rx * rx + ry * ry;
  if (length == 0) return (1, 1);
  final scale = held(1 + (dx * rx + dy * ry) / length);
  return (scale, scale);
}
