import 'dart:math' show Random;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart' show cutMatesOf;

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
      expect({
        for (final MapEntry(:key, :value) in cutMatesOf(ties.values).entries)
          key: value.toList(),
      }, {
        for (final MapEntry(:key, :value) in direct.entries)
          key: {for (final near in value) ...direct[near]!}.toList(),
      });
    }
  });
}
