import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueNotifier, VoidCallback;
import 'package:flutter/widgets.dart'
    show Animation, AnimationController, TickerProvider;

import 'package:uuid/uuid.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/layer.dart';
import 'source_waveform.dart';
import 'waveform_frb.dart';
import 'waveform_reveal.dart';

class MixLanes {
  MixLanes(this._vsync);

  final TickerProvider _vsync;
  final _lanes = <UuidValue?, MixWaveform>{};
  final _reads = WaveformReads();
  Set<UuidValue?> _visible = const {};
  (CompositionReference, int?)? _request;
  ({double start, double end, double pixels, double duration})? _view;
  String? _stamp;
  Timer? _timer;
  int _attempt = 0;
  int _epoch = 0;

  MixWaveform lane(UuidValue? id) => _lanes.putIfAbsent(id,
      () => MixWaveform(_vsync, reads: _reads, id: id?.toString() ?? 'master'));

  void keep(Set<UuidValue?> owners) {
    _lanes.removeWhere((id, lane) {
      if (owners.contains(id)) return false;
      lane.dispose();
      return true;
    });
  }

  void show(
    CompositionReference? comp,
    int? revision,
    Set<UuidValue?> visible, {
    required double start,
    required double end,
    required double pixels,
    required double duration,
  }) {
    for (final id in _visible.difference(visible)) {
      _lanes[id]?.hide();
    }
    _visible = visible;
    _view = (start: start, end: end, pixels: pixels, duration: duration);
    if (comp == null || visible.isEmpty || start >= duration || end <= 0) {
      _epoch++;
      _timer?.cancel();
      _request = null;
      _stamp = null;
      return;
    }
    final request = (comp, revision);
    if (_request != request) {
      _timer?.cancel();
      for (final lane in _lanes.values) {
        if (_request?.$1 != comp) {
          lane.reset();
        } else {
          lane.hide();
        }
      }
      _request = request;
      _stamp = null;
      _attempt = 0;
      unawaited(_prepare(++_epoch));
    } else {
      _refresh(_epoch);
    }
  }

  Future<void> _prepare(int epoch) async {
    if (epoch != _epoch) return;
    String? stamp;
    try {
      stamp = await _request!.$1.audioMixStamp();
    } catch (_) {}
    if (epoch != _epoch) return;
    if (stamp == null) {
      _retry(epoch);
      return;
    }
    _stamp = stamp;
    _refresh(epoch);
  }

  void _retry(int epoch) {
    if (epoch != _epoch) return;
    _stamp = null;
    _timer?.cancel();
    if (++_attempt > 12) {
      for (final lane in _lanes.values) {
        lane.clear();
      }
      return;
    }
    _timer = Timer(waveMixRetry(_attempt), () => _prepare(epoch));
  }

  void _refresh(int epoch) {
    final view = _view, stamp = _stamp;
    if (epoch != _epoch || stamp == null || view == null) return;
    final comp = _request!.$1;
    for (final id in _visible) {
      lane(id).refresh(
        stamp: stamp,
        start: view.start,
        end: view.end,
        pixels: view.pixels,
        duration: view.duration,
        animate: false,
        read: (window) => comp.audioMixPeaks(
          startSeconds: window.startSeconds,
          endSeconds: window.endSeconds,
          buckets: window.buckets,
          bus: id,
          expectedStamp: stamp,
        ),
        onUnavailable: () => _retry(epoch),
        onPending: () {
          if (epoch != _epoch ||
              _stamp != stamp ||
              (_timer?.isActive ?? false)) {
            return;
          }
          _timer =
              Timer(const Duration(milliseconds: 80), () => _refresh(epoch));
        },
      );
    }
  }

  void dispose() {
    _epoch++;
    _timer?.cancel();
    for (final lane in _lanes.values) {
      lane.dispose();
    }
    _lanes.clear();
  }
}

class MixWaveform {
  MixWaveform(TickerProvider vsync, {WaveformReads? reads, this.id = "master"})
      : _reads = reads ?? WaveformReads(),
        _rise = AnimationController(vsync: vsync, value: 1);

  final columns = ValueNotifier<SourceWaveQuery?>(null);
  final AnimationController _rise;
  Animation<double> get reveal => _rise;
  final WaveformReads _reads;
  final String id;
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
      columns.value = null;
    }
    _visible = true;
    if (!animate && _rise.isAnimating) _rise.value = 1;

    final visibleStart = start.clamp(0.0, duration);
    final visibleEnd = end.clamp(0.0, duration);
    if (visibleEnd <= visibleStart || pixels <= 0 || end <= start) return;
    final step = (end - start) / pixels;
    final count =
        ((visibleEnd - visibleStart) / step - 1e-8).ceil().clamp(1, 32768);
    final request = WaveformRequest(
        startSeconds: visibleStart,
        endSeconds: visibleStart + step * count,
        buckets: count);
    final hit = _windows.indexWhere((window) =>
        window.covers(visibleStart, visibleEnd) &&
        window.aligned(visibleStart, step));
    if (hit != -1) {
      if (hit != _windows.length - 1) {
        _windows.add(_windows.removeAt(hit));
        _publish();
      }
      _reads.forget(id);
      _requested = null;
      return;
    }
    if (_requested == request) return;
    _requested = request;

    _reads.request(id, () => read(request), (peaks) {
      if (_stamp != stamp || !_visible || _requested != request) return;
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
          window.covers(old.start, old.end) &&
          old.aligned(window.start, window.step));
      _windows.add(window);
      if (_windows.length > _cacheSize) _windows.removeAt(0);
      if (!_shown && animate) {
        _rise.duration = Duration(
            microseconds:
                ((pixels + waveFeatherPixels) * 1000 / wavePixelsPerMs).ceil());
        _rise.forward(from: 0);
      }
      _shown = true;
      _publish();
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

  void _publish() {
    final newest = _windows.reversed.toList(growable: false);
    columns.value = (samples) => _resolve(newest, samples);
  }

  static Float32List _resolve(List<_MixWindow> windows, Float64List samples) {
    final result = Float32List((samples.length - 1) * 3);
    for (var x = 0; x + 1 < samples.length; x++) {
      final a = samples[x] / waveSampleRate;
      final b = samples[x + 1] / waveSampleRate;
      _MixWindow? best;
      for (final window in windows) {
        if (window.covers(a, b) && window.aligned(a, b - a)) {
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
    _reads.forget(id);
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

  bool aligned(double a, double width) {
    if ((width - step).abs() > 1e-6 * step) return false;
    final i = (a - start) / step;
    return (i - i.round()).abs() < 1e-5;
  }

  void column(double a, double b, Float32List out, int at) {
    final cell = ((a - start) / step).round();
    if (cell >= 0 && cell < count && aligned(a, b - a)) {
      out.setRange(at, at + 3, values, cell * 3);
      return;
    }
    final lo = math.max(a, start);
    final hi = math.min(b, end);
    final first = ((lo - start) / step).floor().clamp(0, count - 1);
    final last = ((hi - start) / step).ceil().clamp(first + 1, count);
    var low = double.infinity, high = double.negativeInfinity, energy = 0.0;
    for (var i = first; i < last; i++) {
      final j = i * 3;
      final rms = values[j + 2];
      low = math.min(low, values[j]);
      high = math.max(high, values[j + 1]);
      energy += rms * rms;
    }
    if (!low.isFinite) {
      out[at + 2] = double.nan;
      return;
    }
    out[at] = low;
    out[at + 1] = high;
    out[at + 2] = math.sqrt(energy / (last - first));
  }
}
