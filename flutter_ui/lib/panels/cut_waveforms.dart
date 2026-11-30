import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

typedef CutWaveform = ({BridgeAudioPeaks peaks, double origin});

/// Fetch only the latest window requested for each visible clip. Panning
/// replaces queued work and
/// completed windows can be reused when the same clip comes back into view.
class CutWaveforms extends ChangeNotifier {
  final _held = <String, ({Object content, Object key, CutWaveform wave})>{};
  final _wanted = <String,
      ({Object content, Object key, Future<CutWaveform> Function() fetch})>{};
  final _running = <String>{};
  Set<String> _visible = const {};
  bool _disposed = false;
  bool _repaintQueued = false;

  CutWaveform? operator [](String id) => _held[id]?.wave;

  void want(String id, Object content, Object key,
      Future<CutWaveform> Function() fetch) {
    final held = _held.remove(id);
    if (held != null && held.content == content) {
      _held[id] = held;
      if (held.key == key) {
        _wanted.remove(id);
        return;
      }
    } else if (held != null) {
      _repaint();
    }
    _wanted[id] = (content: content, key: key, fetch: fetch);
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
      _held[id] = (content: job.content, key: job.key, wave: wave);
      _trim();
      _repaint();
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

  void _trim() {
    final offscreen = _held.keys.where((id) => !_visible.contains(id)).toList();
    for (final id
        in offscreen.take(offscreen.length > 96 ? offscreen.length - 96 : 0)) {
      _held.remove(id);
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
    super.dispose();
  }
}
