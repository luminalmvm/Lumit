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

/// The leading edge rises from the floor of each channel. Only the small
/// moving edge needs a clip path; the geometry behind it is drawn as usual.
/// Coordinates are local to the painter, so the finished waveform keeps its
/// original levels and stereo layout.
bool clipWavefront(Canvas canvas, Rect area, double head, double feather,
    {int channels = 1}) {
  if (head <= area.left) return false;
  final tail = head - feather;
  if (tail >= area.right || feather <= 0) return true;
  final path = Path();
  final left = math.min(area.left, tail);
  final middle = (tail + head) * .5;
  final h = area.height / channels;
  for (var i = 0; i < channels; i++) {
    final top = area.top + i * h;
    final floor = top + h;
    path.moveTo(left, floor);
    path.lineTo(left, top);
    path.lineTo(tail, top);
    path.cubicTo(middle, top, middle, floor, head, floor);
    path.close();
  }
  canvas.clipPath(path);
  return true;
}

/// Keep the build legible on a short clip and limit the extra presentation
/// time on a full-width timeline. Media reads run independently of this clock.
double waveSweepMs(double pixels) => (pixels / 3.5).clamp(90.0, 300.0);
double waveFeather(double pixels) => math.min(84.0, pixels * .25);
