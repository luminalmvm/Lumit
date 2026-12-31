// A dense lane costs a handful of widgets, not one per key.
//
// An imported After Effects camera arrives with a baked keyframe per frame —
// thousands per property — and the lane used to build a `Positioned` +
// `MouseRegion` + `GestureDetector` for every one of them, which put the whole
// panel's rebuild, layout and hit-testing in the tens of thousands of widgets
// the moment such a layer was twirled open (the ~10 fps report on the real
// project). Past `keyLaneSlotBudget` the lane now mounts one hit-strip that
// resolves the key from the pointer; below it, the per-key widgets — and the
// widget keys the other timeline tests drive by name — are exactly as before.
//
// The painter half is pinned too: marks outside the canvas clip are never
// walked into paths, so a lane tens of thousands of pixels wide costs what the
// window shows, not what the comp holds.

import 'dart:ui' as ui;


import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/key_block.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart';
import 'package:lumit_flutter/panels/timeline_bar_frb.dart' show paintSummaryFrames;
import 'package:lumit_flutter/panels/timeline_metrics_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_key_block_frb.dart';
import 'package:lumit_flutter/panels/timeline_key_lane_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

/// A layer entry with only the fields the lane reads filled in — the same
/// stub the razor test builds, because [KeyLane] never looks inside it.
///
/// [transform] is for the tests that *do* look inside: a shut layer's summary
/// row is gathered from whatever the layer has keyed.
BridgeLayerEntry _entry({BridgeTransform? transform}) {
  final id = UuidValue.fromString(const Uuid().v4());
  return BridgeLayerEntry(
    layer: LayerReference(
      internalprojectId: id,
      internalcompId: id,
      internallayerId: id,
    ),
    info: BridgeLayerInfo(
      hasTimelineSpan: true,
      pitchFollowsSpeed: false,
      sends: const [],
      audioGainDb: 0,
      automationMode: BridgeAutomationMode.read,
      soloSafe: false,
      collapseForced: false,
      volumeDb: const BridgeScalar.static_(0),
      pan: const BridgeScalar.static_(0),
      wired: false,
      name: 'camera',
      kind: BridgeLayerKind.solid,
      switches: const BridgeLayerSwitches(
        visible: true,
        audible: true,
        locked: false,
        solo: false,
        threeD: false,
        fx: true,
        motionBlur: false,
        collapse: false,
        shy: false,
        acceptsLights: true,
      ),
      blend: 0,
      span: const BridgeSpan(
        inPoint: BridgeRational(num: 0, den: 1),
        outPoint: BridgeRational(num: 1, den: 1),
        startOffset: BridgeRational(num: 0, den: 1),
      ),
      inFrame: 0,
      outFrame: 200,
      clips: const [],
      transform: transform ?? _still,
      axisModes: const BridgeAxisModes(
        anchor: BridgeAxisMode.combined,
        position: BridgeAxisMode.combined,
        scale: BridgeAxisMode.linked,
      ),
      effects: const [],
      styles: const [],
      drivers: const [],
      label: 0,
      masks: const [],
      paint: const [],
      shapeContents: const [],
      markers: const [],
      flowInputRate: const BridgeScalar.static_(0),
      trackCorrected: false,
    ),
  );
}

const _still = BridgeTransform(
  orient: BridgeOrient.off,
  anchorX: BridgeScalar.static_(0),
  anchorY: BridgeScalar.static_(0),
  positionX: BridgeScalar.static_(0),
  positionY: BridgeScalar.static_(0),
  positionZ: BridgeScalar.static_(0),
  scaleX: BridgeScalar.static_(100),
  scaleY: BridgeScalar.static_(100),
  rotation: BridgeScalar.static_(0),
  rotationX: BridgeScalar.static_(0),
  rotationY: BridgeScalar.static_(0),
  opacity: BridgeScalar.static_(100),
);

BridgeTransform _keyed({
  List<BridgeKeyframe> position = const [],
  List<BridgeKeyframe> rotation = const [],
  List<BridgeKeyframe> opacity = const [],
}) =>
    BridgeTransform(
      orient: BridgeOrient.off,
      anchorX: const BridgeScalar.static_(0),
      anchorY: const BridgeScalar.static_(0),
      positionX: BridgeScalar.keyframed(position),
      positionY: const BridgeScalar.static_(0),
      positionZ: const BridgeScalar.static_(0),
      scaleX: const BridgeScalar.static_(100),
      scaleY: const BridgeScalar.static_(100),
      rotation: BridgeScalar.keyframed(rotation),
      rotationX: const BridgeScalar.static_(0),
      rotationY: const BridgeScalar.static_(0),
      opacity: BridgeScalar.keyframed(opacity),
    );

List<BridgeKeyframe> _bakedKeys(int count) => [
      for (var i = 0; i < count; i++)
        BridgeKeyframe(
          time: BridgeRational(num: i, den: 25),
          value: i.toDouble(),
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        ),
    ];

