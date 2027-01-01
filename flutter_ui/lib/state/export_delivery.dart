import 'package:flutter/foundation.dart';

import '../src/rust/api/export.dart';
import '../src/rust/api/export/session.dart';

bool exportIsSound(String codec) => const {'wav', 'm4a', 'mp3', 'flac'}
    .contains(codec.replaceFirst('_stems', ''));

class ExportDelivery extends ChangeNotifier {
  final _batch = <int>{};
  final _elapsed = Stopwatch();
  final _samples = <(int, int)>[];
  BridgeExportQueueItem? active;
  List<BridgeExportQueueItem> finished = const [];
  int position = 0;
  bool edited = false;
  bool canRevise = false;
  double? speed;
  int written = 0;
  int total = 0;
  int _revision = 0;
  int? rewindFrame;
  List<BridgeExportQueueItem> _queued = const [];
  (int, int)? _paceFrom;
  double _pace = 0;

  double? get left {
    final item = active;
    if (item == null || paused || _pace <= 0) return null;
    if (_queued.any((row) => row.facts.frames == 0)) return null;
    final work = _queued.fold(
        _area(item) * (total == 0 ? item.facts.frames : total - written),
        (sum, row) => sum + _area(row) * row.facts.frames);
    return work <= 0 ? null : work / _pace / 60000;
  }

  static double _area(BridgeExportQueueItem row) =>
      exportIsSound(row.codec)
          ? 0
          : row.facts.width * row.height.toDouble();

  bool get checking => phase == BridgeExportPhase.checking;
  bool get paused => active?.held ?? false;
  int get count => _batch.length;
  int get elapsed => _elapsed.elapsed.inSeconds;
  double get fraction => total == 0 ? 0 : (written / total).clamp(0, 1);
  BridgeExportPhase get phase {
    final item = active;
    if (item?.activity case final info?) return info.phase;
    if (total == 0) return BridgeExportPhase.preparing;
    if (written >= total) return BridgeExportPhase.finalising;
    if (item != null && exportIsSound(item.codec)) {
      return BridgeExportPhase.mixing;
    }
    return BridgeExportPhase.exporting;
  }

  void dismiss() {
    finished = const [];
    notifyListeners();
  }

  void read(List<BridgeExportQueueItem> rows,
      {required bool available, required bool changed}) {
    rewindFrame = null;
    final item = rows
        .where((r) => r.state is BridgeExportQueueState_Running)
        .firstOrNull;
    final was = active;
    if (item == null && was == null && _batch.isEmpty) {
      if (finished.isNotEmpty &&
          !rows.any((row) => finished.any((f) => row.id == f.id))) {
        dismiss();
      }
      return;
    }
    if (item == null) {
      _elapsed.stop();
      finished = rows
          .where((r) =>
              _batch.contains(r.id) &&
              (r.state is BridgeExportQueueState_Done ||
                  r.state is BridgeExportQueueState_Failed &&
                      (r.state as BridgeExportQueueState_Failed).error !=
                          'cancelled'))
          .toList();
      _batch.clear();
      active = null;
      canRevise = edited = false;
      notifyListeners();
      return;
    }
    finished = const [];
    if (was?.id != item.id) {
      _revision = 0;
      _elapsed.reset();
      _samples.clear();
      _paceFrom = null;
      written = total = 0;
      speed = null;
    }
    _batch.add(item.id);
    _queued = [
      for (final row in rows)
        if (row.state is BridgeExportQueueState_Waiting &&
            row.armed &&
            !row.held)
          row,
    ];
    for (final row in rows) {
      if (row.state is BridgeExportQueueState_Waiting) {
        if (row.armed && !row.held) {
          _batch.add(row.id);
        } else {
          _batch.remove(row.id);
        }
      }
    }
    _batch.retainAll(rows.map((r) => r.id));
    position = count -
        rows
            .where((r) =>
                _batch.contains(r.id) &&
                r.state is BridgeExportQueueState_Waiting)
            .length;
    final oldPhase = phase;
    active = item;
    canRevise = available;
    edited = changed;
    final progress = item.state as BridgeExportQueueState_Running;
    final rev = item.activity?.revision ?? 0;
    if (paused ||
        oldPhase != phase ||
        rev != _revision ||
        progress.frame < written) {
      _samples.clear();
      _paceFrom = null;
      speed = null;
    }
    if (paused) {
      _elapsed.stop();
    } else {
      _elapsed.start();
    }
    if (progress.total > 0) {
      written = progress.frame;
      total = progress.total;
    }
    final info = item.activity;
    if (info != null &&
        rev != _revision &&
        phase != BridgeExportPhase.checking &&
        total > 0) {
      _revision = rev;
      if (info.previous > info.kept &&
          info.end > info.first &&
          progress.frame <= info.kept) {
        rewindFrame =
            info.first + ((info.end - info.first) * info.kept / total).floor();
      }
      if (progress.total == 0) written = info.kept.clamp(0, total);
    }
    if (!paused && phase == BridgeExportPhase.exporting) {
      final ms = _elapsed.elapsedMilliseconds;
      final (since, from) = _paceFrom ??= (ms, written);
      if (ms - since >= 5000 && written > from) {
        _pace = _area(item) * (written - from) / (ms - since);
      }
      if (_samples.isEmpty || ms - _samples.last.$1 >= 150) {
        _samples.add((ms, written));
        while (_samples.length > 2 && ms - _samples[1].$1 >= 3000) {
          _samples.removeAt(0);
        }
        final span = ms - _samples.first.$1;
        if (span >= 750) {
          final delta = written - _samples.first.$2;
          speed = delta <= 0 ? null : delta * 1000 / span;
        }
      }
    }
    notifyListeners();
  }
}
