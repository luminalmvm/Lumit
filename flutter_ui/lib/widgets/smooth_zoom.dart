// Zooming that flies rather than cuts, in one place (docs/07-UI-SPEC.md §4.6).

import 'dart:math' as math;

import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';

import '../theme/motion.dart';

/// Below this gap between notches the wheel counts as *rolled* rather than
/// clicked, and each notch starts being worth more.
const Duration smoothZoomFastGap = Duration(milliseconds: 120);

/// The most a single notch may be multiplied by, however hard the wheel is
/// rolled. Without a ceiling a fast flick crosses the whole zoom range in one
/// gesture and there is no way back to where you were.
const double smoothZoomMaxBoost = 4.0;

/// How much a notch counts for, given how long since the last one.
///
/// One notch on its own is worth exactly itself. Notches arriving faster than
/// [smoothZoomFastGap] are worth progressively more, up to [smoothZoomMaxBoost]
/// — so a rolled wheel covers ground and a clicked one stays precise.
double zoomBoost(Duration sinceLast, {double max = smoothZoomMaxBoost}) {
  final gap = sinceLast.inMicroseconds;
  final fast = smoothZoomFastGap.inMicroseconds;
  if (gap <= 0) return max;
  if (gap >= fast) return 1;
  // gap == fast → 1; gap → 0 → max.
  return 1 + (max - 1) * (1 - gap / fast);
}

/// A zoom factor that flies to where it is sent. Sending it somewhere new while
/// it is already moving retargets the flight from wherever it has reached, so a
/// rolled wheel is one continuous motion rather than a series of restarts.
class SmoothZoom extends ChangeNotifier {
  SmoothZoom({
    required TickerProvider vsync,
    double initial = 1,
    this.min = 0.01,
    this.max = 512,
    Duration Function()? clock,
  })  : _value = initial,
        _target = initial,
        _from = initial,
        _clock = clock ?? _defaultClock {
    _ticker = vsync.createTicker(_tick);
  }

  /// A monotonic clock, injectable so the acceleration can be driven from a
  /// test without waiting in real time.
  static final _time = Stopwatch()..start();
  static Duration _defaultClock() => _time.elapsed;

  final double min;

  /// The far end of the range. Settable, because the Timeline's is a property
  /// of the *composition* — full zoom-in is a fixed number of frames across the
  /// panel, so a longer comp zooms further.
  double max;
  final Duration Function() _clock;

  late final Ticker _ticker;
  Duration? _launched;
  Duration _elapsed = Duration.zero;
  Duration _start = Duration.zero;
  Duration _duration = Duration.zero;
  double _value;
  double _target;
  double _from;
  Curve _curve = Curves.linear;
  Duration? _lastNudge;

  void resetScale() {
    _ticker.stop();
    _progress = 1;
    _from = _value = _target = 1;
  }

  void rescale(double ratio, double inset) {
    double scale(double v) => inset + (v - inset) * ratio;
    _value = scale(_value);
    _target = scale(_target);
    _from = scale(_from);
  }

  double get value => _value;

  double _progress = 1;
  double get progress => _progress;

  /// Where the flight in progress is heading — what a readout showing "the
  /// zoom" should say, since that is the number the user has asked for.
  double get target => _target;

  bool get moving => _ticker.isActive;

  void _tick(Duration elapsed) {
    if (_launched case final sent?) {
      _launched = null;
      if (elapsed == Duration.zero) _start = sent - _clock();
    }
    _elapsed = elapsed;
    final delta = elapsed - _start;
    if (delta >= _duration) {
      _ticker.stop();
      _progress = 1;
      _value = _target;
      notifyListeners();
      return;
    }
    if (delta <= Duration.zero) return;
    // Geometric, not linear: magnification is a *ratio*, so equal time should
    // buy equal ratio. Lerping the logarithm is what does that.
    _progress = _curve.transform(delta.inMicroseconds / _duration.inMicroseconds);
    _value = math.exp(
      _lerp(math.log(_from), math.log(_target), _progress),
    );
    notifyListeners();
  }

  static double _lerp(double a, double b, double t) => a + (b - a) * t;

  /// Send the zoom to [to]. A still [motion] arrives at once, which is what the
  /// shell's reduced-motion setting asks for.
  void goTo(double to, {required MotionSpec motion}) {
    final clamped = to.clamp(min, max).toDouble();
    if (clamped == _target && (!moving || !motion.isStill)) return;
    _from = _value;
    _target = clamped;
    if (motion.isStill) {
      _ticker.stop();
      _progress = 1;
      _value = clamped;
      notifyListeners();
      return;
    }
    _curve = motion.curve;
    _duration = motion.duration;
    _progress = 0;
    if (!moving) {
      _launched = _clock();
      _elapsed = Duration.zero;
      _ticker.start();
    }
    _start = _elapsed;
  }

  /// One or more wheel notches, each multiplying the zoom by [factorPerNotch]
  /// raised to the boost from [zoomBoost].
  void nudge(double factorPerNotch, {required MotionSpec motion}) {
    final now = _clock();
    final since = _lastNudge == null ? smoothZoomFastGap : now - _lastNudge!;
    _lastNudge = now;
    final boost = zoomBoost(since);
    // Applied to the *target*, not to where the flight has reached, so a second
    // notch inside a flight adds to the journey instead of restarting it short.
    goTo(_target * math.pow(factorPerNotch, boost).toDouble(), motion: motion);
  }

  void scaleBy(double factor) => jumpTo(_target * factor);

  void jumpTo(double to) => goTo(to, motion: MotionSpec.still);

  @override
  void dispose() {
    _ticker.dispose();
    super.dispose();
  }
}

/// Where a zoom sits on a slider whose left end is 1 (the whole composition)
/// and whose right end is [maxZoom].
///
/// **Logarithmic**: on a ten-minute comp the linear mapping spends nine tenths
/// of the slider's length inside the last handful of frames.
double zoomSliderPosition(double zoom, double maxZoom) {
  if (maxZoom <= 1) return 0;
  final t = math.log(zoom.clamp(1, maxZoom)) / math.log(maxZoom);
  return t.clamp(0.0, 1.0);
}

double zoomForSliderPosition(double t, double maxZoom) {
  if (maxZoom <= 1) return 1;
  return math.pow(maxZoom, t.clamp(0.0, 1.0)).toDouble();
}
