// The Roto tools over the picture, and the Roto brush's status row
// (docs/impl/roto.md §10 item 9, docs/07 §2.3.7).
//
// Every document operation here is genuine — the strokes really land in a real
// project through the real bridge. What is handed in are the two answers a test
// machine cannot have: which frame of a file is on screen (there is no file),
// and a propagated matte's edge (a matte is a minute of decoding and solving,
// which is `lumit-render`'s own job). Both are the seam `ViewerTrackLayer.fetch`
// already is, and both are asserted *through* rather than *about*.

import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/camera_track_display_frb.dart'
    show TrackSpanBar;
import 'package:lumit_flutter/panels/roto_display_frb.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_layer_map.dart';
import 'package:lumit_flutter/panels/viewer_roto.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/roto.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/widgets/escape_ladder.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  ({
    LumitState state,
    LumitUiState uiState,
    LayerReference layer,
    UuidValue? effect,
  }) withBrush({bool brush = true}) {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    UuidValue? effect;
    if (brush) {
      layer.addEffect(name: 'roto_brush');
      effect = layer.getEffects().single.id();
    }
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    return (
      state: p.state,
      uiState: p.uiState,
      layer: layer,
      effect: effect,
    );
  }

  /// The layer as the Viewer maps it, drawn at **half** magnification with its
  /// origin on the panel's origin.
  ///
  /// Half deliberately: an identity map would pass whether the gesture went
  /// through the comp→layer chain or straight through, and going straight
  /// through is exactly the mistake this exists to stop. At this scale a point
  /// on the panel is twice as far into the file.
  LayerBox boxFor(LayerReference layer) => LayerBox(
        layer: layer,
        id: layer.internallayerId,
        map: ViewerLayerMap.of(
          positionX: 0,
          positionY: 0,
          anchorX: 0,
          anchorY: 0,
          scaleXPercent: 100,
          scaleYPercent: 100,
          rotationDegrees: 0,
          origin: Offset.zero,
          viewScale: 0.5,
        ),
        bounds: const Size(1920, 1080),
        draggable: true,
        scalable: true,
        rotationDegrees: 0,
      );

  /// Mount the overlay on its own, with the two engine answers handed in.
  ///
  /// [frame] and [nudge] are separate on purpose: bumping `nudge` rebuilds the
  /// overlay without changing anything it draws from, which is what makes "once
  /// per frame, not once per rebuild" a countable claim.
  Future<void> mountOverlay(
    WidgetTester tester,
    ({
      LumitState state,
      LumitUiState uiState,
      LayerReference layer,
      UuidValue? effect,
    }) w, {
    required ValueNotifier<int> frame,
    required ValueNotifier<int> nudge,
    int view = 0,
    int seed = 0,
    ToolMode tool = ToolMode.rotoBrush,
    int Function(LayerReference, int)? sourceFrameOf,
    Float32List Function(UuidValue, int)? boundaryOf,
    bool Function(LayerReference, UuidValue, int)? solveFrameOf,
  }) async {
    w.uiState.tools.select(tool);
    final effect = w.effect;
    await tester.pumpWidget(hostPanel(
      state: w.state,
      uiState: w.uiState,
      size: const Size(500, 400),
      child: ValueListenableBuilder<int>(
        valueListenable: nudge,
        builder: (context, _, __) => Stack(
          children: [
            ViewerRotoLayer(
              active: true,
              tool: tool,
              state: w.state,
              uiState: w.uiState,
              boxes: [boxFor(w.layer)],
              target: effect == null
                  ? null
                  : (effect: effect, view: view, seed: seed),
              viewScale: 0.5,
              playheadFrame: frame.value,
              revision: w.uiState.model.heldRevision,
              onChanged: w.uiState.model.refresh,
              sourceFrameOf: sourceFrameOf ?? (_, f) => f * 2,
              boundaryOf: boundaryOf,
              // A stub, not the engine: there is no real file behind the
              // layer, and what this side owes is only that the ask is made —
              // asserted where a test cares by handing its own in.
              solveFrameOf: solveFrameOf ?? (_, __, ___) => false,
            ),
          ],
        ),
      ),
    ));
    await tester.pumpAndSettle();
  }

  Future<void> scribble(WidgetTester tester, Offset from) async {
    final gesture = await tester.startGesture(from);
    await tester.pump();
    for (var i = 0; i < 5; i++) {
      await gesture.moveBy(const Offset(12, 0));
      await tester.pump();
    }
    await gesture.up();
    await tester.pumpAndSettle();
  }

  List<BridgeRotoStroke> strokesOf(LayerReference layer) =>
      layer.getEffects().single.rotoStrokes();

  List<BridgeRotoPrompt> promptsOf(LayerReference layer) =>
      layer.getEffects().single.rotoPrompts();

  /// What the overlay was handed to draw, which is the only honest reading of
  /// a painter: the rings themselves are pixels on a canvas.
  RotoOverlayPainter painterOf(WidgetTester tester) => tester
      .widgetList<CustomPaint>(find.byType(CustomPaint))
      .map((p) => p.painter)
      .whereType<RotoOverlayPainter>()
      .single;

  test('each edge pixel is joined to the ones it touches', () {
    List<Set<int>> joins(List<double> boundary) {
      final flat = rotoEdgeJoins(Float32List.fromList(boundary));
      return [
        for (var i = 0; i < flat.length; i += 2) {flat[i], flat[i + 1]},
      ];
    }

    const corner = [4.0, 7.0, 5.0, 7.0, 6.0, 8.0, 6.0, 9.0, 20.0, 9.0];
    const want = [
      {0, 1},
      {1, 2},
      {2, 3},
    ];
    expect(joins(corner), want);
    expect(joins([for (final v in corner) v * 3]), want,
        reason: 'and on the coarser grid a busy edge is sent on');
  });

  group('The Roto tools over the picture (frb)', () {
    testWidgets('a scribble lands as a document stroke in source pixels',
        (tester) async {
      final w = withBrush();
      final frame = ValueNotifier(0);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      await mountOverlay(tester, w, frame: frame, nudge: nudge);

      expect(strokesOf(w.layer), isEmpty);
      await scribble(tester, const Offset(100, 80));

      final strokes = strokesOf(w.layer);
      expect(strokes, hasLength(1), reason: 'one drag, one stroke');
      final stroke = strokes.single;
      expect(stroke.kind, BridgeRotoStrokeKind.foreground,
          reason: 'a plain drag claims the subject');
      expect(stroke.points.length, greaterThanOrEqualTo(4),
          reason: 'the path the pointer took, thinned, not one dab');
      expect(stroke.points.length.isEven, isTrue, reason: 'x, y pairs');
      // Half magnification, so the panel's (100, 80) is the file's (200, 160).
      // This is the whole rule in one assertion: the number stored is the
      // file's own pixel, not the panel's and not the composition's.
      expect(stroke.points[0], closeTo(200, 1));
      expect(stroke.points[1], closeTo(160, 1));
      expect(stroke.points[stroke.points.length - 2], closeTo(320, 2));
      expect(stroke.radius, w.uiState.tools.rotoSize / 2);
    });

    testWidgets('Escape abandons a scribble that is still being drawn',
        (tester) async {
      final w = withBrush();
      final frame = ValueNotifier(0);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      await mountOverlay(tester, w, frame: frame, nudge: nudge);

      final gesture = await tester.startGesture(const Offset(100, 80));
      await gesture.moveBy(const Offset(40, 0));
      await tester.pump();
      expect(EscapeLadder.press(), isTrue);
      await gesture.moveBy(const Offset(40, 0));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      expect(strokesOf(w.layer), isEmpty);
    });

    testWidgets('Alt claims the background instead', (tester) async {
      final w = withBrush();
      final frame = ValueNotifier(0);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      await mountOverlay(tester, w, frame: frame, nudge: nudge);

      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await scribble(tester, const Offset(60, 60));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);

      expect(strokesOf(w.layer).single.kind, BridgeRotoStrokeKind.background);
    });

    /// The base frame is a **source** frame, and the engine is what maps one to
    /// the other — the layer's start offset and its Retime map both live in the
    /// document. The handed-in mapping doubles the composition frame, so a base
    /// that came from the playhead instead would read 9 rather than 18.
    testWidgets('the first scribble sets the base to the source frame',
        (tester) async {
      final w = withBrush();
      final frame = ValueNotifier(9);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      await mountOverlay(tester, w, frame: frame, nudge: nudge);

      expect(rotoStatus(layer: w.layer, effect: w.effect!).baseFrame, isNull);
      await scribble(tester, const Offset(70, 70));

      final status = rotoStatus(layer: w.layer, effect: w.effect!);
      expect(status.baseFrame, 18, reason: 'the file\'s frame, not the comp\'s');
      expect(strokesOf(w.layer).single.frame, 18);

      frame.value = 40;
      nudge.value++;
      await tester.pumpAndSettle();
      await scribble(tester, const Offset(90, 120));
      expect(rotoStatus(layer: w.layer, effect: w.effect!).baseFrame, 18);
      expect(strokesOf(w.layer).last.frame, 80);
    });

    /// No bridge call per rebuild, and `bridge_call_budget_test` is the gate:
    /// the overlay's answers are held against the frame, the document and a
    /// propagation landing, so a rebuild draws them again and asks nothing.
    testWidgets('the edge is read once per frame and not once per rebuild',
        (tester) async {
      final w = withBrush();
      // A brush with no base frame has no edge to read.
      final staged = w.layer.getEffects();
      staged.single.rotoSetBaseFrame(frame: 6);
      w.layer.setEffects(effects: staged);
      final frame = ValueNotifier(3);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      var reads = 0;
      await mountOverlay(
        tester,
        w,
        frame: frame,
        nudge: nudge,
        view: rotoViewBoundary,
        boundaryOf: (_, f) {
          reads++;
          return Float32List.fromList([10, 10, 20, 20]);
        },
      );
      expect(reads, 1, reason: 'once, when the overlay went up');

      for (var i = 0; i < 12; i++) {
        nudge.value++;
        await tester.pump();
      }
      expect(reads, 1, reason: 'twelve rebuilds asked the store nothing');

      frame.value = 4;
      nudge.value++;
      await tester.pumpAndSettle();
      expect(reads, 2, reason: 'and a new frame is a new answer');
    });

    /// A first scribble on a layer with no Roto brush adds the brush **and**
    /// files the stroke — one op, one undo step — because the stroke rides
    /// inside the new instance. This failed before the fix: the gesture was
    /// refused with a notice, which the owner judged to read as the tool
    /// being broken.
    testWidgets('a first scribble on a bare layer is brush and stroke, '
        'one undo step', (tester) async {
      final w = withBrush(brush: false);
      final frame = ValueNotifier(0);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      final solved = <(UuidValue, int)>[];
      await mountOverlay(tester, w,
          frame: frame,
          nudge: nudge,
          solveFrameOf: (_, effect, at) {
            solved.add((effect, at));
            return false;
          });

      expect(w.layer.getEffects(), isEmpty);
      await scribble(tester, const Offset(100, 80));

      final effects = w.layer.getEffects();
      expect(effects, hasLength(1), reason: 'the scribble brought the brush');
      final strokes = effects.single.rotoStrokes();
      expect(strokes, hasLength(1), reason: 'and the stroke rode inside it');
      expect(strokes.single.kind, BridgeRotoStrokeKind.foreground);
      final effect = effects.single.id();
      expect(rotoStatus(layer: w.layer, effect: effect).baseFrame, 0,
          reason: 'the first stroke set the base');
      expect(w.state.notice.value, isNull, reason: 'nothing was refused');
      expect(solved, [(effect, 0)],
          reason: 'and release asked for that frame\'s own solve');

      w.state.project!.undo();
      expect(w.layer.getEffects(), isEmpty,
          reason: 'one undo takes brush and stroke together: one gesture, '
              'one step');
    });

    /// With the seed row on Segment a tap is a prompt for the model, and it
    /// goes through the same comp→layer chain a scribble does: the panel's
    /// (100, 80) at half magnification is the file's (200, 160), which is the
    /// whole coordinate rule in one assertion.
    testWidgets('a tap lands as a prompt in source pixels when the seed row '
        'says Segment', (tester) async {
      final w = withBrush();
      final frame = ValueNotifier(9);
      final nudge = ValueNotifier(0);
      addTearDown(frame.dispose);
      addTearDown(nudge.dispose);
      final solved = <(UuidValue, int)>[];
      await mountOverlay(tester, w,
          frame: frame,
          nudge: nudge,
          seed: rotoSeedSegment,
          solveFrameOf: (_, effect, at) {
            solved.add((effect, at));
            return false;
          });

      await tester.tapAt(const Offset(100, 80));
      await tester.pumpAndSettle();

      expect(strokesOf(w.layer), isEmpty,
          reason: 'a tap on Segment is a prompt, not a one-point stroke');
      final prompts = promptsOf(w.layer);
      expect(prompts, hasLength(1));
      final prompt = prompts.single;
      expect(prompt.points, hasLength(2), reason: 'one tap, one point');
      expect(prompt.points[0], closeTo(200, 1));
      expect(prompt.points[1], closeTo(160, 1));
      expect(prompt.labels, [1], reason: 'a plain tap is on the subject');
      expect(prompt.frame, 18, reason: 'the file\'s frame, not the comp\'s');
      expect(rotoStatus(layer: w.layer, effect: w.effect!).baseFrame, 18,
          reason: 'the first tap set the base, as a first stroke does');
      expect(solved, [(w.effect!, 18)],
          reason: 'and release asked for that frame\'s own solve');

      // The document moved, so the overlay re-reads on the next rebuild,
      // which is what `onChanged` does in the application and what the nudge
      // stands in for here.
      nudge.value++;
      await tester.pumpAndSettle();
      expect(painterOf(tester).prompts, hasLength(1),
          reason: 'the overlay was handed the tap to ring');
    });
  });

  group('The Roto brush status row (frb)', () {
    BridgeRotoStatus status({
      BridgeRotoStage stage = BridgeRotoStage.done,
      int done = 0,
      int total = 0,
      int? first,
      int? last,
      int clipFrames = 0,
      int? base,
      int strokes = 0,
      int prompts = 0,
      bool segments = false,
      BridgeRotoFailure? failure,
    }) =>
        BridgeRotoStatus(
          stage: stage,
          done: done,
          total: total,
          reused: 0,
          firstFrame: first,
          lastFrame: last,
          clipFrames: clipFrames,
          failure: failure,
          baseFrame: base,
          strokes: strokes,
          prompts: prompts,
          segments: segments,
        );

    Future<void> mountRow(
      WidgetTester tester,
      ({
        LumitState state,
        LumitUiState uiState,
        LayerReference layer,
        UuidValue? effect,
      }) w,
      BridgeRotoStatus reading,
    ) async {
      await tester.pumpWidget(hostPanel(
        state: w.state,
        uiState: w.uiState,
        size: const Size(340, 200),
        child: RotoDisplayFrb(
          layer: w.layer,
          effectId: w.effect!,
          playheadFrame: 0,
          onChanged: () {},
          pressed: 0,
          fetch: () => reading,
        ),
      ));
      await tester.pumpAndSettle();
    }

    testWidgets('propagation counts the requested frames until the matte lands',
        (tester) async {
      final w = withBrush();
      const bar = ValueKey('fx-roto-span');
      await mountRow(
        tester,
        w,
        status(stage: BridgeRotoStage.solving, done: 3, total: 10),
      );
      final reading = tester.widget<TrackSpanBar>(find.byKey(bar));
      expect(reading.analysed, 3);
      expect(reading.total, 10);
      await tester.pumpWidget(const SizedBox.shrink());
      await mountRow(
        tester,
        w,
        status(first: 20, last: 29, base: 24, clipFrames: 8000),
      );
      expect(find.byKey(bar), findsNothing);
      final stopped = status(
        stage: BridgeRotoStage.cancelled,
        first: 20,
        last: 29,
        base: 24,
        clipFrames: 8000,
      );
      final line = find.byKey(const ValueKey('fx-roto-status'));
      expect(tester.widget<Text>(line).data, isNot(rotoStatusSentence(stopped)));
    });

    testWidgets('a missing model says so and offers the Addons page',
        (tester) async {
      final w = withBrush();
      expect(rotoFailureSentence(BridgeRotoFailure.modelFailed),
          l10n.rotoFailedModelFailed);
      expect(rotoFailureSentence(BridgeRotoFailure.modelMissing),
          isNot(rotoFailureSentence(BridgeRotoFailure.modelFailed)));

      await mountRow(
        tester,
        w,
        status(
            stage: BridgeRotoStage.failed,
            failure: BridgeRotoFailure.modelMissing),
      );
      expect(
        tester
            .widget<Text>(find.byKey(const ValueKey('fx-roto-status')))
            .data,
        l10n.rotoFailedModelMissing,
      );
      expect(find.byKey(const ValueKey('fx-roto-open-addons')), findsOneWidget);
    });
  });
}
