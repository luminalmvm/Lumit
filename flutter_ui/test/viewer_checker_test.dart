// The transparency board behind the picture: how much of it is painted.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';

void main() {
  const panel = Size(900, 600);

  group('The transparency board', () {
    test('a picture larger than the panel is painted only where it shows', () {
      final huge = const Rect.fromLTWH(-7000, -4000, 15360, 8640);
      final area = checkerArea(huge, panel);
      expect(area, Offset.zero & panel,
          reason: 'the whole panel is board, and nothing beyond it is');
    });
  });
}
