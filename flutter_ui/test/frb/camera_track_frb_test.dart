// The Camera track effect's interface: its buttons, its status line, its point
// cloud, and the badge a solve-linked Camera layer wears.
//
// Every document operation here is genuine; see frb_test_support.dart. What is
// *not* genuine is the solve behind the point cloud, and it cannot be: a solve
// is the answer to a minutes-long analysis of a real media file, and driving one
// is `lumit-render`'s own job (docs/impl/tracking.md §5b). What the *engine*
// does with a solve — where a point lands, where a Null goes, what the bake
// writes — is asserted in Rust, in `crates/lumit-bridge/src/api/tests.rs`. What
// is asserted here is what this side does: draws a dot per point, picks them,
// and asks the engine once per frame rather than once per rebuild.

import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_track.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/track.dart';
import 'package:lumit_flutter/src/rust/api/track/pick.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  group('Camera track (frb)', () {
    ({LumitState state, LumitUiState uiState, LayerReference layer})
        withTrackedLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      comp.addFootageLayer(footage: footage);
      final layer = comp.getLayers().single;
      layer.addEffect(name: 'camera_track');
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    testWidgets('an Action row is a button, and pressing it is an event',
        (tester) async {
      final p = withTrackedLayer();
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();

      final effect = p.layer.getEffects().single.id();
      final analyse = find.byKey(ValueKey<String>('fx-action-$effect-analyse'));
      final cancel = find.byKey(ValueKey<String>('fx-action-$effect-cancel'));
      expect(analyse, findsOneWidget,
          reason: 'an Action parameter draws a button, not a value field');
      expect(cancel, findsOneWidget);
      expect(find.text('Analyse'), findsOneWidget);

      expect(
          find.byKey(const ValueKey('fx-camera-track-status')), findsOneWidget);
      expect(find.text('Not analysed yet'), findsOneWidget);

      // Pressing is an **event**: no undo entry, nothing written. This
      // fixture's media does not exist, so Analyse is refused — and a refusal
      // must not throw out of the button.
      final before = p.state.project!.isDirty();
      await tester.tap(analyse);
      await tester.pump();
      expect(p.state.project!.isDirty(), before,
          reason: 'a press is an event, not an edit');

      // Cancel *is* accepted with nothing running, and the engine records it —
      // which is how this proves the press reached the engine at all and that
      // the status row re-reads on a press. Without the wiring the line would
      // still say "Not analysed yet".
      await tester.tap(cancel);
      await tester.pump();
      expect(find.text('Analysis stopped'), findsOneWidget);
      expect(find.text('Not analysed yet'), findsNothing);
      expect(p.state.project!.isDirty(), before,
          reason: 'and neither press is an edit');
    });

    /// A cloud that does not depend on a solve existing — see the file header.
    List<BridgeTrackPoint> cloud() => const [
          BridgeTrackPoint(track: 1, x: 100, y: 100, depth: 1.0, poor: false),
          BridgeTrackPoint(track: 2, x: 300, y: 100, depth: 0.5, poor: false),
          BridgeTrackPoint(track: 3, x: 500, y: 400, depth: 0.0, poor: false),
        ];

    /// The overlay alone, over a picture that fills the panel one comp pixel to
    /// one panel pixel, so a point's composition coordinates are also where to
    /// tap.
    Future<List<int>> mountCloud(
      WidgetTester tester,
      ({LumitState state, LumitUiState uiState, LayerReference layer}) p, {
      ValueNotifier<int>? frame,
      ValueNotifier<int>? generation,
      List<List<int>>? surfaces,
    }) async {
      // A one-slot counter rather than a local, so the caller can watch it
      // keep not moving.
      final asked = <int>[0];
      final at = frame ?? ValueNotifier<int>(0);
      await tester.pumpWidget(hostPanel(
        size: const Size(640, 480),
        state: p.state,
        uiState: p.uiState,
        child: ValueListenableBuilder<int>(
          valueListenable: at,
          builder: (context, n, _) => Stack(
            children: [
              Positioned.fill(
                  child: ViewerTrackLayer(
                tracked: p.layer,
                selecting: true,
                fitted: const Rect.fromLTWH(0, 0, 640, 480),
                compSize: const Size(640, 480),
                playheadFrame: n,
                revision: null,
                generation: generation?.value ?? 0,
                accent: const Color(0xFF00FF00),
                mark: const Color(0xFFFFFFFF),
                surface: const Color(0xFF00FF00),
                poor: const Color(0xFFFF8800),
                fetchSurface: (_, tracks, __) {
                  surfaces?.add(tracks);
                  return BridgeTrackSurface(
                    rim: Float64List.fromList([90, 90, 110, 90, 100, 110]),
                    cross: Float64List.fromList(
                        [95, 100, 105, 100, 100, 95, 100, 105]),
                  );
                },
                onChanged: () {},
                fetch: (_, __) {
                  asked[0] += 1;
                  return cloud();
                },
              )),
            ],
          ),
        ),
      ));
      await tester.pump();
      return asked;
    }

    testWidgets('a dot is drawn per solved point, and a click picks one',
        (tester) async {
      final p = withTrackedLayer();
      final frame = ValueNotifier(0), generation = ValueNotifier(0);
      await mountCloud(tester, p, frame: frame, generation: generation);

      final painted = tester.widget<CustomPaint>(find.byKey(
        const ValueKey('viewer-track-points'),
      ));
      final painter = painted.painter! as TrackPointPainter;
      expect(painter.points.length, 3);
      expect(painter.points.where((p) => p.picked), isEmpty);
      expect(painter.points.first.depth, 1.0);

      expect(
          find.byKey(const ValueKey('viewer-track-create-null')), findsNothing);

      await tester.tapAt(const Offset(100, 100));
      await tester.pump();
      final one = (tester
          .widget<CustomPaint>(find.byKey(
            const ValueKey('viewer-track-points'),
          ))
          .painter! as TrackPointPainter);
      expect(one.points.where((p) => p.picked).length, 1);
      generation.value = frame.value = 1;
      await tester.pump();
      expect(
          find.byKey(const ValueKey('viewer-track-create-null')), findsNothing,
          reason: 'a new analysis numbers its points afresh');
      await tester.tapAt(const Offset(100, 100));
      await tester.pump();
      expect(find.byKey(const ValueKey('viewer-track-create-null')),
          findsOneWidget);
      for (final id in ['text', 'solid', 'shadow', 'delete']) {
        expect(find.byKey(ValueKey('viewer-track-create-$id')), findsOneWidget);
      }

      await tester.tapAt(const Offset(600, 40));
      await tester.pump();
      expect(
        (tester
                .widget<CustomPaint>(find.byKey(
                  const ValueKey('viewer-track-points'),
                ))
                .painter! as TrackPointPainter)
            .points
            .where((p) => p.picked),
        isEmpty,
      );
    });

    testWidgets('the cloud is asked for once per frame, not once per rebuild',
        (tester) async {
      final p = withTrackedLayer();
      final frame = ValueNotifier<int>(0);
      addTearDown(frame.dispose);
      final asked = await mountCloud(tester, p, frame: frame);
      expect(asked[0], 1, reason: 'one read when the overlay appears');

      // Rebuild the overlay, and select in it, without moving the playhead:
      // the number must not move, which is what the bridge-call budget exists
      // to protect.
      for (var i = 0; i < 6; i++) {
        frame.notifyListeners();
        await tester.pump();
      }
      await tester.tapAt(const Offset(100, 100));
      await tester.pump();
      await tester.tapAt(const Offset(300, 100));
      await tester.pump();
      expect(asked[0], 1, reason: 'a rebuild is not a new frame');

      frame.value = 1;
      await tester.pump();
      expect(asked[0], 2);
      frame.value = 2;
      await tester.pump();
      expect(asked[0], 3);
    });

    testWidgets('a disc lies under the pointer and under the selection',
        (tester) async {
      final p = withTrackedLayer();
      final asked = <List<int>>[];
      await mountCloud(tester, p, surfaces: asked);
      List<TrackDisc> discs() => (tester
              .widget<CustomPaint>(
                  find.byKey(const ValueKey('viewer-track-surface')))
              .painter! as TrackSurfacePainter)
          .discs;
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: const Offset(600, 40));
      addTearDown(mouse.removePointer);
      await mouse.moveTo(const Offset(200, 200));
      await tester.pump();
      expect(asked, isEmpty);
      expect(discs(), isEmpty);

      await mouse.moveTo(const Offset(102, 100));
      await mouse.moveTo(const Offset(99, 101));
      await tester.pump();
      expect(asked, [
        [1]
      ]);
      expect(discs().single.rim, hasLength(3));

      await tester.tapAt(const Offset(100, 100));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(const Offset(300, 100));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump();
      expect(asked.last, [1, 2]);
      expect(discs().last.strength, 1);

      p.uiState.activePane.value = Panel.viewer.pane();
      expect(p.uiState.deleteClaim?.call(), isTrue);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(
          find.byKey(const ValueKey('viewer-track-create-null')), findsNothing);
    });

    testWidgets('a linked camera wears the badge and converts to keyframes',
        (tester) async {
      final p = withTrackedLayer();
      final camera = p.uiState.selectedComp!.addCameraLayer();
      // No solve exists in this process, so the link resolves nowhere — which
      // is a state the badge has to be able to say out loud rather than a
      // reason to draw nothing.
      setCameraSolveLink(
        camera: camera,
        tracked: p.layer.internallayerId,
      );
      p.uiState
        ..selectedLayer.value = camera
        ..setSelection([camera]);
      p.uiState.model.refresh();

      p.uiState.workspace.interface.transformInEffectControls = true;
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      await tester.pump();

      expect(
          find.byKey(const ValueKey('tf-camera-link-badge')), findsOneWidget);
      expect(cameraLink(camera: camera, frame: 0).state,
          BridgeLinkState.unresolved);

      await tester.tap(find.byKey(const ValueKey('tf-camera-link-convert')));
      await tester.pump();

      // Read back through the model, not through the widget: the claim is that
      // the document changed.
      final after = cameraLink(camera: camera, frame: 0);
      expect(after.state, BridgeLinkState.unlinked);
      expect(after.tracked, isNull);
      expect(camera.getTransform().positionX is BridgeScalar_Keyframed, isTrue,
          reason: 'the bake writes one key per frame');
    });

  }, skip: !engineAvailable);
}
