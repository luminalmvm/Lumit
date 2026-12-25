import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/spectral_lane_frb.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';

void main() {
  testWidgets('a quiet band is painted fainter than a loud one',
      (tester) async {
    final theme = LumitTheme.dark();
    final lane = GlobalKey();
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: theme,
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Align(
          alignment: Alignment.topLeft,
          child: RepaintBoundary(
            key: lane,
            child: ColoredBox(
              color: const Color(0xFF000000),
              child: SizedBox(
                width: 20,
                height: 20,
                child: SpectralLane(
                  grid: BridgeSpectrogram(
                    durationSeconds: 1,
                    startSeconds: 0,
                    endSeconds: 1,
                    columns: 1,
                    bins: 1,
                    values: Uint8List.fromList([51]),
                  ),
                  originSeconds: 0,
                  secondsPerPixel: 1 / 20,
                  left: 0,
                  right: 20,
                  height: 20,
                ),
              ),
            ),
          ),
        ),
      ),
    ));
    await tester
        .runAsync(() => Future<void>.delayed(const Duration(milliseconds: 50)));
    await tester.pump();
    final box =
        lane.currentContext!.findRenderObject()! as RenderRepaintBoundary;
    final bytes = await tester.runAsync(() async {
      final image = await box.toImage();
      final data = await image.toByteData();
      image.dispose();
      return data;
    });
    final low = theme.waveform.low;
    final at = (10 * 20 + 10) * 4;
    expect(bytes!.getUint8(at), closeTo(low.r * 51, 2));
    expect(bytes.getUint8(at + 1), closeTo(low.g * 51, 2));
    expect(bytes.getUint8(at + 2), closeTo(low.b * 51, 2));
    expect(low.r + low.g + low.b, greaterThan(0.3));
  });
}
