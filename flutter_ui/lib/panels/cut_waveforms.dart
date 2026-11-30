import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'waveform_frb.dart';

typedef CutWaveform = ({BridgeAudioPeaks peaks, double origin});

typedef _Window = ({Object key, CutWaveform wave});

/// Keep a few resolutions per clip so zooming back out can restore the wider
/// waveform immediately, even while a more precise window is being fetched.
class CutWaveforms extends ChangeNotifier {
  final _held = <String, ({Object content, List<_Window> windows})>{};
  final _display = <String, CutWaveform>{};
  final _wanted = <String,
      ({Object content, Object key, Future<CutWaveform> Function() fetch})>{};
  final _running = <String>{};
  Set<String> _visible = const {};
  bool _disposed = false;
  bool _repaintQueued = false;

  CutWaveform? operator [](String id) => _display[id];

  void want(String id, Object content, Object key,
      Future<CutWaveform> Function() fetch,
      {WaveformRequest? request}) {
    final held = _held.remove(id);
    if (held != null && held.content == content) {
      _held[id] = held;
      final exact = held.windows.indexWhere((window) => window.key == key);
      if (exact >= 0) {
        final window = held.windows.removeAt(exact);
        held.windows.add(window);
        _show(id, window.wave);
        _wanted.remove(id);
        return;
      }
      if (request != null) {
        CutWaveform? best;
        var coverage = -1.0;
        for (final window in held.windows.reversed) {
          final wave = window.wave;
          final overlap = math.min(
                  wave.peaks.endSeconds - wave.origin, request.endSeconds) -
              math.max(
                  wave.peaks.startSeconds - wave.origin, request.startSeconds);
          if (overlap <= coverage) continue;
          coverage = overlap;
          best = wave;
        }
        _show(id, best);
      }
    } else {
      _show(id, null);
    }
    _wanted[id] = (content: content, key: key, fetch: fetch);
  }

  void _show(String id, CutWaveform? wave) {
    if (_display[id] == wave) return;
    if (wave == null) {
      _display.remove(id);
    } else {
      _display[id] = wave;
    }
    _repaint();
  }

  void keep(Set<String> visible) {
    _visible = visible;
    _wanted.removeWhere((id, _) => !visible.contains(id));
    _trim();
    _pump();
  }

  void _pump() {
    if (_disposed) return;
    for (final id in _wanted.keys.toList()) {
      if (_running.length >= 4) return;
      if (!_running.add(id)) continue;
      _load(id);
    }
  }

  Future<void> _load(String id) async {
    final job = _wanted[id]!;
    try {
      final wave = await job.fetch();
      final wanted = _wanted[id];
      if (_disposed ||
          wanted?.key != job.key ||
          wanted?.content != job.content) {
        return;
      }
      final windows = _held[id]?.windows ?? <_Window>[];
      windows.add((key: job.key, wave: wave));
      if (windows.length > 4) {
        // Preserve the longest window as a fallback for a wide view.
        final widest =
            windows.reduce((a, b) => _span(a.wave) >= _span(b.wave) ? a : b);
        windows.removeAt(windows.first == widest ? 1 : 0);
      }
      _held[id] = (content: job.content, windows: windows);
      _show(id, wave);
      _trim();
    } catch (_) {
      // A file that is offline can be retried on the next refresh.
    } finally {
      _running.remove(id);
      final wanted = _wanted[id];
      if (wanted?.key == job.key && wanted?.content == job.content) {
        _wanted.remove(id);
      }
      _pump();
    }
  }

  double _span(CutWaveform wave) =>
      wave.peaks.endSeconds - wave.peaks.startSeconds;

  void _trim() {
    final offscreen = _held.keys.where((id) => !_visible.contains(id)).toList();
    for (final id
        in offscreen.take(offscreen.length > 96 ? offscreen.length - 96 : 0)) {
      _held.remove(id);
      _display.remove(id);
    }
  }

  void _repaint() {
    if (_repaintQueued) return;
    _repaintQueued = true;
    final scheduler = SchedulerBinding.instance;
    scheduler.addPostFrameCallback((_) {
      _repaintQueued = false;
      if (!_disposed) notifyListeners();
    });
    scheduler.ensureVisualUpdate();
  }

  @override
  void dispose() {
    _disposed = true;
    _wanted.clear();
    _held.clear();
    _display.clear();
    super.dispose();
  }
}
