import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/timeline_memory.dart';

class _Pool implements TimelinePool {
  final pages = <int>[];
  @override
  int get bytes => pages.fold(0, (sum, page) => sum + page);
  @override
  bool evict() {
    if (pages.length < 2) return false;
    pages.removeAt(0);
    return true;
  }
}

void main() {
  const mb = 1024 * 1024;

  test('waves and strips keep within one limit, taken from the larger', () {
    final memory = TimelineMemory();
    final waves = _Pool()..pages.addAll([for (var i = 0; i < 90; i++) mb]);
    final strips = _Pool()..pages.addAll([for (var i = 0; i < 20; i++) mb]);
    memory
      ..add(waves)
      ..add(strips)
      ..trim();
    expect(waves.pages, hasLength(76));
    expect(strips.pages, hasLength(20));
  });

  test('a page over the limit by itself is kept', () {
    final memory = TimelineMemory();
    final waves = _Pool()..pages.add(200 * mb);
    memory
      ..add(waves)
      ..trim();
    expect(waves.pages, hasLength(1));
  });

  test('the limit follows the memory setting', () {
    expect(TimelineMemory.limitFor(null), 96 * mb);
    expect(TimelineMemory.limitFor(256 * mb), 32 * mb);
    expect(TimelineMemory.limitFor(1024 * mb), 64 * mb);
    expect(TimelineMemory.limitFor(32 * 1024 * mb), 128 * mb);
  });
}
