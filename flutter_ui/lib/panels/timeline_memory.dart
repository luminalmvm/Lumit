import 'dart:math' as math;

import '../state/ui_state.dart';

abstract interface class TimelinePool {
  int get bytes;

  bool evict();
}

class TimelineMemory {
  static final _sessions = Expando<TimelineMemory>();
  static TimelineMemory of(Object owner) => _sessions[owner] ??= TimelineMemory(
      owner is LumitUiState
          ? () => owner.workspace.performance.cacheBudgetBytes
          : null);

  static const _mb = 1024 * 1024;
  static int limitFor(int? cache) =>
      cache == null ? 96 * _mb : (cache ~/ 16).clamp(32 * _mb, 128 * _mb);

  final int? Function()? _cache;
  final _pools = <TimelinePool>[];
  TimelineMemory([this._cache]);

  int get limit => limitFor(_cache?.call());

  void add(TimelinePool pool) => _pools.add(pool);

  void remove(TimelinePool pool) => _pools.remove(pool);

  int get available => limit - _pools.fold<int>(0, (sum, pool) => sum + pool.bytes);

  void trim() {
    while (available < 0) {
      final held = _pools.fold(0, (most, pool) => math.max(most, pool.bytes));
      final largest = _pools.firstWhere((pool) => pool.bytes == held);
      if (!largest.evict() && !_pools.any((pool) => pool.evict())) return;
    }
  }
}
