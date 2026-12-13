import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueNotifier, VoidCallback;
import 'package:flutter/widgets.dart'
    show Animation, AnimationController, TickerProvider;

import '../src/rust/api/layer.dart';
import 'source_waveform.dart';
import 'waveform_frb.dart';
import 'waveform_reveal.dart';

class MixWaveform {
  MixWaveform(TickerProvider vsync)
      : _rise = AnimationController(vsync: vsync, value: 1);

  final columns = ValueNotifier<SourceWaveQuery?>(null);
  final AnimationController _rise;
  Animation<double> get reveal => _rise;
  final _reads = WaveformReads();
  final _windows = <_MixWindow>[];
  static const _cacheSize = 6;
  String? _stamp;
  WaveformRequest? _requested;
  bool _visible = false;
  bool _shown = false;

  void refresh({
    required String stamp,
    required double start,
    required double end,
    required double pixels,
    required double duration,
    required bool animate,
    required Future<BridgeAudioPeaks> Function(WaveformRequest) read,
    required VoidCallback onUnavailable,
    VoidCallback? onPending,
  }) {
    if (_stamp != stamp) {
      hide();
      _stamp = stamp;
      _windows.clear();
    }
    _visible = true;
    if (!animate && _rise.isAnimating) _rise.value = 1;

    final visibleStart = start.clamp(0.0, duration);
    final visibleEnd = end.clamp(0.0, duration);
    final padded = WaveformRequest.forView(
        startSeconds: visibleStart, endSeconds: visibleEnd, pixels: pixels);
    if (padded == null) return;
    final step = (padded.endSeconds - padded.startSeconds) / padded.buckets;
    final lo = math.max(0.0, padded.startSeconds);
    final hi = math.min(duration, padded.endSeconds);
    final request = WaveformRequest(
      startSeconds: lo,
      endSeconds: hi,
      buckets: ((hi - lo) / step).ceil().clamp(1, maxPeakBuckets),
    );
    final needed = math.max((end - start) / pixels, step);
    final hit = _windows.indexWhere((window) =>
        window.covers(visibleStart, visibleEnd) &&
        window.step <= needed * 1.01);
    if (hit != -1) {
      _windows.add(_windows.removeAt(hit));
      _reads.clear();
      _requested = null;
      return;
    }
    if (_requested == request) return;
    _requested = request;

    _reads.request('master', () => read(request), (peaks) {
      if (_stamp != stamp || !_visible) return;
      if (peaks.buckets == 0) {
        if (_requested == request) {
          _requested = null;
          (onPending ?? onUnavailable)();
        }
        return;
      }
      if (peaks.bands != 1 ||
          peaks.channels != 1 ||
          peaks.values.length != peaks.buckets * 3 ||
          peaks.endSeconds <= peaks.startSeconds) {
        return;
      }
      final window = _MixWindow(peaks);
      _windows.removeWhere((old) =>
          old.covers(window.start, window.end) &&
          window.covers(old.start, old.end) &&
          old.step >= window.step);
      _windows.add(window);
      if (_windows.length > _cacheSize) _windows.removeAt(0);
      final byDetail = List<_MixWindow>.of(_windows)
        ..sort((a, b) => a.step.compareTo(b.step));
      if (!_shown && animate) {
        _rise.duration = Duration(
            microseconds:
                ((pixels + waveFeatherPixels) * 1000 / wavePixelsPerMs).ceil());
        _rise.forward(from: 0);
      }
      _shown = true;
      columns.value = (samples) => _resolve(byDetail, samples);
      if (peaks.endSeconds + step * 0.001 < request.endSeconds) {
        _requested = null;
        onPending?.call();
      }
    }, onError: () {
      if (_stamp == stamp && _requested == request) {
        _requested = null;
        onUnavailable();
      }
    });
  }

  static Float32List _resolve(List<_MixWindow> windows, Float64List samples) {
    final result = Float32List((samples.length - 1) * 3);
    for (var x = 0; x + 1 < samples.length; x++) {
      final a = samples[x] / waveSampleRate;
      final b = samples[x + 1] / waveSampleRate;
      _MixWindow? best;
      for (final window in windows) {
        if (window.covers(a, b)) {
          best = window;
          break;
        }
        if (window.start < b && window.end > a) best ??= window;
      }
      if (best == null) {
        result[x * 3 + 2] = double.nan;
      } else {
        best.column(a, b, result, x * 3);
      }
    }
    return result;
  }

  void hide() {
    _visible = false;
    if (_rise.isAnimating) _rise.value = 1;
    _reads.clear();
    _requested = null;
  }

  void clear() {
    hide();
    _stamp = null;
    _windows.clear();
    columns.value = null;
  }

  void reset() {
    clear();
    _shown = false;
  }

  void dispose() {
    clear();
    _rise.dispose();
    columns.dispose();
  }
}

class _MixWindow {
  _MixWindow(BridgeAudioPeaks peaks)
      : start = peaks.startSeconds,
        end = peaks.endSeconds,
        step = (peaks.endSeconds - peaks.startSeconds) / peaks.buckets,
        count = peaks.buckets,
        values = peaks.values;

  final double start, end, step;
  final int count;
  final Float32List values;

  bool covers(double a, double b) => a >= start - 1e-8 && b <= end + 1e-8;

  void column(double a, double b, Float32List out, int at) {
    final lo = math.max(a, start);
    final hi = math.min(b, end);
    final first = ((lo - start) / step).floor().clamp(0, count - 1);
    final last = ((hi - start) / step).ceil().clamp(first + 1, count);
    var low = double.infinity, high = double.negativeInfinity, energy = 0.0;
    for (var i = first; i < last; i++) {
      final cell = start + i * step;
      final weight = math.min(hi, cell + step) - math.max(lo, cell);
      if (weight <= 0) continue;
      final j = i * 3;
      final rms = values[j + 2];
      low = math.min(low, values[j]);
      high = math.max(high, values[j + 1]);
      energy += rms * rms * weight;
    }
    if (!low.isFinite) {
      out[at + 2] = double.nan;
      return;
    }
    out[at] = low;
    out[at + 1] = high;
    out[at + 2] = math.sqrt(energy / (b - a));
  }
}
