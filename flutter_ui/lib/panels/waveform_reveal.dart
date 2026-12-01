import 'dart:math' as math;
import 'dart:ui';

import 'package:flutter/widgets.dart' show BuildContext, MediaQuery, TickerMode;

import '../theme/theme.dart' show AnimationLevel;
import '../widgets/controls/base.dart' show ThemeScope;

bool waveRevealEnabled(BuildContext context) =>
    (ThemeScope.maybeOf(context)?.animationLevel ?? AnimationLevel.all) ==
        AnimationLevel.all &&
    !MediaQuery.disableAnimationsOf(context) &&
    TickerMode.valuesOf(context).enabled;

/// Each column unfolds from a low point in its channel into its real signal.
/// The ends of the rise have zero velocity, including where the moving
/// geometry meets the cached, full-height waveform.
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

/// Keep the build legible on a short clip and limit the extra presentation
/// time on a full-width timeline. Media reads run independently of this clock.
double waveSweepMs(double pixels) => (pixels / 2.9).clamp(110.0, 330.0);
double waveFeather(double pixels) => math.min(148.0, pixels * .40);
