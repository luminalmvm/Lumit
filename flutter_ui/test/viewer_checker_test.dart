// The transparency board behind the picture: how much of it is painted.

import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_stage.dart';
import 'package:lumit_flutter/theme/theme.dart';

void main() {
  const panel = Size(900, 600);
  final theme = LumitTheme.dark();

  group('The transparency board', () {
    test('a picture larger than the panel is painted only where it shows', () {
      final huge = const Rect.fromLTWH(-7000, -4000, 15360, 8640);
      final area = checkerArea(huge, panel);
      expect(area, Offset.zero & panel,
          reason: 'the whole panel is board, and nothing beyond it is');
    });

    test('it leaves no picture of its own in the frame', () {
      final canvas = TestRecordingCanvas();
      TransparencyGridPainter(theme, Offset.zero & panel).paint(canvas, panel);
      final paints = canvas.invocations
          .expand((call) => call.invocation.positionalArguments)
          .whereType<Paint>();
      expect(paints, isNotEmpty);
      expect(paints.where((paint) => paint.shader is ui.ImageShader), isEmpty,
          reason: 'one still in the last frame can crash Lumit as it quits');
    });

    test('its squares start at the corner of the picture', () async {
      const picture = Rect.fromLTWH(-20, 12, 60, 40);
      const size = Size(64, 64);
      final recorder = ui.PictureRecorder();
      TransparencyGridPainter(theme, picture).paint(Canvas(recorder), size);
      final image = await recorder.endRecording().toImage(64, 64);
      final pixels = (await image.toByteData())!;
      for (var y = 0; y < 64; y++) {
        for (var x = 0; x < 64; x++) {
          final on = picture.contains(Offset(x + 0.5, y + 0.5));
          final even = ((x + 20) ~/ 8 + (y - 12) ~/ 8).isEven;
          final want = !on
              ? const Color(0x00000000)
              : even
                  ? theme.surface2
                  : theme.surface1;
          final argb = want.toARGB32();
          expect(pixels.getUint32((y * 64 + x) * 4),
              (argb << 8 | argb >> 24) & 0xffffffff,
              reason: 'at $x, $y');
        }
      }
    });
  });
}
