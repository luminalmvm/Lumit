import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import 'clip_source_time.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/footage/analysis.dart';

class TimelineAsset {
  final FootageReference file;
  final String version;
  final TimelineSource source;
  final TimelineAssets _owner;
  bool _active = true;

  TimelineAsset(this.file, this.version, this.source, this._owner);

  bool accept(BridgeAnalysisStatus status) {
    if (!_active) return false;
    if (status == BridgeAnalysisStatus.retired ||
        status == BridgeAnalysisStatus.offline) {
      _owner._invalidate(this);
      return false;
    }
    return status == BridgeAnalysisStatus.ready;
  }

  void _retire() {
    _active = false;
    source.retire();
  }
}

class _Lookup {
  TimelineAsset? asset;
  int revision;
  bool pending = false;
  int checked = -1;
  _Lookup(this.revision);
}

class TimelineAssets extends ChangeNotifier {
  static final _sessions = Expando<TimelineAssets>();
  static TimelineAssets of(Object owner) =>
      _sessions[owner] ??= TimelineAssets();
  final _files = <FootageReference, _Lookup>{};
  late final clocks = ClipClocks(_refresh);
  final _clock = Stopwatch()..start();
  Timer? _retry;
  bool _queued = false;

  TimelineAsset? get(FootageReference file, int revision) {
    final lookup = _files.putIfAbsent(file, () => _Lookup(revision));
    final now = _clock.elapsedMilliseconds;
    final changed = lookup.revision != revision;
    if (changed ||
        (!lookup.pending &&
            (lookup.checked < 0 || now - lookup.checked >= 3000))) {
      lookup.revision = revision;
      lookup.checked = now;
      if (!lookup.pending) {
        unawaited(_resolve(file, lookup, revision));
      }
    }
    return lookup.asset;
  }

  Future<void> _resolve(
      FootageReference file, _Lookup lookup, int revision) async {
    lookup.pending = true;
    try {
      final (status, version, source) = await file.timelineSource();
      if (lookup.revision != revision || _files[file] != lookup) {
        source?.retire();
        return;
      }
      if (status == BridgeAnalysisStatus.pending) {
        lookup.checked = -1;
        retrySoon();
      } else if (source == null) {
        if (lookup.asset != null) {
          lookup.asset!._retire();
          lookup.asset = null;
          _refresh();
        }
      } else if (lookup.asset?.version != version) {
        lookup.asset?._retire();
        lookup.asset = TimelineAsset(file, version, source, this);
        _refresh();
      }
    } catch (_) {
      if (_files[file] == lookup && lookup.asset != null) {
        lookup.asset!._retire();
        _files.remove(file);
        _refresh();
      }
    } finally {
      lookup.pending = false;
      if (_files[file] == lookup && lookup.revision != revision) {
        unawaited(_resolve(file, lookup, lookup.revision));
      }
    }
  }

  void _invalidate(TimelineAsset asset) {
    if (_files[asset.file]?.asset != asset) return;
    _files.remove(asset.file);
    asset._retire();
    _refresh();
  }

  void _refresh() {
    if (_queued || !hasListeners) return;
    _queued = true;
    SchedulerBinding.instance.scheduleFrameCallback((_) {
      _queued = false;
      notifyListeners();
    });
  }

  void retrySoon() {
    if (!hasListeners) return;
    _retry ??= Timer(const Duration(milliseconds: 300), () {
      _retry = null;
      _refresh();
    });
  }

  @override
  void removeListener(VoidCallback listener) {
    super.removeListener(listener);
    if (!hasListeners) {
      _retry?.cancel();
      _retry = null;
    }
  }
}