void main() {
  test('a narrow clip at fractional zoom still paints its keyframe', () async {
    const axis = TimelineAxis(frames: 20, width: 20, inset: 0);
    final recorder = ui.PictureRecorder();
    paintSummaryFrames(
        Canvas(recorder),
        const Rect.fromLTRB(4.8, 0, 12.9, 20),
        axis,
        const [5],
        (colour: LumitTheme.opaqueWhite, outlined: false));
    final picture = recorder.endRecording();
    final image = await picture.toImage(20, 20);
    final pixels = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    image.dispose();
    picture.dispose();
    expect(pixels!.getUint8((10 * 20 + 8) * 4 + 3), greaterThan(0));
  });

  const laneWidth = 806.0;
  const rowId = 'layer/transform/volume';

  Widget harness(
    List<BridgeKeyframe> keys, {
    int? frames,
    void Function(int, bool)? onSelectKey,
    ValueChanged<KeyStretch>? onMoveKeys,
    void Function(int, Offset)? onKeyMenu,
    VoidCallback? onGround,
  }) {
    frames ??= keys.length;
    return Directionality(
      textDirection: TextDirection.ltr,
      child: ThemeScope(
        theme: LumitTheme.dark(),
        animationLevel: AnimationLevel.none,
        showTooltips: false,
        child: Center(
          child: SizedBox(
            width: laneWidth,
            height: 16,
            child: Stack(children: [
              Positioned.fill(
                child: Listener(
                  behavior: HitTestBehavior.opaque,
                  onPointerDown: (_) => onGround?.call(),
                ),
              ),
              KeyLane(
              entry: _entry(),
              row: const FoldVolumeRow(depth: 2),
              rowId: rowId,
              keys: keys,
              axis: TimelineAxis(frames: frames, width: laneWidth),
              fps: 25,
              fpsNum: 25,
              fpsDen: 1,
              magnet: false,
              barShift: 0,
              snapTargets: const [],
              selectedKeys: const {},
              stretch: ValueNotifier<KeyStretch?>(null),
              onSelectKey: onSelectKey ?? (_, __) {},
              onKeyMenu: onKeyMenu ?? (_, __) {},
              onMoveKeys: onMoveKeys ?? (_) {},
              onChanged: () {},
              ),
            ]),
          ),
        ),
      ),
    );
  }

  testWidgets('a dense lane mounts the strip, not a widget per key',
      (tester) async {
    await tester.pumpWidget(harness(_bakedKeys(2000)));
    expect(
      find.byKey(const ValueKey<String>('tl-key-strip-$rowId')),
      findsOneWidget,
    );
    expect(
      find.byKey(const ValueKey<String>('tl-key-slot-$rowId#0')),
      findsNothing,
    );
    var elements = 0;
    void count(Element e) {
      elements += 1;
      e.visitChildren(count);
    }

    WidgetsBinding.instance.rootElement!.visitChildren(count);
    expect(elements, lessThan(100),
        reason: 'a 2,000-key lane grew $elements elements');
  });

  testWidgets('the strip still selects and drags the key under the pointer',
      (tester) async {
    final selected = <int>[];
    KeyStretch? moved;
    final keys = _bakedKeys(200);
    await tester.pumpWidget(harness(
      keys,
      onSelectKey: (i, _) => selected.add(i),
      onMoveKeys: (m) => moved = m,
    ));
    final strip = find.byKey(const ValueKey<String>('tl-key-strip-$rowId'));
    final axis = TimelineAxis(frames: 200, width: laneWidth);
    final origin = tester.getTopLeft(strip);
    final at = origin + Offset(axis.xOf(100), 8);
    final gesture = await tester.startGesture(at);
    await gesture.moveBy(const Offset(60, 0));
    await tester.pump();
    await gesture.up();
    await tester.pump();
    expect(selected, [100], reason: 'the drag should have taken key 100');
    expect(moved, isNotNull, reason: 'the release should commit the travel');
  });

  testWidgets('the strip leaves the ground between keys to the marquee',
      (tester) async {
    var ground = 0;
    await tester.pumpWidget(harness(
      _bakedKeys(200),
      frames: 2000,
      onGround: () => ground++,
    ));
    final strip = find.byKey(const ValueKey<String>('tl-key-strip-$rowId'));
    final axis = TimelineAxis(frames: 2000, width: laneWidth);
    final origin = tester.getTopLeft(strip);
    await tester.tapAt(origin + Offset(axis.xOf(1000), 8));
    expect(ground, 1);
  });

  test('the painter walks the clip, not the comp', () {
    final frames = [for (var i = 0; i < 10000; i++) i.toDouble()];
    final axis = TimelineAxis(frames: 10000, width: 40000);
    final painter = LaneKeysPainter(
      frames: frames,
      selected: const {},
      axis: axis,
      colour: const Color(0xFF808080),
      chosen: const Color(0xFFFFFFFF),
    );
    final canvas = _CountingCanvas(const Rect.fromLTRB(0, 0, 800, 16));
    painter.paint(canvas, const Size(40000, 16));
    expect(canvas.paths, greaterThan(0));
    expect(canvas.paths, lessThan(300),
        reason: '${canvas.paths} paths drawn for an 800 px window');
  });

  /// **A shut layer's row draws places, not keys.** The summary row converted
  /// every key on the layer to a frame on every rebuild of the bar, so the
  /// baked camera paid for seventeen thousand conversions to draw two
  /// thousand diamonds, each one under six others.
  group("A shut layer's summary row", () {
    List<BridgeKeyframe> summaryOf(BridgeTransform transform) => layerRows(
          layers: [_entry(transform: transform)],
          open: const {},
          rowHeight: 16,
          hasAudio: const {},
        ).single.summaryKeys;

    test('draws one diamond a frame, not one a key', () {
      final baked = _bakedKeys(300);
      final summary =
          summaryOf(_keyed(position: baked, rotation: baked, opacity: baked));
      expect(summary.length, 300, reason: '900 keys stand on 300 frames');
      expect(
        summary.map((k) => rationalSeconds(k.time)).toSet().length,
        300,
        reason: 'and no time is named twice',
      );
    });
  });
}

class _CountingCanvas implements Canvas {
  final Rect clip;
  int paths = 0;
  _CountingCanvas(this.clip);

  @override
  void drawPath(ui.Path path, ui.Paint paint) => paths += 1;

  @override
  Rect getLocalClipBounds() => clip;

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}
