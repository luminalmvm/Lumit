
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart' show evaluateKeys;
import 'package:lumit_flutter/panels/key_block.dart';
import 'package:lumit_flutter/panels/key_warp.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_key_block_frb.dart';
import 'package:lumit_flutter/panels/timeline_lane_area_frb.dart';
import 'package:lumit_flutter/panels/timeline_snap.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

class _Entry extends Fake implements BridgeLayerEntry {}

void main() {
  testWidgets('a block of keys moved near the playhead catches on it',
      (tester) async {
    final stretch = ValueNotifier<KeyStretch?>(null);
    addTearDown(stretch.dispose);
    KeyStretch? moved;
    SelectedKey key(int index, double frame) => SelectedKey(
          entry: _Entry(),
          row: const FoldGroupRow(
              path: 'p', label: 'p', open: false, depth: 1),
          rowId: 'row',
          index: index,
          frame: frame,
          top: 0,
          height: 22,
        );
    await tester.pumpWidget(Directionality(
      textDirection: TextDirection.ltr,
      child: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(
          width: 400,
          height: 40,
          child: KeyBlockMoveGrab(
            places: [key(0, 10), key(1, 40)],
            axis: const TimelineAxis(frames: 100, width: 400, inset: 0),
            stretch: stretch,
            magnet: true,
            snapTargets: const [
              SnapTarget(10, SnapKind.keyframe),
              SnapTarget(60, SnapKind.playhead),
            ],
            onMove: (by) => moved = by,
          ),
        ),
      ),
    ));
    await tester.dragFrom(const Offset(100, 11), const Offset(72, 0),
        touchSlopX: 0);
    expect(moved?.frameOf(40, whole: true), 60);
  });

  test('a warped block draws the warped curve between its keys', () {
    BridgeKeyframe key(double frame, double value, KeyWarp? by) {
      BridgeSideInterp side(double speed) {
        final s = BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: 0.4));
        return by?.sideOf(s, fps: 10) ?? s;
      }

      return BridgeKeyframe(
        time: BridgeRational(
            num: ((by?.frameOf(frame) ?? frame) * 100).round(), den: 1000),
        value: by?.valueOf(frame, value) ?? value,
        interpIn: side(-12),
        interpOut: side(30),
      );
    }

    List<BridgeKeyframe> curve([KeyWarp? by]) =>
        [key(10, 20, by), key(50, 80, by)];

    for (final warp in const [
      KeyWarp(atValue: 50, value: -1),
      KeyWarp(atFrame: 10, atValue: 20, time: 1.5, value: 0.5),
      KeyWarp(atFrame: 50, skew: 2),
    ]) {
      for (final frame in [17.0, 30.0, 44.0]) {
        final was = evaluateKeys(curve(), frame / 10);
        final now = evaluateKeys(curve(warp), warp.frameOf(frame) / 10);
        expect(now, closeTo(warp.valueOf(frame, was), 1e-3));
      }
    }
  });

  test('an even corner drag scales both ways by one amount', () {
    final (time, value) = cornerScale(
        reach: (100, -50), travel: (50, -25), perFrame: 2, even: true);
    expect(time, closeTo(1.5, 1e-9));
    expect(value, time);
    final (least, _) = cornerScale(
        reach: (100, -50), travel: (-400, 0), perFrame: 2, even: false);
    expect(least, minBlockSpan / 50, reason: 'time never turns round');
  });

  group('KeyStretch', () {
    test('scales every key proportionally between the two ends', () {
      const s = KeyStretch(keys: {}, anchor: 0, from: 100, to: 200);
      expect(s.frameOf(0, whole: false), 0, reason: 'the anchor stays put');
      expect(s.frameOf(100, whole: false), 200,
          reason: 'the dragged end lands where it was dragged');
      expect(s.frameOf(25, whole: false), 50);
      expect(s.frameOf(50, whole: false), 100,
          reason: 'a key a quarter along is still a quarter along');
    });

    test('lands on whole frames when the magnet is on', () {
      const s = KeyStretch(keys: {}, anchor: 0, from: 30, to: 41);
      final loose = s.frameOf(10, whole: false);
      expect(loose, closeTo(13.667, 0.001), reason: 'exact without the magnet');
      expect(s.frameOf(10, whole: true), 14, reason: 'rounded with it');
    });

    test('a block put back where it began moves nothing', () {
      const s = KeyStretch(keys: {}, anchor: 0, from: 30, to: 30);
      expect(s.frameOf(10.4, whole: true), 10.4);
    });

    test('a zero-span block scales by one rather than by infinity', () {
      const s = KeyStretch(keys: {}, anchor: 40, from: 40, to: 90);
      expect(s.scale, 1);
      expect(s.frameOf(40, whole: false), 40);
    });
  });

  group('clampStretch', () {
    /// A handle dragged onto its anchor would ask for a curve with two keys on
    /// one time, which the engine must refuse; one dragged past it would
    /// invert the block, which is Reverse's job.
    test('keeps a minimum span on the side the end started', () {
      expect(clampStretch(anchor: 0, from: 100, to: 50), 50,
          reason: 'well inside the bound, untouched');
      expect(clampStretch(anchor: 0, from: 100, to: 0), minBlockSpan);
      expect(clampStretch(anchor: 0, from: 100, to: -40), minBlockSpan,
          reason: 'never through the anchor');
    });
  });

  group('reversedFrames', () {
    test('answers in the order it was asked', () {
      expect(reversedFrames([40, 10, 20]), [10, 40, 30]);
    });
  });

  group('staggeredFrame', () {
    test('pushes each row one step further than the row above', () {
      double at(int rank) => staggeredFrame(100,
          rank: rank, rows: 3, step: 4, order: StaggerOrder.topDown);
      expect(at(0), 100, reason: 'the top row keeps its timing');
      expect(at(1), 104);
      expect(at(2), 108);
    });
  });
}
