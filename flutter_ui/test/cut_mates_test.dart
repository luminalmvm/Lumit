import 'dart:math' show Random;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/timeline_update.dart' show ClipLinks;

void main() {
  test('a clip brings its link, its group and the links of its group', () {
    final random = Random(3);
    for (var round = 0; round < 100; round++) {
      final ties = <String, Set<String>>{};
      for (var i = 0; i < 16; i++) {
        final (link, group) = (random.nextInt(9), random.nextInt(5));
        if (link < 7) (ties['link $link'] ??= {}).add('$i');
        if (group < 3) (ties['group $group'] ??= {}).add('$i');
      }
      final direct = <String, Set<String>>{};
      for (final tie in ties.values) {
        for (final id in tie) {
          (direct[id] ??= {}).addAll(tie);
        }
      }
      final links = ClipLinks();
      ties.forEach((key, peers) {
        for (final id in peers) {
          links.add(id, key);
        }
      });
      for (final id in direct.keys) {
        final expected = {id};
        while (true) {
          final next = {for (final peer in expected) ...direct[peer]!};
          if (next.length == expected.length) break;
          expected.addAll(next);
        }
        expect(links.expand([id]), expected);
      }
    }
  });
}
