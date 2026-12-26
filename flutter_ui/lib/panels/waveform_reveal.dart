import 'dart:ui';

import 'package:flutter/widgets.dart' show BuildContext, MediaQuery, TickerMode;

import '../theme/theme.dart' show AnimationLevel;
import '../widgets/controls/base.dart' show ThemeScope;

bool waveRevealEnabled(BuildContext context) =>
    (ThemeScope.maybeOf(context)?.animationLevel ?? AnimationLevel.all) ==
        AnimationLevel.all &&
    !MediaQuery.disableAnimationsOf(context) &&
    TickerMode.valuesOf(context).enabled;

class Wavefront {
  final double head;
  final double width;

  const Wavefront(this.head, this.width);

  double get tail => head - width;

  double growthAt(double x) {
    final t = ((head - x) / width).clamp(0.0, 1.0);
    return t * t * (3 - 2 * t);
  }

  Paint ink(Color color) => Paint()
    ..shader = Gradient.linear(Offset(tail, 0), Offset(head, 0), [
      color, color, color.withValues(alpha: color.a * .55),
      color.withValues(alpha: 0),
    ], const [0, .35, .76, 1]);
}

const wavePixelsPerMs = 1.8;
const waveRiseMs = 144.0;
const waveFeatherPixels = wavePixelsPerMs * waveRiseMs;
