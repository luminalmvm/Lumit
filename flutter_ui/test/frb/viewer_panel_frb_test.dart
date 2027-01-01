// The Viewer on frb, against the real engine.
//
// The picture itself is not asserted here — what the worker publishes is a
// platform texture or a decoded frame, and neither arrives in a widget test.
// What is asserted is everything around it: the transport, the timecode, the
// magnification and channel pickers, the grid, and the move gizmo, all of which
// are the parts a user actually operates.
//
// Seven of them do still need a frame to *arrive*, because that arrival is what
// moves the playhead and bumps `frameArrived` — the engine drives playback,
// so a Viewer that is told nothing shows nothing and counts nothing.
// Those carry `skip: zeroCopyViewerUnavailable`, which is true only on a machine
// with no working zero-copy transport (see `frb_test_support.dart`). Today that
// means the Linux CI runner and its software Vulkan, so on CI these seven do not
// run at all. They are among the tests most worth having; the skip is a
// statement about the runner, not about them.
//
// Everywhere they wait for a first picture they wait with `coldWorkerRounds`,
// because a fresh project's worker builds its renderer before it reads a
// request and that is seconds on a machine with no warm shader cache. The
// waiting is what grew; every assertion is the one it always was.

@Tags(['opens-project'])
library;

import 'dart:io';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart' show cachedListParameters, pairIsPoint;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/icons/lumit_icon.dart' as glyph;
import 'package:lumit_flutter/icons/lumit_icons.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show transformPath;
import 'package:lumit_flutter/panels/viewer_noise_sample.dart' show noiseMeasures;
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_shapes.dart'
    show maskWithVertices;
import 'package:lumit_flutter/panels/viewer_camera.dart' show CameraPose;
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/panels/viewer_paint.dart';
import 'package:lumit_flutter/panels/viewer_rulers.dart';
import 'package:lumit_flutter/panels/viewer_tool_cursor.dart'
    show DrawnPointerRegion;
import 'package:lumit_flutter/panels/viewer_zoom.dart';
import 'package:lumit_flutter/state/dropper.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/motion_paths.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/settings.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/state/viewer_views.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/src/rust/api/audio.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/panels/shape_entries.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/widgets/dropper_overlay.dart';
import 'package:lumit_flutter/widgets/ui_scale.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

/// A dropper window big enough to answer for anywhere on the picture, so a drag
/// test can sweep the pointer without the read-back the engine would otherwise
/// have to do. The pixels ramp left to right, which is what makes a preview
/// that followed the pointer distinguishable from one that did not.
BridgeSampledPixels wholePicture({int width = 100, int height = 50}) {
  const side = dropperWindow;
  final centreX = width ~/ 2, centreY = height ~/ 2;
  final bytes = Uint8List(side * side * 4);
  const half = side ~/ 2;
  for (var row = 0; row < side; row++) {
    for (var col = 0; col < side; col++) {
      final x = centreX - half + col;
      final i = (row * side + col) * 4;
      bytes[i] = (x * 2).clamp(0, 255);
      bytes[i + 3] = 255;
    }
  }
  return BridgeSampledPixels(
    window: side,
    rgba: bytes,
    width: width,
    height: height,
    x: centreX,
    y: centreY,
    frame: 0,
    view: 0,
    layerAlone: false,
  );
}

void main() {
  setUpAll(initEngineForTests);

  group('Viewer (frb)', () {
    ({
      LumitState state,
      LumitUiState uiState,
      CompositionReference comp,
      LayerReference layer,
    }) withLayer() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final layer = comp.addAdjustmentLayer();
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      return (state: p.state, uiState: p.uiState, comp: comp, layer: layer);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: const Size(700, 500),
      ));
      await tester.pump();
    }

    /// Press a control on the Viewer bar, scrolling it into view first.
    ///
    /// **The bar scrolls when the panel is narrower than it wants** (docs/07
    /// §2.2), and this Viewer is 700 px — narrower than the bar has wanted
    /// since the clock went in front of the transport, and narrower again
    /// since the guides menu and the snapshot pair arrived. A tap on a
    /// control that has scrolled off the end lands on nothing and reads as a
    /// transport that does not work, which is exactly how it read the first
    /// time. Anyone on a narrow dock scrolls first too.
    Future<void> pressBar(WidgetTester tester, String key) async {
      final button = find.byKey(ValueKey<String>(key));
      await tester.ensureVisible(button);
      await tester.pump();
      await tester.tap(button);
      await tester.pump();
    }

    Future<void> pickViewRow(WidgetTester tester, String key) async {
      await pressBar(tester, 'viewer-guides-menu');
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey<String>(key)));
      await tester.pumpAndSettle();
    }

    testWidgets('a frame landing as the project is swapped does not throw',
        (tester) async {
      // Lantern's cache meter counts its composition's frames each time the
      // engine says the cache moved. Said while one project is taking the
      // place of another, the composition it holds is the old project's.
      final p = withLayer();
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(1100, 700),
        shape: ThemeShape.lantern,
      ));
      await tester.pump();
      expect(find.byKey(const ValueKey('viewer-cache-ready')), findsNothing,
          reason: 'nothing cached is nothing to say');

      await tester.runAsync(() => p.state.newProject(ask: false));
      p.uiState.cacheChanged.value++;

      expect(tester.takeException(), isNull);
    });

    /// **The scroll crash.** Scrolling over the Viewer with the dropper armed
    /// zooms the picture, which relays the panel out under the magnifier. The
    /// magnifier is in the application's overlay, so working out where to put
    /// it from render objects *while that rebuild is happening* asserts
    /// `attached` and takes the whole window red. Its position is worked out
    /// when the pointer moves instead, and used as a plain number afterwards.
    testWidgets('scrolling with the dropper armed does not throw',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      p.uiState.armDropper(DropperArm(
        id: 'test',
        reads: DropperReads.colour,
        label: 'Key colour',
        onPick: (_) {},
      ));
      await tester.pump();

      final gesture = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await gesture.addPointer(location: Offset.zero);
      addTearDown(gesture.removePointer);
      final centre = tester.getCenter(find.byType(DropperLayer));
      await gesture.moveTo(centre);
      await tester.pump();
      expect(find.byType(DropperViewfinder), findsOneWidget);

      await tester.sendEventToBinding(
        PointerScrollEvent(position: centre, scrollDelta: const Offset(0, -60)),
      );
      await tester.pump();
      expect(tester.takeException(), isNull,
          reason: 'zooming under it is fine');

      await tester.sendEventToBinding(
        PointerScrollEvent(position: centre, scrollDelta: const Offset(0, 120)),
      );
      await tester.pump();
      expect(tester.takeException(), isNull);
      expect(find.byType(DropperViewfinder), findsOneWidget,
          reason: 'and it is still following the pointer');
    });

    Rect drawnPicture(WidgetTester tester) =>
        tester.widget<ViewerStage>(find.byType(ViewerStage)).fitted;

    Future<void> dragStage(WidgetTester tester, Offset by,
        {required int buttons}) async {
      final from =
          tester.getCenter(find.byKey(const ValueKey('viewer-stage')));
      final pointer = TestPointer(3, PointerDeviceKind.mouse, null, buttons);
      await tester.sendEventToBinding(pointer.down(from));
      await tester.pump();
      for (var i = 1; i <= 4; i++) {
        await tester.sendEventToBinding(pointer.move(from + by * (i / 4)));
        await tester.pump();
      }
      await tester.sendEventToBinding(pointer.up());
      await tester.pump();
    }

    /// **The middle button pans the picture** (docs/07 §2.2), as it does in
    /// After Effects, Blender and Resolve. Whatever tool is armed, because it
    /// is read off the pointer rather than won in the gesture arena.
    testWidgets('a middle-button drag pans the picture', (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final before = drawnPicture(tester);
      await dragStage(tester, const Offset(40, -30),
          buttons: kMiddleMouseButton);
      final after = drawnPicture(tester);

      expect(after.left, closeTo(before.left + 40, 1));
      expect(after.top, closeTo(before.top - 30, 1));
      expect(after.size, before.size,
          reason: 'a pan moves the picture, it does not resize it');
    });

    testWidgets('Escape on a drag of the zoom puts the pan back too',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);
      await dragStage(tester, const Offset(40, -30),
          buttons: kMiddleMouseButton);
      final before = drawnPicture(tester);
      final drag = await tester.startGesture(
          tester.getTopLeft(find.byKey(const ValueKey('viewer-zoom'))) +
              const Offset(10, 8),
          kind: PointerDeviceKind.mouse);
      for (var i = 0; i < 8; i++) {
        await drag.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      expect(drawnPicture(tester).width, greaterThan(before.width + 1));
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await drag.up();
      await tester.pumpAndSettle();
      expect(drawnPicture(tester), before);
    });

    /// **A pick is a drag** (docs/07 §6.1). The press writes nothing; it
    /// starts a gesture that stages the sample under the pointer and previews
    /// it, and the release commits **once** — the value where the pointer let
    /// go, not the value where it went down. That is the finding: arming a
    /// position picker and pressing wrote the position immediately, so the
    /// drag that followed moved only the magnifier.
    ///
    /// The window is put in by hand: what the engine reads back is a real
    /// round trip, and none of the arithmetic under test needs one.
    testWidgets('a pick drag previews as it goes and commits once on release',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final picked = <DropperSample>[];
      final previewed = <DropperSample>[];
      var reverts = 0;
      p.uiState.armDropper(DropperArm(
        id: 'test',
        reads: DropperReads.colour,
        label: 'Key colour',
        onPick: picked.add,
        onPreview: previewed.add,
        onRevert: () => reverts += 1,
      ));
      p.uiState.dropperPatch.value = wholePicture();
      await tester.pump();

      final stage = find.byType(DropperLayer);
      final centre = tester.getCenter(stage);
      final gesture = await tester.startGesture(centre);
      await tester.pump();
      expect(picked, isEmpty,
          reason: 'the press stages the value, it does not write it');

      // A sweep right, in steps, each one past the preview interval so the
      // throttle lets it out rather than coalescing the lot into one.
      for (var step = 1; step <= 4; step++) {
        await gesture.moveTo(centre + Offset(step * 12.0, 0));
        await tester.pump(const Duration(milliseconds: 25));
      }
      expect(previewed.length, greaterThan(1),
          reason: 'the drag previewed as it went');
      expect(previewed.last.xFrac, greaterThan(previewed.first.xFrac),
          reason: 'and the preview followed the pointer across the picture');
      expect(picked, isEmpty, reason: 'still nothing committed mid-drag');

      await gesture.up();
      await tester.pump();

      expect(picked.length, 1, reason: 'one commit for the whole gesture');
      expect(picked.single.xFrac, closeTo(previewed.last.xFrac, 1e-9),
          reason: 'and it is the value the pointer let go on');
      expect(reverts, 0);
      expect(p.uiState.dropper.value, isNull,
          reason: 'the tool put itself away');

      await settleFrb(tester, until: () => p.uiState.previewProgress.idle);
    });

    testWidgets('the transport steps, homes and ends within the comp',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);
      final last = p.comp.durationFrames() - 1;

      await pressBar(tester, 'viewer-step-forward');
      expect(p.uiState.playheadFrame.value, 1);

      await pressBar(tester, 'viewer-step-back');
      expect(p.uiState.playheadFrame.value, 0);

      await pressBar(tester, 'viewer-step-back');
      expect(p.uiState.playheadFrame.value, 0);

      await pressBar(tester, 'viewer-end');
      expect(p.uiState.playheadFrame.value, last);

      await pressBar(tester, 'viewer-step-forward');
      expect(p.uiState.playheadFrame.value, last,
          reason: 'and the end is the end');

      await pressBar(tester, 'viewer-home');
      expect(p.uiState.playheadFrame.value, 0);
    });

    /// **Playback runs in the engine.** Note what this test does *not*
    /// do: elapse any fake time. `settleFrb` gives real event-loop turns and
    /// deliberately advances no `FakeAsync` clock, so a Flutter `Ticker` would
    /// never fire during it. The playhead moves here purely because the engine
    /// chose frames and each arriving frame said which one it was — which is the
    /// whole point of the move, and would fail if a clock crept back into Dart.
    testWidgets('play advances the playhead, and stopping returns it',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      await pressBar(tester, 'viewer-play');
      await tester.pump();
      expect(p.uiState.playing.value, isTrue);
      await settleFrb(tester,
          minRounds: 6,
          maxRounds: coldWorkerRounds,
          until: () => p.uiState.playheadFrame.value > 0);
      expect(p.uiState.playheadFrame.value, greaterThan(0),
          reason: 'the engine chose frames and the playhead followed them');

      await pressBar(tester, 'viewer-play');
      await tester.pump();
      expect(p.uiState.playing.value, isFalse);
      await settleFrb(tester, minRounds: 12, maxRounds: 12);
      // The playhead goes back to where play was asked for. Playback is
      // a preview of the moment being worked on, so stopping returns you to it
      // rather than leaving you wherever the picture happened to stop. In-flight
      // frames are included — a late arrival must not drag it off again.
      expect(p.uiState.playheadFrame.value, 0,
          reason: 'stopping puts the playhead back where play started');

      // Degradation is stated by the reading rather than by a badge that
      // comes and goes: the tier a frame was made at is the pixel
      // count in "1920×1080 → 960×540", so the bar never changes shape
      // mid-playback. The while-playing half is not asserted — it races a
      // live controller.
      expect(find.byKey(const ValueKey('viewer-readout')), findsOneWidget,
          reason: 'the reading is always there, whatever the tier');
    }, skip: zeroCopyViewerUnavailable);

    /// A six-frame comp with its work area on frames 1 to 4, so a loop mode
    /// has an end to reach inside a test. A tenth of a second, so the end
    /// arrives inside a test rather than in the thirty seconds a default comp
    /// lasts.
    void shortWorkArea(dynamic p) {
      final comp = p.comp as CompositionReference;
      final was = comp.getSettings();
      comp.setSettings(
        settings: BridgeCompSettings(
          name: was.name,
          width: 160,
          height: 90,
          fpsNum: was.fpsNum,
          fpsDen: was.fpsDen,
          background: was.background,
          shutterAngle: was.shutterAngle,
          motionBlurSamples: was.motionBlurSamples,
          motionBlurLimit: was.motionBlurLimit,
          duration: const BridgeRational(num: 1, den: 10),
        ),
      );
      comp.setWorkArea(
        span: BridgeSpan(
          inPoint: comp.timeOfFrame(frame: 1),
          outPoint: comp.timeOfFrame(frame: 4),
          startOffset: const BridgeRational(num: 0, den: 1),
        ),
      );
    }

    /// Running off the end is the engine's to notice: it knows the length and it
    /// is the one counting. The frontend is *told*, and that is the only reason
    /// its transport goes back to showing a play button. The playhead is parked
    /// past the work area, which is the one run that does not loop.
    testWidgets('playback ends on its own at the end of the composition',
        (tester) async {
      final p = withLayer();
      shortWorkArea(p);
      await mount(tester, p);
      expect(p.comp.durationFrames(), 6, reason: '0.1 s at 60 fps');
      p.uiState.playheadFrame.value = 5;
      await tester.pump();

      await pressBar(tester, 'viewer-play');
      await tester.pump();
      // Six frames of a software render under a loaded parallel suite can
      // outlast the old four-second ceiling; the wait grows, the assertion
      // does not - the engine must still end the run entirely on its own.
      await settleFrb(tester,
          minRounds: 6, maxRounds: 600, until: () => !p.uiState.playing.value);

      expect(p.uiState.playing.value, isFalse,
          reason: 'the engine said it ended; nothing in Dart worked it out');
    });

    testWidgets(
        'the mute mark silences the output and shows the muted speaker',
        (tester) async {
      final p = withLayer();
      p.uiState.workspace.interface.viewerBars = ViewerBars.deck;
      await mount(tester, p);

      String glyphUnder(String key) => tester
          .widget<glyph.LumitIcon>(find.descendant(
            of: find.byKey(ValueKey<String>(key)),
            matching: find.byType(glyph.LumitIcon),
          ))
          .glyph;

      expect(audioMuted(), isFalse);
      expect(glyphUnder('viewer-mute'), LumitIcons.audio);

      await pressBar(tester, 'viewer-mute');
      expect(audioMuted(), isTrue, reason: 'the engine was told');
      expect(p.uiState.audioMuted.value, isTrue);
      expect(glyphUnder('viewer-mute'), LumitIcons.muted);

      await pressBar(tester, 'viewer-mute');
      expect(audioMuted(), isFalse);
      expect(glyphUnder('viewer-mute'), LumitIcons.audio);
    });

    /// 29.97 counts thirty frames to the second of timecode, which is what every
    /// editor shows — the last frame of a second is :29, not an impossible :28.
    testWidgets('a drop-frame rate still counts a whole second of frames',
        (tester) async {
      final p = withLayer();
      final settings = p.comp.getSettings();
      p.comp.setSettings(
        settings: BridgeCompSettings(
          name: settings.name,
          width: settings.width,
          height: settings.height,
          fpsNum: 30000,
          fpsDen: 1001,
          duration: settings.duration,
          background: settings.background,
          shutterAngle: settings.shutterAngle,
          motionBlurSamples: settings.motionBlurSamples,
          motionBlurLimit: settings.motionBlurLimit,
        ),
      );
      await mount(tester, p);

      p.uiState.playheadFrame.value = 29;
      await tester.pump();
      expect(find.text('00:00:00:29'), findsOneWidget);

      p.uiState.playheadFrame.value = 30;
      await tester.pump();
      expect(find.text('00:00:01:00'), findsOneWidget);
    });

    /// **The rulers stand on the panel, not on the picture** (docs/07
    /// §2.2 item 6): turning them on moves the picture out from under them,
    /// which is what makes a guide dragged out of a strip land on the shot
    /// rather than on a band covering it. And a guide is a mark over one comp,
    /// so it rides that comp's session.
    testWidgets('the rulers inset the picture, and guides come out of them',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final rulers = find.byKey(const ValueKey('viewer-rulers'));
      expect(rulers, findsNothing, reason: 'no rulers, and no guides either');

      await pickViewRow(tester, 'viewer-guides-rulers');
      expect(p.uiState.viewerOverlays.rulers, isTrue);
      expect(rulers, findsOneWidget);
      final painter = tester.widget<CustomPaint>(rulers).painter;
      expect(
        painter,
        isA<ViewerRulerPainter>().having(
          (x) => x.picture.left,
          'the picture starts past the strip',
          greaterThanOrEqualTo(viewerRulerBand),
        ),
      );

      final stage = tester.getTopLeft(find.byType(ViewerStage));
      await tester.dragFrom(
          stage + const Offset(200, viewerRulerBand / 2), const Offset(0, 120));
      await tester.pumpAndSettle();
      expect(p.uiState.guides.length, 1);
      expect(p.uiState.guides.single.vertical, isFalse);
      expect(
        p.uiState.session().guides[p.comp.internalid.toString()],
        p.uiState.guides,
        reason: 'a guide is written down with where the user was',
      );

      await pickViewRow(tester, 'viewer-guides-clear');
      expect(p.uiState.guides, isEmpty);
    });

    /// **A snapshot is a second picture, and releasing the button is its whole
    /// lifecycle** (docs/07 §2.2 item 14). Nothing here crosses the
    /// bridge: the stage photographs its own [RepaintBoundary], and Show puts
    /// the photograph back over the live picture while it is held.
    /// **Two marks**, not the merged one: Take photographs the picture on a
    /// plain click, and Show beside it puts the photograph back over the live
    /// one while it is held. Show is muted until a photograph exists, which is
    /// what makes a taken snapshot findable at all — the merged mark said
    /// nothing about either.
    testWidgets('Take photographs the picture and Show compares against it',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final take = find.byKey(const ValueKey('viewer-snapshot'));
      final show = find.byKey(const ValueKey('viewer-snapshot-show'));
      final shown = find.byKey(const ValueKey('viewer-snapshot-overlay'));

      expect(show, findsNothing);
      expect(shown, findsNothing);

      await pressBar(tester, 'viewer-snapshot');
      // The photograph is taken off the render tree, which is a real async
      // round trip rather than a frame.
      await tester.pumpAndSettle();
      expect(shown, findsNothing, reason: 'taking one does not display it');
      expect(take, findsOneWidget);

      await tester.ensureVisible(show);
      await tester.pump();
      final hold = await tester.startGesture(tester.getCenter(show));
      await tester.pump();
      expect(shown, findsOneWidget,
          reason: 'held down, the picture is swapped');

      await hold.up();
      await tester.pump();
      expect(shown, findsNothing, reason: 'let go, the live picture is back');

      await tester.ensureVisible(take);
      await tester.pump();
      final again = await tester.startGesture(tester.getCenter(take));
      await tester.pump(const Duration(milliseconds: 300));
      expect(shown, findsNothing, reason: 'holding Take compares nothing');
      await again.up();
      await tester.pumpAndSettle();
    });

    /// **A snapshot never stores more pixels than the panel can show.** The
    /// boundary it is photographed from is the picture's rectangle, which is
    /// the *comp* at this magnification and not the panel: an HD comp at 400 %
    /// is 7680 logical pixels across, and photographing that at the device's
    /// own ratio asks for a few hundred million pixels — on a button with no
    /// warning on it. Uncapped this assertion misses by an order of magnitude
    /// (and the run before it allocates a gigabyte), so the cap is the
    /// regression, not the advice. The bound is the *region* photographed
    /// rather than the resolution it is photographed at, and the photograph
    /// goes back over the part of the picture it came from — which is the
    /// second pair of assertions here. What it keeps of the detail is
    /// pinned in viewer_snapshot_crop_test.dart, where the pixels are readable.
    testWidgets('a snapshot taken at 400 % stays the size of the panel',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final zoom = find.byKey(const ValueKey('viewer-zoom'));
      await tester.tap(zoom, buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('viewer-menu-actual')));
      await tester.pumpAndSettle();
      expect(find.descendant(of: zoom, matching: find.text('100%')),
          findsOneWidget);

      await tester.tap(
          find.descendant(of: zoom, matching: find.byType(Caret)));
      await tester.pumpAndSettle();
      await tester.tap(find.text('400%').last);
      await tester.pumpAndSettle();

      await pressBar(tester, 'viewer-snapshot');
      await tester.pumpAndSettle();

      final mark = find.byKey(const ValueKey('viewer-snapshot-show'));
      await tester.ensureVisible(mark);
      await tester.pump();
      final hold = await tester.startGesture(tester.getCenter(mark));
      await tester.pump();

      final image = tester
          .widget<RawImage>(
              find.byKey(const ValueKey('viewer-snapshot-overlay')))
          .image!;
      final panel = tester.getSize(find.byType(ViewerPanelFrb));
      final ratio = tester.view.devicePixelRatio;
      // A little slack: the cap covers both edges, so the longer one comes out
      // at the panel's size and the other at or above it.
      expect(image.width, lessThanOrEqualTo((panel.width * ratio).ceil() + 2),
          reason: 'the photograph is ${image.width} px across on a '
              '${panel.width} px panel');
      expect(
          image.height, lessThanOrEqualTo((panel.height * ratio).ceil() + 2));
      expect(image.width, greaterThan(1), reason: 'and it is still a picture');

      final over = tester
          .getRect(find.byKey(const ValueKey('viewer-snapshot-overlay')));
      expect(over.width, lessThanOrEqualTo(panel.width + 1));
      expect(over.height, lessThanOrEqualTo(panel.height + 1));

      await hold.up();
      await tester.pump();
    });

    testWidgets('the quality picker sets the resolution and the playback mode',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      expect(find.byKey(const ValueKey('viewer-resolution')), findsOneWidget);

      await pressBar(tester, 'viewer-resolution');
      await tester.pumpAndSettle();

      Future<void> pick(String key) async {
        await tester.tap(find.byKey(ValueKey<String>(key)));
        await tester.pumpAndSettle();
      }

      await pick('viewer-quality-half');
      expect(p.uiState.previewResolution, PreviewResolution.half,
          reason: 'the bar reaches the same state the View menu sets — the '
              'resolution→scale arithmetic itself is pinned in '
              'menu_bar_frb_test.dart');

      expect(p.uiState.workspace.performance.playback, PlaybackMode.everyFrame,
          reason: 'every frame is the shipped default');
      await pick('viewer-playback-adaptive');
      expect(p.uiState.workspace.performance.playback, PlaybackMode.adaptive,
          reason: 'and the choice is remembered, not just drawn');

      await pick('viewer-playback-everyFrame');
      expect(p.uiState.workspace.performance.playback, PlaybackMode.everyFrame);

      expect(find.byKey(const ValueKey('viewer-quality-auto')), findsOneWidget);

      const paused = ValueKey('viewer-full-when-paused');
      await pick('viewer-full-when-paused');
      expect(p.uiState.workspace.performance.fullWhenPaused, isTrue);
      expect(p.uiState.viewerScale, 1);
      expect(find.byKey(paused), findsOneWidget, reason: 'the menu stays open');
      final views = p.uiState.views;
      views.viewportPanes.addAll(views.paneViews.keys);
      await tester.tapAt(Offset.zero);
      await tester.pumpAndSettle();
      await pressBar(tester, 'viewer-resolution');
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('viewer-quality-auto')), findsOneWidget);
      expect(find.byKey(paused), findsNothing,
          reason: 'a 3D viewport keeps one resolution');
    });

    /// A scrub of [pixels] on a [DragValueField]. The first `kDragSlopDefault`
    /// pixels of any drag go on getting it recognised as a drag at all — a real
    /// one loses the same slop — so what is asked for is the slop plus the part
    /// meant to count.
    Future<void> scrub(WidgetTester tester, Finder box, double pixels) =>
        tester.drag(box, Offset(pixels.sign * kDragSlopDefault + pixels, 0));

    /// **The exposure box reads signed stops to one decimal** (docs/07
    /// §2.2 item 12). The sign is not decoration: zero is the middle of this
    /// control's range, not its floor, so `+1.4` and `-2.3` are different
    /// readings and a bare `1.4` would be ambiguous about which.
    testWidgets('the exposure box reads signed stops and scrubs',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final box = find.byKey(const ValueKey('viewer-exposure'));
      expect(box, findsNothing, reason: 'at nought only the aperture stands');
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      await mouse.addPointer(location: Offset.zero);
      addTearDown(mouse.removePointer);
      await mouse.moveTo(tester
          .getCenter(find.byKey(const ValueKey('viewer-exposure-reset'))));
      await tester.pump();
      expect(box, findsOneWidget, reason: 'hovering brings the number up');
      expect(find.text('+0.0'), findsOneWidget,
          reason: 'neutral still reads signed, and to one decimal');

      await scrub(tester, box, 14);
      await tester.pump();
      expect(find.text('+1.4'), findsOneWidget);
      expect(p.uiState.viewerLook.stops, closeTo(1.4, 1e-9),
          reason: 'the drag reached the state the engine is told from');

      await scrub(tester, box, -37);
      await tester.pump();
      expect(find.text('-2.3'), findsOneWidget);
      expect(p.uiState.viewerLook.stops, closeTo(-2.3, 1e-9));

      p.uiState.setViewerStops(0);
      await mouse.moveTo(tester
          .getCenter(find.byKey(const ValueKey('viewer-exposure-reset'))));
      await tester.pump();
      await mouse.down(tester.getCenter(box));
      for (var i = 0; i < 6; i++) {
        await mouse.moveBy(const Offset(10, -20));
        await tester.pump();
      }
      expect(box, findsOneWidget, reason: 'the drag has left the number');
      await mouse.up();
      await tester.pump();
      expect(p.uiState.viewerLook.stops, greaterThan(3));

      await settleFrb(tester, until: () => p.uiState.previewProgress.idle);
    });

    /// **One gesture, one undo step.** x and y are separate properties
    /// in the model, and writing them separately made a single drag two steps:
    /// the first Ctrl+Z put the layer back along one axis only, which reads as
    /// the undo being broken rather than as two honest edits. The batch op the
    /// Anchor point tool already used is what fixes it.
    testWidgets('a drag is one undo step, not one per axis', (tester) async {
      final p = withLayer();
      await mount(tester, p);

      final before = p.layer.getTransform();
      final beforeX = (before.positionX as BridgeScalar_Static).field0;
      final beforeY = (before.positionY as BridgeScalar_Static).field0;

      final stage = find.byType(ViewerPanelFrb);
      final gesture = await tester.startGesture(tester.getCenter(stage));
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(const Offset(6, 5));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final moved = p.layer.getTransform();
      expect((moved.positionX as BridgeScalar_Static).field0,
          isNot(closeTo(beforeX, 1e-9)));
      expect((moved.positionY as BridgeScalar_Static).field0,
          isNot(closeTo(beforeY, 1e-9)));

      p.state.project!.undo();

      final after = p.layer.getTransform();
      expect((after.positionX as BridgeScalar_Static).field0,
          closeTo(beforeX, 1e-9));
      expect((after.positionY as BridgeScalar_Static).field0,
          closeTo(beforeY, 1e-9),
          reason: 'one undo puts back the whole drag, both axes at once');
    });

    testWidgets('a click picks a layer the picture shows', (tester) async {
      final p = withLayer();
      final late = p.comp.addSolidLayer();
      late.setSpan(
          span: const BridgeSpan(
        inPoint: BridgeRational(num: 1, den: 1),
        outPoint: BridgeRational(num: 2, den: 1),
        startOffset: BridgeRational(num: 0, den: 1),
      ));
      p.uiState.model.refresh();
      p.uiState.clearSelection();
      await mount(tester, p);
      final middle = tester.getCenter(find.byType(ViewerPanelFrb));

      await tester.tapAt(middle);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedLayerIds, {p.layer.internallayerId});

      late.setSpan(
          span: const BridgeSpan(
        inPoint: BridgeRational(num: 0, den: 1),
        outPoint: BridgeRational(num: 2, den: 1),
        startOffset: BridgeRational(num: 0, den: 1),
      ));
      p.uiState.model.refresh();
      await tester.pump(const Duration(seconds: 1));
      await tester.tapAt(middle);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedLayerIds, {late.internallayerId});

      p.layer.setSwitch(switch_: BridgeLayerSwitch.solo, on_: true);
      p.uiState.model.refresh();
      await tester.pump(const Duration(seconds: 1));
      await tester.tapAt(middle);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedLayerIds, {p.layer.internallayerId});
    });

    testWidgets('a parent and its child both line up', (tester) async {
      final p = withLayer();
      final child = p.comp.addSolidLayer();
      child.setParent(parent: p.layer.internallayerId, frame: 0);
      for (final (layer, prop, v) in [
        (p.layer, BridgeTransformProp.scaleX, 50.0),
        (p.layer, BridgeTransformProp.positionX, 300.0),
        (child, BridgeTransformProp.scaleX, 50.0),
        (child, BridgeTransformProp.positionX, 200.0),
      ]) {
        layer.setTransform(prop: prop, value: BridgeScalar.static_(v));
      }
      await mount(tester, p);
      p.uiState.setSelection([p.layer, child]);
      await tester.pumpAndSettle();
      p.uiState.requestAlign(const Offset(0, 0.5), anchor: false);
      await tester.pumpAndSettle();

      double x(BridgeScalar s) => (s as BridgeScalar_Static).field0;
      final (up, on) = (p.layer.getTransform(), child.getTransform());
      final upLeft = x(up.positionX) - x(up.anchorX) * 0.5;
      expect(upLeft, closeTo(0, 0.01));
      expect(
          upLeft + (x(on.positionX) - x(on.anchorX) * 0.5) * 0.5,
          closeTo(0, 0.01));
    });

    LayerReference halfSizeLayer(CompositionReference comp) {
      final layer = comp.addSolidLayer();
      final size = comp.getSize();
      for (final (prop, v) in [
        (BridgeTransformProp.scaleX, 50.0),
        (BridgeTransformProp.scaleY, 50.0),
        (BridgeTransformProp.positionX, size.width * 0.3),
        (BridgeTransformProp.positionY, size.height * 0.6),
      ]) {
        layer.setTransform(prop: prop, value: BridgeScalar.static_(v));
      }
      return layer;
    }

    Offset Function(double x, double y) layerToScreen(
        WidgetTester tester, CompositionReference comp, LayerReference layer) {
      double still(BridgeScalar s) => (s as BridgeScalar_Static).field0;
      final tf = layer.getTransform();
      final fitted = drawnPicture(tester);
      final stage = tester.renderObject<RenderBox>(find.byType(ViewerStage));
      final view = fitted.width / comp.getSize().width;
      return (x, y) => stage.localToGlobal(fitted.topLeft +
          Offset(still(tf.positionX) + (x - still(tf.anchorX)) * 0.5,
                  still(tf.positionY) + (y - still(tf.anchorY)) * 0.5) *
              view);
    }

    testWidgets('a dragged effect point is one undo step', (tester) async {
      final p = withLayer();
      final layer = halfSizeLayer(p.comp);
      final size = p.comp.getSize();
      layer.addEffect(name: 'radial_blur');
      final effect = layer.getEffects().single;
      final fx = effect.id();
      // Off the layer's pivot, so a point drawn as comp pixels misses.
      effect.setValue(
          id: 'centre_x',
          value: BridgeEffectValue.float(
              BridgeScalar.static_(size.width * 0.25)));
      effect.setValue(
          id: 'centre_y',
          value: BridgeEffectValue.float(
              BridgeScalar.static_(size.height * 0.25)));
      p.uiState
        ..setEffectSelection(layer, [fx])
        ..model.refresh();
      await mount(tester, p);

      double half(String id) =>
          ((layer.getEffects().single.getValue(id: id)
                      as BridgeEffectValue_Float)
                  .field0 as BridgeScalar_Static)
              .field0;
      final beforeX = half('centre_x'), beforeY = half('centre_y');
      final layerX =
          (layer.getTransform().positionX as BridgeScalar_Static).field0;
      final onScreen = layerToScreen(tester, p.comp, layer);
      final view = drawnPicture(tester).width / size.width;

      final mark = find.byKey(ValueKey<String>(
          'viewer-fx-point-${layer.internallayerId}/$fx/centre_x'));
      final from = tester.getCenter(mark);
      expect(from.dx, closeTo(onScreen(beforeX, beforeY).dx, 0.5),
          reason: 'the mark sits where the layer puts the point');
      expect(from.dy, closeTo(onScreen(beforeX, beforeY).dy, 0.5));
      final gesture = await tester.startGesture(from);
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(const Offset(6, 5));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      expect(half('centre_x'), closeTo(beforeX + 48 / view / 0.5, 0.01),
          reason: "a drag writes the layer's own pixels");
      expect(half('centre_y'), closeTo(beforeY + 40 / view / 0.5, 0.01));
      final to = tester.getCenter(mark);
      expect(to.dx, closeTo(from.dx + 48, 0.5),
          reason: 'the mark sits where it was let go');
      expect(to.dy, closeTo(from.dy + 40, 0.5));
      expect((layer.getTransform().positionX as BridgeScalar_Static).field0,
          closeTo(layerX, 1e-9),
          reason: 'the press did not fall through to the layer');

      p.state.project!.undo();
      expect(half('centre_x'), closeTo(beforeX, 1e-6));
      expect(half('centre_y'), closeTo(beforeY, 1e-6),
          reason: 'one undo puts the whole point back');
    });

    testWidgets('a particle handle drags its rows as a point mark does',
        (tester) async {
      final p = withLayer();
      final layer = halfSizeLayer(p.comp);
      final size = p.comp.getSize();
      layer.addEffect(name: 'particulate');
      final fx = layer.getEffects().single.id();
      final x0 = size.width * 0.25, y0 = size.height * 0.25;
      BridgeKeyframe key(int seconds, double v) => BridgeKeyframe(
            time: BridgeRational(num: seconds, den: 1),
            value: v,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      void set(Map<String, BridgeEffectValue> values) {
        final stack = layer.getEffects();
        for (final e in values.entries) {
          stack.single.setValue(id: e.key, value: e.value);
        }
        layer.setEffects(effects: stack);
        p.uiState.model.refresh();
      }

      BridgeEffectValue still(double v) =>
          BridgeEffectValue.float(BridgeScalar.static_(v));
      set({
        'emitter_position_x': still(x0),
        'emitter_position_y': still(y0),
      });
      p.uiState
        ..setSelection([layer])
        ..setEffectSelection(layer, [fx]);
      await mount(tester, p);

      BridgeScalar row(String id) =>
          (layer.getEffects().single.getValue(id: id) as BridgeEffectValue_Float)
              .field0;
      double plain(String id) => (row(id) as BridgeScalar_Static).field0;
      final view = drawnPicture(tester).width / size.width;
      final handle = find.byKey(ValueKey<String>(
          'viewer-particle-handle-${layer.internallayerId}/$fx/0'));
      Future<void> drag() async {
        final gesture = await tester.startGesture(tester.getCenter(handle));
        await tester.pump();
        for (var i = 0; i < 8; i++) {
          await gesture.moveBy(const Offset(6, 5));
          await tester.pump();
        }
        await gesture.up();
        await tester.pumpAndSettle();
      }

      final at = tester.getCenter(handle);
      final want = layerToScreen(tester, p.comp, layer)(x0, y0);
      expect(at.dx, closeTo(want.dx, 0.5),
          reason: 'the handle sits where the layer puts the emitter');
      expect(at.dy, closeTo(want.dy, 0.5));

      await drag();
      expect(plain('emitter_position_x'), closeTo(x0 + 48 / view / 0.5, 0.01),
          reason: "a drag writes the layer's own pixels");
      expect(plain('emitter_position_y'), closeTo(y0 + 40 / view / 0.5, 0.01));
      p.state.project!.undo();
      expect(plain('emitter_position_x'), closeTo(x0, 1e-6));
      expect(plain('emitter_position_y'), closeTo(y0, 1e-6),
          reason: 'one undo puts the whole drag back');

      set({
        'emitter_position_x': BridgeEffectValue.float(
            BridgeScalar.keyframed([key(0, x0), key(1, x0)])),
      });
      await tester.pumpAndSettle();
      await drag();
      final keys = (row('emitter_position_x') as BridgeScalar_Keyframed).field0;
      expect(keys.first.value, closeTo(x0 + 48 / view / 0.5, 0.01),
          reason: 'a keyed row takes its key at the playhead');
      expect(keys.last.value, x0, reason: 'the other key stayed');

      set({
        'emitter_position_x': still(x0),
        'emitter_position_y': BridgeEffectValue.float(BridgeScalar.expression(
            '$y0', BridgeExpressionLanguage.javaScript)),
      });
      await tester.pumpAndSettle();
      await drag();
      expect(plain('emitter_position_x'), x0,
          reason: 'a row an expression works out holds the handle still');
    });

    testWidgets("a clip's particle handle drags the clip's own rows",
        (tester) async {
      final p = withLayer();
      final source = p.state.project!.newComposition(name: 'Source');
      p.comp.cutPlaceComp(comp: source, atFrame: 0);
      final row = p.comp
          .getLayers()
          .firstWhere((l) => l.getInfo().kind == BridgeLayerKind.sequence);
      final clip = row.getClips().single.id;
      row.addClipEffect(clip: clip, name: 'particulate');
      BridgeEffectInstanceInfo worn() => row.getClips().single.effects.last;
      final fx = worn().id;
      final stack = row.getClipEffects(clip: clip, onCompClock: true);
      final size = p.comp.getSize();
      for (final (id, v) in [
        ('emitter_position_x', size.width * 0.25),
        ('emitter_position_y', size.height * 0.25),
      ]) {
        stack.firstWhere((e) => e.id() == fx).setValue(
            id: id, value: BridgeEffectValue.float(BridgeScalar.static_(v)));
      }
      row.setEffects(effects: stack);
      double x() => switch (worn()
              .values
              .firstWhere((v) => v.id == 'emitter_position_x')
              .value) {
            BridgeEffectValue_Float(
              field0: BridgeScalar_Static(:final field0)
            ) =>
              field0,
            _ => double.nan,
          };
      p.uiState
        ..setSelection([row])
        ..setEffectSelection(row, [fx], clip: clip);
      p.uiState.model.refresh();
      await mount(tester, p);
      final before = x();
      final handle = find.byKey(ValueKey<String>(
          'viewer-particle-handle-${row.internallayerId}/$fx/0'));
      final gesture = await tester.startGesture(tester.getCenter(handle));
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();
      expect(x(), greaterThan(before + 1));
      expect(row.getEffects(), isEmpty);
    });

    testWidgets("a picked effect point is the layer's own pixel",
        (tester) async {
      final p = withLayer();
      final layer = halfSizeLayer(p.comp);
      final size = p.comp.getSize();
      layer.addEffect(name: 'radial_blur');
      final fx = layer.getEffects().single.id();
      p.uiState
        ..setSelection([layer])
        ..setEffectSelection(layer, [fx])
        ..model.refresh();
      tester.view.physicalSize = const Size(1180, 760);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1180, 760),
        child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: const [
              SizedBox(width: 700, height: 500, child: ViewerPanelFrb()),
              Expanded(child: EffectControlsPanelFrb()),
            ]),
      ));
      await tester.pump();

      final crosshair =
          find.byKey(ValueKey<String>('dropper-fx-$fx-centre_x'));
      await tester.ensureVisible(crosshair);
      await tester.pump();
      await tester.tap(crosshair);
      await tester.pump();

      final want = Offset(size.width * 0.4, size.height * 0.3);
      final gesture = await tester
          .startGesture(layerToScreen(tester, p.comp, layer)(want.dx, want.dy));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      double half(String id) =>
          ((layer.getEffects().single.getValue(id: id)
                      as BridgeEffectValue_Float)
                  .field0 as BridgeScalar_Static)
              .field0;
      expect(half('centre_x'), closeTo(want.dx, 0.01),
          reason: "a pick writes the layer's own pixels");
      expect(half('centre_y'), closeTo(want.dy, 0.01));
    });

    testWidgets('only a pair that is a place is marked and picked',
        (tester) async {
      final p = withLayer();
      final layer = halfSizeLayer(p.comp);
      layer.addEffect(name: 'particulate');
      final stack = layer.getEffects();
      final grid = cachedListParameters('particulate')
          .firstWhere((r) => r.id == 'emitter_shape')
          .kind as BridgeParamKind_Choice;
      stack.single.setValue(
          id: 'emitter_shape',
          value: BridgeEffectValue.choice(grid.options.length - 1));
      layer.setEffects(effects: stack);
      final fx = layer.getEffects().single.id();
      p.uiState
        ..setSelection([layer])
        ..setEffectSelection(layer, [fx])
        ..model.refresh();
      tester.view.physicalSize = const Size(1180, 4000);
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: const Size(1180, 4000),
        child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: const [
              SizedBox(width: 700, height: 500, child: ViewerPanelFrb()),
              Expanded(child: EffectControlsPanelFrb()),
            ]),
      ));
      await tester.pump();

      Finder mark(String id) => find.byKey(ValueKey<String>(
          'viewer-fx-point-${layer.internallayerId}/$fx/$id'));
      Finder dropper(String id) =>
          find.byKey(ValueKey<String>('dropper-fx-$fx-$id'));
      expect(mark('emitter_position_x'), findsOneWidget);
      expect(dropper('emitter_position_x'), findsOneWidget);
      expect(find.byKey(ValueKey<String>('fx-row-$fx-grid_spacing_x-pair')),
          findsOneWidget);
      expect(dropper('grid_spacing_x'), findsNothing);
      for (final id in ['grid_spacing_x', 'emitter_speed_x', 'force_offset_x']) {
        expect(mark(id), findsNothing, reason: '$id is a distance');
      }
      expect(mark('position_x'), findsNothing,
          reason: 'a row the panel hides has no mark');

      expect(pairIsPoint('offset', 'shift_x'), isTrue);
      expect(pairIsPoint('grid', 'position_x'), isTrue);
      expect(pairIsPoint('grid', 'spacing_x'), isFalse);
    });

    /// Denoise's square is in its layer's own pixels too: on a layer at half
    /// size and moved its corners sit where the layer puts them, and a drag
    /// is worked out in the layer's pixels. Under the interface's own scale,
    /// as the app ships, so a drag measured in the window's pixels rather than
    /// the square's comes out a tenth out.
    testWidgets('the noise square sits on its layer', (tester) async {
      final p = withLayer();
      final layer = halfSizeLayer(p.comp);
      layer.addEffect(name: 'denoise');
      final fx = layer.getEffects().single.id();
      p.uiState
        ..setEffectSelection(layer, [fx])
        ..model.refresh();
      await tester.pumpWidget(hostPanel(
        child: const UiScaleView(scale: 1.0, child: ViewerPanelFrb()),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 500),
      ));
      await tester.pump();

      double row(String id) =>
          ((layer.getEffects().single.getValue(id: id)
                      as BridgeEffectValue_Float)
                  .field0 as BridgeScalar_Static)
              .field0;
      final x = row('sample_x'), y = row('sample_y'), side = row('sample_size');
      final h = side / 2;
      final onScreen = layerToScreen(tester, p.comp, layer);
      Finder grip(String name) => find.byKey(ValueKey<String>(
          'viewer-noise-sample-${layer.internallayerId}/$fx-$name'));
      for (final (name, at) in [
        ('topLeft', onScreen(x - h, y - h)),
        ('topRight', onScreen(x + h, y - h)),
        ('bottomLeft', onScreen(x - h, y + h)),
        ('bottomRight', onScreen(x + h, y + h)),
      ]) {
        final c = tester.getCenter(grip(name));
        expect(c.dx, closeTo(at.dx, 0.5), reason: '$name sits on the layer');
        expect(c.dy, closeTo(at.dy, 0.5));
      }

      final perPixel = onScreen(x + 1, y).dx - onScreen(x, y).dx;
      Future<void> drag(Offset from, Offset step,
          {bool settle = true, String? watched}) async {
        final before = noiseMeasures.value;
        final was = watched == null ? null : row(watched);
        final mouse =
            await tester.createGesture(kind: PointerDeviceKind.mouse);
        addTearDown(mouse.removePointer);
        await mouse.down(from);
        await tester.pump();
        for (var i = 0; i < 8; i++) {
          await mouse.moveBy(step);
          await tester.pump();
        }
        await mouse.up();
        final waiting = Stopwatch()..start();
        while (settle &&
            (noiseMeasures.value == before ||
                (watched != null && row(watched) == was))) {
          if (waiting.elapsed > const Duration(minutes: 1)) {
            fail('The noise measurement did not finish after the drag');
          }
          await tester.runAsync(
              () => Future<void>.delayed(const Duration(milliseconds: 100)));
          await tester.pump();
        }
        await tester.pump();
      }

      await drag(onScreen(x, y), const Offset(6, 4));
      expect(row('sample_x'), closeTo(x + 48 / perPixel, 0.5),
          reason: 'the move is the whole of the pointer travel');
      expect(row('sample_y'), closeTo(y + 32 / perPixel, 0.5));
      expect(row('sample_size'), side);

      await drag(tester.getCenter(grip('bottomRight')), const Offset(3, 3));
      expect(row('sample_size'), closeTo(side + 2 * 24 / perPixel, 0.5),
          reason: 'the corner is the whole of the pointer travel');
      expect(row('sample_x'), closeTo(x + 48 / perPixel, 0.5));

      final (movedX, movedY) = (row('sample_x'), row('sample_y'));
      await drag(onScreen(movedX, movedY), const Offset(-6, -4),
          settle: false);
      await drag(tester.getCenter(grip('bottomRight')), const Offset(-3, -3),
          watched: 'sample_size');
      expect(row('sample_size'), closeTo(side, 0.5));
      expect(row('sample_x'), closeTo(movedX - 48 / perPixel, 0.5),
          reason: 'a corner caught while the move is measured keeps the move');
      await tester.pumpAndSettle();
    });

    testWidgets(
        'a drag from empty space selects overlapping layers live', (tester) async {
      final p = withLayer();
      p.uiState.workspace.interface.boxSelect = BoxSelect.crossing;
      final solid = p.comp.addSolidLayer();
      solid.setTransform(
          prop: BridgeTransformProp.scaleX, value: BridgeScalar.static_(10));
      solid.setTransform(
          prop: BridgeTransformProp.scaleY, value: BridgeScalar.static_(10));
      final hidden = solid.duplicate()
        ..setSpan(
            span: const BridgeSpan(
          inPoint: BridgeRational(num: 1, den: 1),
          outPoint: BridgeRational(num: 2, den: 1),
          startOffset: BridgeRational(num: 0, den: 1),
        ));
      p.uiState.clearSelection();
      p.uiState.model.refresh();
      await mount(tester, p);

      final stage = tester.getRect(find.byKey(const ValueKey('viewer-stage')));
      final gesture =
          await tester.startGesture(stage.topLeft + const Offset(2, 2));
      await tester.pump();
      await gesture.moveTo(stage.center);
      await tester.pump();
      expect(p.uiState.selectedLayers.value, contains(solid));
      await gesture.moveTo(stage.topLeft + const Offset(10, 10));
      await tester.pump();
      expect(p.uiState.selectedLayers.value, isNot(contains(solid)));
      await gesture.moveTo(stage.bottomRight - const Offset(2, 2));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      expect(p.uiState.selectedLayers.value, isNotEmpty,
          reason: 'a marquee over everything selects something');
      expect(
          p.uiState.selectedLayers.value
              .any((l) => l.internallayerId == solid.internallayerId),
          isTrue,
          reason: 'the small solid is wholly inside the sweep');
      expect(p.uiState.selectedLayerIds,
          isNot(contains(hidden.internallayerId)));
    });

    Rect fittedRect(WidgetTester tester, CompositionReference comp) {
      // Measured rather than worked out from the panel less a bar height: the
      // Viewer wears a header strip as well as a bottom bar, and a
      // hard-coded number here silently moves every picture coordinate the
      // moment either strip changes.
      final stage = tester.getRect(find.byKey(const ValueKey('viewer-stage')));
      final size = comp.getSize();
      final scale =
          math.min(stage.width / size.width, stage.height / size.height);
      final drawn = Size(size.width * scale, size.height * scale);
      return Rect.fromLTWH(
        stage.left + (stage.width - drawn.width) / 2,
        stage.top + (stage.height - drawn.height) / 2,
        drawn.width,
        drawn.height,
      );
    }

    /// The magnification the Viewer's own box is showing, as a fraction.
    ///
    /// The observable for a zoom *out*, now that the scale reported to the
    /// engine deliberately does not follow one down.
    double shownZoom(WidgetTester tester) =>
        tester
            .widget<DragValueField>(find.byKey(const ValueKey('viewer-zoom')))
            .value /
        100;

    /// **A keyed position draws its motion path, and its keys drag there**
    /// (docs/07 §2.4). The body of such a layer still does not drag — a curve
    /// has no single value for a drag to add to — but its box is drawn at the
    /// playhead's value, so it can be picked, and a press on a key's box on
    /// the path moves that key: one op, one undo step.
    testWidgets('a keyed position draws its path, and a key drags as one step',
        (tester) async {
      final p = withLayer();
      p.layer.setTransform(
        prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([
          BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: 0),
            value: 0,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
          BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: 30),
            value: 400,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ),
        ]),
      );
      p.uiState.model.refresh();
      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      await mount(tester, p);
      await tester.pumpAndSettle();

      final painter = tester
          .widget<CustomPaint>(find.byKey(const ValueKey('viewer-gizmo')))
          .painter as dynamic;
      final drawn = painter.motionPaths as List<LayerBox>;
      expect(drawn.where((b) => b.motionPath != null), hasLength(1),
          reason: 'a keyed position draws its motion path');
      expect(drawn.single.motionPath!.keys, hasLength(2));

      final fitted = fittedRect(tester, p.comp);
      final scale = fitted.width / p.comp.getSize().width;
      final size = p.comp.getSize();
      var gesture = await tester.startGesture(fitted.topLeft +
          Offset(size.width * 0.2 * scale, size.height * 0.3 * scale));
      await tester.pump();
      await gesture.moveBy(const Offset(40, 0));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      final keyed = p.layer.getTransform().positionX as BridgeScalar_Keyframed;
      expect(keyed.field0[0].value, closeTo(40 / scale, 0.5),
          reason: 'the key at the playhead took the drag');
      expect(keyed.field0[1].value, 400, reason: 'the other key stayed');
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final held = p.layer.getTransform().positionX as BridgeScalar_Keyframed;
      expect(held.field0.map((k) => k.value), [0, 400]);

      final y = (p.layer.getTransform().positionY as BridgeScalar_Static).field0;
      final dot = fitted.topLeft + Offset(400 * scale, y * scale);
      // One long first move, as the body drag above makes: a touch pan is
      // recognised at twice the touch slop, and a slower start hands the
      // arena to a neighbour before the gizmo's pan can claim it.
      gesture = await tester.startGesture(dot);
      await tester.pump();
      await gesture.moveBy(const Offset(40, 0));
      await tester.pump();
      for (var i = 0; i < 2; i++) {
        await gesture.moveBy(const Offset(10, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final moved = p.layer.getTransform().positionX as BridgeScalar_Keyframed;
      expect(moved.field0[1].value, closeTo(400 + 60 / scale, 0.5),
          reason: 'the key followed the pointer at the picture\'s scale');
      expect(moved.field0[0].value, 0, reason: 'the other key stayed');
      expect(p.layer.getTransform().positionY, isA<BridgeScalar_Static>(),
          reason: 'an axis with no key there is not written');

      p.state.project!.undo();
      final undone = p.layer.getTransform().positionX as BridgeScalar_Keyframed;
      expect(undone.field0[1].value, 400,
          reason: 'one undo puts the whole drag back');
    });

    testWidgets('a motion path in a slowed group follows the ruler',
        (tester) async {
      final p = withLayer();
      const linear = BridgeSideInterp.linear();
      BridgeScalar keyed(List<(int, double)> keys) => BridgeScalar.keyframed([
            for (final (frame, value) in keys)
              BridgeKeyframe(
                  time: p.comp.timeOfFrame(frame: frame),
                  value: value,
                  interpIn: linear,
                  interpOut: linear),
          ]);
      p.layer.setTransforms(props: [
        BridgeTransformProp.positionX,
        BridgeTransformProp.positionY,
      ], values: [
        keyed([(0, 300), (20, 900), (60, 1500)]),
        keyed([(0, 300), (20, 800), (60, 300)]),
      ]);
      p.layer.setCurvedPath(curved: true);
      final group = p.comp.createLayerGroup(name: 'Slow');
      p.comp.moveGroupEntries(
          entries: [p.layer.internallayerId],
          target: group,
          drop: BridgeGroupDrop.inside);
      p.comp.setGroupRetime(
          group: group, enabled: true, value: keyed([(0, 0), (120, 1)]));
      clearGroupClocks();
      p.uiState.model.refresh();
      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      p.uiState.playheadFrame.value = 30;
      await mount(tester, p);
      await tester.pumpAndSettle();
      final own = ownFrameOf(p.layer, 30);
      expect(own, lessThan(20));

      final gizmo = find.byKey(const ValueKey('viewer-gizmo'));
      final box = ((tester.widget<CustomPaint>(gizmo).painter as dynamic)
              .motionPaths as List<LayerBox>)
          .single;
      final (x, y, _) = motionPointAt(box.motionPath!, own)!;
      expect(Offset(box.map.px, box.map.py), offsetMoreOrLessEquals(Offset(x, y)));

      await tester.tapAt(
          tester.getTopLeft(gizmo) + motionKeyScreen(box, box.motionPath!.keys[1]),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text('Go to keyframe'));
      await tester.pumpAndSettle();
      expect(p.uiState.playheadFrame.value, compFrameOf(p.layer, 20));
      expect(p.uiState.playheadFrame.value, greaterThan(20));
      clearGroupClocks();
    });

    testWidgets('an eased path\'s keys and handles drag with a drawing tool',
        (tester) async {
      const eased = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 0, influence: 1 / 3));
      const curved = BridgeSideInterp.bezier(
          BridgeBezierSide(speed: 600, influence: 0.4));
      final p = withLayer();
      BridgeScalar keyed(double from, double to, BridgeSideInterp side) =>
          BridgeScalar.keyframed([
            for (final (frame, value) in [(0, from), (30, to)])
              BridgeKeyframe(
                  time: p.comp.timeOfFrame(frame: frame),
                  value: value,
                  interpIn: side,
                  interpOut: side),
          ]);
      void place(BridgeSideInterp side) {
        p.layer.setTransforms(props: [
          BridgeTransformProp.positionX,
          BridgeTransformProp.positionY,
        ], values: [
          keyed(500, 1300, side),
          keyed(400, 700, side),
        ]);
        p.uiState.model.refresh();
      }

      double x(int key) =>
          (p.layer.getTransform().positionX as BridgeScalar_Keyframed)
              .field0[key]
              .value;
      LayerBox box() => ((tester
              .widget<CustomPaint>(find.byKey(const ValueKey('viewer-gizmo')))
              .painter as dynamic)
          .motionPaths as List<LayerBox>)
          .single;
      Future<void> drag(Offset at) async {
        final from =
            tester.getTopLeft(find.byKey(const ValueKey('viewer-gizmo'))) + at;
        final gesture =
            await tester.startGesture(from, kind: PointerDeviceKind.mouse);
        for (var i = 0; i < 20; i++) {
          await gesture.moveBy(const Offset(2, 1));
          await tester.pump(const Duration(milliseconds: 8));
        }
        final outline = box().corners;
        await gesture.up();
        await tester.pumpAndSettle();
        for (final (i, corner) in box().corners.indexed) {
          expect((corner - outline[i]).distance, lessThan(.5),
              reason: 'the outline is already where the release leaves it');
        }
      }

      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      p.uiState.playheadFrame.value = 15;
      place(eased);
      await mount(tester, p);
      await tester.pumpAndSettle();
      for (final tool in [ToolMode.select, ToolMode.pen, ToolMode.shapeRectangle]) {
        p.uiState.tools.select(tool);
        await tester.pumpAndSettle();
        final before = x(1);
        final square = motionKeyScreen(box(), box().motionPath!.keys[1]);
        await drag(square + const Offset(-5, 0));
        expect(x(1), greaterThan(before + 20), reason: '$tool, off centre');
        expect(p.layer.getMasks(), isEmpty, reason: '$tool');
      }

      for (final tool in [ToolMode.select, ToolMode.pen]) {
        place(eased);
        p.uiState.tools.select(tool);
        await tester.pumpAndSettle();
        for (final (i, side) in [
          (0, HandleSide.leaving),
          (1, HandleSide.arriving)
        ]) {
          final was = p.layer.getTransform().positionX;
          final from = motionHandleScreen(box(), i, side)!;
          await drag(from);
          expect((x(0), x(1)), (500.0, 1300.0),
              reason: '$tool, a handle resting on its key moves no key');
          expect(p.layer.getTransform().positionX, isNot(was));
          expect(
              (motionHandleScreen(box(), i, side)! -
                      from -
                      const Offset(40, 20))
                  .distance,
              lessThan(1),
              reason: '$tool, it lands under the pointer');
        }
      }

      place(curved);
      await tester.pumpAndSettle();
      final handle = box().motionPath!.keys[0].handleOut!;
      final values = (x(0), x(1));
      final before = p.layer.getTransform().positionX;
      await drag(compToScreen(box(), handle[0], handle[1]));
      expect((x(0), x(1)), values, reason: 'a handle bends, it does not move');
      expect(p.layer.getTransform().positionX, isNot(before));

      p.uiState.tools.select(ToolMode.hand);
      await tester.pumpAndSettle();
      await drag(motionKeyScreen(box(), box().motionPath!.keys[1]));
      expect(x(1), values.$2, reason: 'the hand only pans');
    });

    testWidgets('a pen click on a key square still places its point',
        (tester) async {
      final p = withLayer();
      p.layer.setTransform(
        prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([
          for (final (frame, value) in [(0, 500.0), (30, 1300.0)])
            BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: frame),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
        ]),
      );
      p.uiState.model.refresh();
      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      p.uiState.tools.select(ToolMode.pen);
      await mount(tester, p);
      await tester.pumpAndSettle();
      final gizmo = find.byKey(const ValueKey('viewer-gizmo'));
      final box = ((tester.widget<CustomPaint>(gizmo).painter as dynamic)
              .motionPaths as List<LayerBox>)
          .single;
      final first = tester.getTopLeft(gizmo) +
          motionKeyScreen(box, box.motionPath!.keys[1]);
      for (final at in [
        first,
        first + const Offset(-60, 20),
        first + const Offset(-20, 60),
        first
      ]) {
        await tester.tapAt(at);
        await tester.pumpAndSettle();
      }
      expect(p.layer.getMasks().single.vertices, hasLength(3));
    });

    /// **A drag takes what is selected, whatever is on top of it.**
    /// A layer chosen in the Timeline could not be dragged wherever anything
    /// covered it: the press swapped the selection for the topmost layer and
    /// moved that instead.
    testWidgets(
        'a drag inside the selection moves the selected layer, not the'
        ' one above it', (tester) async {
      final p = withLayer();
      final above = p.comp.addSolidLayer();
      p.uiState.setSelection([p.layer]);
      p.uiState.model.refresh();
      await mount(tester, p);

      final aboveBefore =
          (above.getTransform().positionX as BridgeScalar_Static).field0;
      final belowBefore =
          (p.layer.getTransform().positionX as BridgeScalar_Static).field0;

      final gesture =
          await tester.startGesture(fittedRect(tester, p.comp).center);
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      expect((p.layer.getTransform().positionX as BridgeScalar_Static).field0,
          greaterThan(belowBefore),
          reason: 'the layer that was selected is the layer that moved');
      expect((above.getTransform().positionX as BridgeScalar_Static).field0,
          closeTo(aboveBefore, 1e-9),
          reason: 'the layer on top was never picked up');
      expect(p.uiState.selectedLayer.value?.internallayerId,
          p.layer.internallayerId,
          reason: 'and the selection was not quietly swapped either');
    });

    testWidgets(
        'clicking picks the layer under the pointer, and Shift adds to'
        ' the selection', (tester) async {
      final p = withLayer();
      final second = p.comp.addSolidLayer();
      p.uiState.clearSelection();
      p.uiState.model.refresh();
      await mount(tester, p);

      await tester.tapAt(fittedRect(tester, p.comp).center);
      await tester.pumpAndSettle();
      expect(p.uiState.selectedLayers.value.length, 1);
      expect(p.uiState.selectedLayer.value?.internallayerId,
          second.internallayerId,
          reason: 'the topmost layer takes the click');

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(fittedRect(tester, p.comp).center);
      await tester.pumpAndSettle();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);

      expect(p.uiState.selectedLayers.value.length, isNot(1),
          reason: 'Shift-clicking the same layer takes it back out again');
    });

    /// The selected layer's box on screen, for a comp-sized layer scaled to
    /// [scalePercent] about its own middle: the fitted picture, shrunk about
    /// its centre. Half size keeps the handles well inside the window, where a
    /// gesture can reach them — a corner handle on a comp-sized layer sits on
    /// the window's own edge.
    Rect boxRect(
        WidgetTester tester, CompositionReference comp, double scalePercent) {
      final fitted = fittedRect(tester, comp);
      final factor = scalePercent / 100.0;
      return Rect.fromCenter(
        center: fitted.center,
        width: fitted.width * factor,
        height: fitted.height * factor,
      );
    }

    void halveIt(LayerReference layer) {
      layer.setTransform(
          prop: BridgeTransformProp.scaleX, value: BridgeScalar.static_(50));
      layer.setTransform(
          prop: BridgeTransformProp.scaleY, value: BridgeScalar.static_(50));
    }

    testWidgets('dragging a corner handle scales the layer', (tester) async {
      final p = withLayer();
      halveIt(p.layer);
      p.uiState.model.refresh();
      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      await mount(tester, p);

      final before =
          (p.layer.getTransform().scaleX as BridgeScalar_Static).field0;
      final box = boxRect(tester, p.comp, 50);

      final gesture = await tester.startGesture(box.bottomRight);
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(10, 6));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final after =
          (p.layer.getTransform().scaleX as BridgeScalar_Static).field0;
      expect(after, greaterThan(before),
          reason: 'pulling the corner away from the anchor grows the layer');

      BridgeKeyframe key(int frame) => BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: frame),
            value: 50,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      halveIt(p.layer);
      p.layer.setTransform(
          prop: BridgeTransformProp.scaleX,
          value: BridgeScalar.keyframed([key(0), key(30)]));
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final again = await tester.startGesture(box.bottomRight);
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await again.moveBy(const Offset(10, 6));
        await tester.pump();
      }
      await again.up();
      await tester.pumpAndSettle();
      final keys =
          (p.layer.getTransform().scaleX as BridgeScalar_Keyframed).field0;
      expect(keys.map((k) => k.value), [greaterThan(50), 50],
          reason: 'the key at the playhead took the drag, the other stayed');
    });

    Future<
        ({
          LumitState state,
          LumitUiState uiState,
          CompositionReference comp,
          LayerReference layer
        })> withZoomTool(
      WidgetTester tester, {
      AnimationLevel motion = AnimationLevel.none,
    }) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.zoom);
      // These read the magnification through `viewerScale`, which only tracks
      // it on Auto — a fixed tier is the tier you asked for whatever the panel
      // is showing, and Full is now the default.
      p.uiState.setPreviewResolution(PreviewResolution.auto);
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 500),
        animationLevel: motion,
      ));
      await tester.pumpAndSettle();
      return p;
    }

    testWidgets('the Zoom tool zooms in where it is clicked, and out with Alt',
        (tester) async {
      final p = await withZoomTool(tester);
      final fitted = fittedRect(tester, p.comp);
      final before = p.uiState.viewerScale;

      await tester.tapAt(fitted.center + const Offset(60, 20));
      await tester.pumpAndSettle();
      final zoomedIn = p.uiState.viewerScale;
      expect(zoomedIn, greaterThan(before),
          reason: 'a click magnifies about the point it landed on');
      expect(zoomedIn, closeTo(before * zoomToolStep, 1e-6));

      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.tapAt(fitted.center + const Offset(60, 20));
      await tester.pumpAndSettle();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);

      expect(p.uiState.viewerScale, closeTo(before, 1e-6),
          reason: 'Alt+click undoes the click before it');
    });

    testWidgets(
        'the Rotation tool turns the selection about its anchor, and'
        ' leaves unselected layers alone', (tester) async {
      final p = withLayer();
      final other = p.comp.addSolidLayer();
      p.uiState.setSelection([p.layer]);
      p.uiState.tools.select(ToolMode.rotate);
      p.uiState.model.refresh();
      await mount(tester, p);

      final fitted = fittedRect(tester, p.comp);
      final gesture = await tester
          .startGesture(Offset(fitted.center.dx, fitted.center.dy - 100));
      await tester.pump();
      await gesture
          .moveTo(Offset(fitted.center.dx + 70, fitted.center.dy - 70));
      await tester.pump();
      await gesture.moveTo(Offset(fitted.center.dx + 100, fitted.center.dy));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      final turned =
          (p.layer.getTransform().rotation as BridgeScalar_Static).field0;
      expect(turned, closeTo(90, 0.5),
          reason: 'the angle swept about the anchor is the angle written');
      expect((other.getTransform().rotation as BridgeScalar_Static).field0, 0,
          reason: 'a layer that was not selected does not turn');
    });

    testWidgets(
        'the Anchor point tool slides the pivot and leaves the picture'
        ' where it was', (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.anchor);
      await mount(tester, p);

      final before = p.layer.getTransform();
      double at(BridgeScalar s) => (s as BridgeScalar_Static).field0;
      final anchorBefore = (at(before.anchorX), at(before.anchorY));
      final positionBefore = (at(before.positionX), at(before.positionY));

      final fitted = fittedRect(tester, p.comp);
      final gesture = await tester.startGesture(fitted.center);
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(10, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final after = p.layer.getTransform();
      expect(at(after.anchorX), isNot(anchorBefore.$1),
          reason: 'the pivot moved');
      final anchorDelta = at(after.anchorX) - anchorBefore.$1;
      final positionDelta = at(after.positionX) - positionBefore.$1;
      expect(positionDelta, closeTo(anchorDelta, 0.001),
          reason: 'Position compensated exactly, so nothing appeared to move');
      expect(at(after.anchorY), closeTo(anchorBefore.$2, 0.001),
          reason: 'a sideways drag does not move the pivot vertically');
    });

    testWidgets(
        'the Anchor point tool moves a 3D layer\'s anchor from on top of its key',
        (tester) async {
      final p = withLayer();
      p.layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      p.layer.setTransform(
        prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([
          for (final (frame, value) in [(0, 500.0), (30, 1300.0)])
            BridgeKeyframe(
                time: p.comp.timeOfFrame(frame: frame),
                value: value,
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear()),
        ]),
      );
      p.uiState.model.refresh();
      p.uiState.playheadFrame.value = 30;
      p.uiState.tools.select(ToolMode.anchor);
      await mount(tester, p);
      await tester.pumpAndSettle();

      final gizmo = find.byKey(const ValueKey('viewer-gizmo'));
      LayerBox box() =>
          ((tester.widget<CustomPaint>(gizmo).painter as dynamic).motionPaths
                  as List<LayerBox>)
              .single;
      double anchor() =>
          (p.layer.getTransform().anchorX as BridgeScalar_Static).field0;
      double key() =>
          (p.layer.getTransform().positionX as BridgeScalar_Keyframed)
              .field0[1]
              .value;
      Future<void> dragKey() async {
        final gesture = await tester.startGesture(
            tester.getTopLeft(gizmo) +
                motionKeyScreen(box(), box().motionPath!.keys[1]),
            kind: PointerDeviceKind.mouse);
        for (var i = 0; i < 20; i++) {
          await gesture.moveBy(const Offset(-2, 1));
          await tester.pump(const Duration(milliseconds: 8));
        }
        await gesture.up();
        await tester.pumpAndSettle();
      }

      final was = anchor();
      final picture = box().corners;
      await dragKey();
      expect(anchor(), lessThan(was - 20));
      for (final (i, corner) in box().corners.indexed) {
        expect((corner - picture[i]).distance, lessThan(.5),
            reason: 'the picture stays where it is');
      }

      p.uiState.playheadFrame.value = 15;
      await tester.pumpAndSettle();
      final (placed, value) = (anchor(), key());
      await dragKey();
      expect(anchor(), placed);
      expect(key(), lessThan(value - 20),
          reason: 'a key away from the anchor still drags');
    });

    testWidgets("deleting a 3D layer's path key takes its depth key too",
        (tester) async {
      final p = withLayer();
      p.layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      BridgeScalar keyed(double from, double to) => BridgeScalar.keyframed([
            for (final (frame, value) in [(0, from), (30, to)])
              BridgeKeyframe(
                  time: p.comp.timeOfFrame(frame: frame),
                  value: value,
                  interpIn: const BridgeSideInterp.linear(),
                  interpOut: const BridgeSideInterp.linear()),
          ]);
      p.layer.setTransforms(props: const [
        BridgeTransformProp.positionX,
        BridgeTransformProp.positionZ,
      ], values: [
        keyed(500, 1300),
        keyed(0, 200),
      ]);
      p.uiState.model.refresh();
      p.uiState.focusPictureProperty(
          transformPath(p.layer.internallayerId.toString()));
      await mount(tester, p);
      await tester.pumpAndSettle();
      final gizmo = find.byKey(const ValueKey('viewer-gizmo'));
      final box = ((tester.widget<CustomPaint>(gizmo).painter as dynamic)
              .motionPaths as List<LayerBox>)
          .single;
      await tester.tapAt(
          tester.getTopLeft(gizmo) +
              motionKeyScreen(box, box.motionPath!.keys[1]),
          buttons: kSecondaryMouseButton,
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('viewer-key-delete')));
      await tester.pumpAndSettle();
      final tf = p.layer.getTransform();
      expect((tf.positionX as BridgeScalar_Keyframed).field0, hasLength(1));
      expect((tf.positionZ as BridgeScalar_Keyframed).field0, hasLength(1));
    });

    /// **Every tool's edit, not just the anchor's.** A drag with the Selection
    /// tool and a turn with the Rotation tool go the same way: the Viewer
    /// commits, and the read model the Timeline's rows and the Effect controls
    /// draw from has to be refreshed, or the numbers sit still while the
    /// picture moves.
    testWidgets('a move and a turn reach the read model too', (tester) async {
      double? modelValue(LumitUiState ui, LayerReference layer,
          BridgeScalar Function(BridgeTransform) pick) {
        final entry = ui.model.byId(layer.internallayerId);
        final tf = entry?.info.transform;
        if (tf == null) return null;
        final v = pick(tf);
        return v is BridgeScalar_Static ? v.field0 : null;
      }

      for (final (tool, pick, what)
          in <(ToolMode, BridgeScalar Function(BridgeTransform), String)>[
        (ToolMode.select, (tf) => tf.positionX, 'a move'),
        (ToolMode.rotate, (tf) => tf.rotation, 'a turn'),
      ]) {
        final p = withLayer();
        p.uiState.setSelection([p.layer]);
        p.uiState.tools.select(tool);
        p.uiState.model.refresh();
        await mount(tester, p);

        final before = modelValue(p.uiState, p.layer, pick);
        final fitted = fittedRect(tester, p.comp);
        final gesture = await tester
            .startGesture(Offset(fitted.center.dx, fitted.center.dy - 80));
        await tester.pump();
        for (var i = 0; i < 6; i++) {
          await gesture.moveBy(const Offset(12, 6));
          await tester.pump();
        }
        await gesture.up();
        await tester.pumpAndSettle();

        expect(modelValue(p.uiState, p.layer, pick), isNot(before),
            reason: '$what must reach the model the panels draw from');
      }
    });

    testWidgets('a shape drag adds a mask to the selected layer',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.shapeEllipse);
      await mount(tester, p);
      expect(p.layer.getMasks(), isEmpty);

      final fitted = fittedRect(tester, p.comp);
      final gesture =
          await tester.startGesture(fitted.center - const Offset(60, 40));
      await tester.pump();
      await gesture.moveTo(fitted.center);
      await tester.pump();
      await gesture.moveTo(fitted.center + const Offset(60, 40));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      final masks = p.layer.getMasks();
      expect(masks, hasLength(1));
      expect(masks.single.name, 'Ellipse');
      expect(masks.single.closed, isTrue);
      expect(masks.single.vertices, hasLength(4),
          reason: 'an ellipse is four cubics');
      final xs = [for (final v in masks.single.vertices) v.x];
      expect(xs.reduce((a, b) => a < b ? a : b), greaterThan(0));
      expect(xs.reduce((a, b) => a > b ? a : b), lessThan(1920));
    });

    testWidgets('Alt grows a shape from its middle, and Shift with it keeps it even',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.shapeEllipse);
      await mount(tester, p);
      final fitted = fittedRect(tester, p.comp);
      final gesture = await tester.startGesture(fitted.center);
      await tester.pump();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await gesture.moveBy(const Offset(30, 10));
      await gesture.moveBy(const Offset(30, 10));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      final even = await tester.startGesture(fitted.center);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await even.moveBy(const Offset(30, 10));
      await even.moveBy(const Offset(30, 10));
      await even.up();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await tester.pumpAndSettle();

      final masks = p.layer.getMasks();
      expect(masks, hasLength(2));
      var points = masks.first.vertices;
      double span(double Function(BridgeVertex) of) =>
          points.map(of).reduce(math.max) - points.map(of).reduce(math.min);
      double middle(double Function(BridgeVertex) of) =>
          (points.map(of).reduce(math.max) + points.map(of).reduce(math.min)) /
          2;
      expect(span((v) => v.x), closeTo(span((v) => v.y) * 3, 1));
      expect(middle((v) => v.x), closeTo(960, 1));
      expect(middle((v) => v.y), closeTo(540, 1));
      points = masks.last.vertices;
      expect(span((v) => v.x), closeTo(span((v) => v.y), 0.5));
      expect(middle((v) => v.x), closeTo(960, 1));
      expect(middle((v) => v.y), closeTo(540, 1));
    });

    testWidgets('Alt held before a drag draws a mask, and a second press '
        'grows it from its middle', (tester) async {
      final p = withLayer();
      p.uiState.setSelection(const []);
      p.uiState.tools.select(ToolMode.shapeRectangle);
      await mount(tester, p);
      final middle = fittedRect(tester, p.comp).center;
      Future<void> draw({bool again = false}) async {
        final drag = await tester.startGesture(middle);
        await drag.moveBy(const Offset(30, 20));
        await tester.pump();
        if (again) {
          await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
          await drag.moveBy(const Offset(1, 0));
          await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
        }
        await drag.moveBy(const Offset(30, 20));
        await drag.up();
        await tester.pumpAndSettle();
      }

      await draw();
      final shape = p.comp.getLayers().first;
      p.uiState.setSelection([shape]);
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await draw();
      await draw(again: true);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);

      expect(shape.getShapeContents().items, hasLength(1));
      final [corner, grown] = [
        for (final mask in shape.getMasks())
          mask.vertices.map((v) => v.x).toList()..sort()
      ];
      expect(corner.last - corner.first,
          closeTo((grown.last - grown.first) / 2, 10));
      expect(corner.first, closeTo((grown.first + grown.last) / 2, 1));
    });

    testWidgets('the Pen closes on a press that slips, drops a point let go '
        'late, and draws nothing for a locked layer', (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.pen);
      await mount(tester, p);
      final centre = fittedRect(tester, p.comp).center;
      final corners = [
        centre - const Offset(80, 60),
        centre + const Offset(80, -60),
        centre + const Offset(0, 70),
      ];
      Future<void> place(int points) async {
        for (final at in corners.take(points)) {
          await tester.tapAt(at);
          await tester.pumpAndSettle();
        }
      }

      await place(3);
      final slip = await tester.startGesture(corners.first,
          kind: PointerDeviceKind.mouse);
      await slip.moveBy(const Offset(2, 2));
      await slip.moveBy(const Offset(2, 0));
      await slip.up();
      await tester.pumpAndSettle();
      expect(p.layer.getMasks().single.vertices, hasLength(3));
      expect(p.layer.getMasks().single.closed, isTrue);

      await place(2);
      final late = await tester.startGesture(corners.last,
          kind: PointerDeviceKind.mouse);
      await late.moveBy(const Offset(20, 20));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await late.up();
      await tester.pumpAndSettle();
      expect(p.layer.getMasks(), hasLength(2));
      expect(p.uiState.penKeys.any((takes) => takes(const KeyDownEvent(
          physicalKey: PhysicalKeyboardKey.backspace,
          logicalKey: LogicalKeyboardKey.backspace,
          timeStamp: Duration.zero))), isFalse);

      await place(2);
      p.layer.setSwitch(switch_: BridgeLayerSwitch.locked, on_: true);
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      await place(2);
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pumpAndSettle();
      expect(p.comp.getLayers(), hasLength(1));
      expect(p.layer.getMasks(), hasLength(2));
    });

    testWidgets('the Pen closes on the first point, and Enter leaves a path open',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.pen);
      await mount(tester, p);

      final fitted = fittedRect(tester, p.comp);
      final first = fitted.center - const Offset(80, 60);
      await tester.tapAt(first);
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(80, -60));
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(0, 70));
      await tester.pumpAndSettle();
      expect(p.layer.getMasks(), isEmpty,
          reason: 'an open path is a shape being drawn, not a mask yet');

      await tester.tapAt(first);
      await tester.pumpAndSettle();

      final masks = p.layer.getMasks();
      expect(masks, hasLength(1));
      expect(masks.single.name, 'Mask 1');
      expect(masks.single.vertices, hasLength(3));
      expect(masks.single.closed, isTrue);

      await tester.tapAt(first);
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(80, 60));
      await tester.pumpAndSettle();
      // Handed to the Pen the way the shell hands it, as there is no shell here.
      bool penKey(PhysicalKeyboardKey physical, LogicalKeyboardKey logical) =>
          p.uiState.penKeys.any((takes) => takes(KeyDownEvent(
              physicalKey: physical,
              logicalKey: logical,
              timeStamp: Duration.zero)));
      penKey(PhysicalKeyboardKey.enter, LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      final open = p.layer.getMasks().last;
      expect(open.vertices, hasLength(2));
      expect(open.closed, isFalse);

      p.uiState.clearSelection();
      p.uiState.selectedProperties.value = [
        '${p.layer.internallayerId}/masks/${open.id}/path'
      ];
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(80, 60));
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(-80, 60));
      await tester.pumpAndSettle();
      await tester.tapAt(fitted.center + const Offset(-80, 0));
      await tester.pumpAndSettle();
      expect(
          penKey(PhysicalKeyboardKey.delete, LogicalKeyboardKey.delete),
          isTrue);
      expect(penKey(PhysicalKeyboardKey.enter, LogicalKeyboardKey.enter),
          isTrue);
      await tester.pumpAndSettle();
      final carried = p.layer.getMasks();
      expect(carried, hasLength(2));
      expect(carried.last.vertices, hasLength(3));
      expect(carried.last.closed, isFalse);
    });

    testWidgets('a masked layer moves from the picture with no row picked',
        (tester) async {
      final p = withLayer();
      BridgeVertex at(double x, double y) => BridgeVertex(
          x: x, y: y, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0);
      p.layer.addMask(
        mask: BridgeMask(
          id: UuidValue.fromString(const Uuid().v4()),
          name: 'Rectangle',
          vertices: [at(560, 340), at(1360, 340), at(1360, 740), at(560, 740)],
          closed: true,
          inverted: false,
          opacity: const BridgeScalar.static_(100),
          mode: BridgeMaskMode.add,
          feather: const BridgeScalar.static_(0),
          vertexFeather: const [],
          expansion: const BridgeScalar.static_(0),
          pathKeys: const [],
        ),
      );
      p.uiState.model.refresh();
      await mount(tester, p);
      double x() =>
          (p.layer.getTransform().positionX as BridgeScalar_Static).field0;
      final before = x();
      final path = p.layer.getMasks().single.vertices;

      final gesture =
          await tester.startGesture(fittedRect(tester, p.comp).center);
      await tester.pump();
      for (var i = 0; i < 8; i++) {
        await gesture.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      expect(x(), greaterThan(before));
      expect(p.layer.getMasks().single.vertices, path);
    });

    testWidgets('a mask\'s points can be swept up and dragged', (tester) async {
      final p = withLayer();
      p.layer.addMask(
        mask: BridgeMask(
          id: UuidValue.fromString(const Uuid().v4()),
          name: 'Rectangle',
          vertices: const [
            BridgeVertex(
                x: 860, y: 440, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 1060, y: 440, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 1060, y: 640, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            BridgeVertex(
                x: 860, y: 640, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
          ],
          closed: true,
          inverted: false,
          opacity: const BridgeScalar.static_(100),
          mode: BridgeMaskMode.add,
          feather: const BridgeScalar.static_(0),
          vertexFeather: const [],
          expansion: const BridgeScalar.static_(0),
          pathKeys: const [],
        ),
      );
      p.uiState.model.refresh();
      await mount(tester, p);

      final before = p.layer.getMasks().single.vertices;
      final fitted = fittedRect(tester, p.comp);
      Offset onScreen(double x, double y) => Offset(
            fitted.left + x / 1920 * fitted.width,
            fitted.top + y / 1080 * fitted.height,
          );

      // Sweep the top two points only, starting from empty space *outside* the
      // picture: a press inside a selected layer moves that layer, which is
      // what the Selection tool has always done and what After Effects
      // does. The surround is the empty part a marquee starts from.
      final panel = tester.getRect(find.byKey(const ValueKey('viewer-stage')));
      final gesture =
          await tester.startGesture(panel.topLeft + const Offset(2, 2));
      await tester.pump();
      await gesture.moveTo(onScreen(1000, 480));
      await tester.pump();
      await gesture.moveTo(onScreen(1100, 500));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      expect(p.layer.getMasks().single.vertices.first.x, before.first.x);

      final drag = await tester.startGesture(onScreen(860, 440));
      await tester.pump();
      // Past the framework's pan slop, which is larger than the touch slop.
      for (var i = 0; i < 10; i++) {
        await drag.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await drag.up();
      await tester.pumpAndSettle();

      final after = p.layer.getMasks().single.vertices;
      expect(after[0].x, greaterThan(before[0].x),
          reason: 'the swept top-left point moved');
      expect(after[1].x, greaterThan(before[1].x),
          reason: 'and so did the other one the sweep caught');
      expect(after[3].x, closeTo(before[3].x, 0.001),
          reason: 'the points the sweep missed stayed put');

      final mask = p.layer.getMasks().single;
      p.layer.setMask(
          mask: maskWithVertices(mask, [mask.vertices[3], ...mask.vertices]));
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      p.state.settleHistory();
      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final again = await tester.startGesture(onScreen(after[0].x, 440));
      await tester.pump();
      for (var i = 0; i < 10; i++) {
        await again.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await again.up();
      await tester.pumpAndSettle();
      final last = p.layer.getMasks().single.vertices;
      expect(last[0].x, greaterThan(after[0].x));
      expect(last[1].x, after[1].x);
    });

    for (final over in ['empty space', 'another layer']) {
    testWidgets("a shape layer's points can be swept up from $over and dragged",
        (tester) async {
      final p = withLayer();
      p.comp.addSolidLayer();
      final item = UuidValue.fromString(const Uuid().v4());
      final shape = p.comp.addShapeLayer(
        name: 'Square',
        contents: [
          BridgeShapeItem(
            id: item,
            name: 'Rectangle',
            vertices: const [
              BridgeVertex(
                  x: 400, y: 200, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 600, y: 200, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 600, y: 400, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
              BridgeVertex(
                  x: 400, y: 400, tanInX: 0, tanInY: 0, tanOutX: 0, tanOutY: 0),
            ],
            closed: true,
            fill: const BridgeColour(
                r: BridgeScalar.static_(1),
                g: BridgeScalar.static_(1),
                b: BridgeScalar.static_(1),
                a: BridgeScalar.static_(1)),
            stroke: null,
            strokeWidth: const BridgeScalar.static_(0),
            opacity: const BridgeScalar.static_(100),
            dashes: const [],
            dashOffset: const BridgeScalar.static_(0),
            gradient: 0,
            gradientColour: null,
            gradientStartX: const BridgeScalar.static_(0),
            gradientStartY: const BridgeScalar.static_(0),
            gradientEndX: const BridgeScalar.static_(0),
            gradientEndY: const BridgeScalar.static_(0),
            gradientStartOpacity: const BridgeScalar.static_(100),
            gradientEndOpacity: const BridgeScalar.static_(100),
            gradientStartPosition: const BridgeScalar.static_(0),
            gradientEndPosition: const BridgeScalar.static_(100),
            gradientMidpoints: Float64List(0),
            gradientHighlight: const BridgeScalar.static_(0),
            gradientHighlightAngle: const BridgeScalar.static_(0),
            gradientStops: const [],
            gradientMixing: 0,
            combine: 0,
            hidden: false,
            fillHidden: false,
            strokeHidden: false,
            keepWidth: false,
            pathKeys: const [],
          ),
        ],
      );
      p.uiState.setSelection([shape]);
      p.uiState.selectedProperties.value = [
        '${shape.internallayerId}/contents/$item/path'
      ];
      p.uiState.model.refresh();
      await mount(tester, p);

      final before = shape.getShapeContents().items.single.vertices;
      final fitted = fittedRect(tester, p.comp);
      Offset onScreen(double x, double y) => Offset(
            fitted.left + x / 1920 * fitted.width,
            fitted.top + y / 1080 * fitted.height,
          );

      // Sweep the top two points, starting from empty space outside the
      // picture — exactly as the mask case does. Art coordinates are where the
      // art is drawn: this layer's box starts at the art's own corner,
      // so a point at art (400, 200) is at composition (400, 200).
      final panel = tester.getRect(find.byKey(const ValueKey('viewer-stage')));
      final gesture = await tester.startGesture(over == 'another layer'
          ? onScreen(100, 100)
          : panel.topLeft + const Offset(2, 2));
      await tester.pump();
      await gesture.moveTo(onScreen(500, 250));
      await tester.pump();
      await gesture.moveTo(onScreen(700, 300));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();
      expect(shape.getShapeContents().items.single.vertices.first.x, before.first.x,
          reason: 'a sweep only chooses; nothing has moved yet');
      expect(p.uiState.selectedLayerIds, {shape.internallayerId});

      final drag = await tester.startGesture(onScreen(400, 200));
      await tester.pump();
      // Past the framework's pan slop, which is larger than the touch slop.
      for (var i = 0; i < 10; i++) {
        await drag.moveBy(const Offset(6, 0));
        await tester.pump();
      }
      await drag.up();
      await tester.pumpAndSettle();

      final after = shape.getShapeContents().items.single.vertices;
      expect(after[0].x, greaterThan(before[0].x),
          reason: 'the swept top-left point moved');
      expect(after[1].x, greaterThan(before[1].x),
          reason: 'and so did the other one the sweep caught');
      expect(after[3].x, closeTo(before[3].x, 0.001),
          reason: 'the points the sweep missed stayed put');
      expect(after[0].y, closeTo(before[0].y, 0.001),
          reason: 'a horizontal drag moves nothing vertically');
    });
    }

    /// **Two undo steps for a whole typing session, and no more.**
    ///
    /// Making the layer used to be three ops and finishing the edit two more,
    /// so `Ctrl+Z` walked back through states nobody had ever seen: an empty
    /// box, then the word "Text", then at last the layer going away. Making it
    /// is one step now and typing into it is another, so the first undo takes
    /// back what was typed and the very next one removes the layer.
    testWidgets('a typed layer undoes in two steps: the words, then the layer',
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      p.uiState
        ..setSelectedComp(comp)
        ..tools.select(ToolMode.typeHorizontal);
      await tester.pumpWidget(hostPanel(
        child: const ViewerPanelFrb(),
        state: p.state,
        uiState: p.uiState,
        size: const Size(700, 500),
      ));
      await tester.pump();

      await tester.tapAt(fittedRect(tester, comp).center);
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText), 'Title');
      await tester.pump();
      p.uiState.tools.select(ToolMode.select);
      await tester.pumpAndSettle();
      expect(comp.getLayers().single.getText()!.text, 'Title');

      p.state.project!.undo();
      expect(comp.getLayers(), hasLength(1),
          reason: 'the first undo is the typing, not the layer');
      expect(comp.getLayers().single.getText()!.text, isEmpty);

      p.state.project!.undo();
      expect(comp.getLayers(), isEmpty,
          reason: 'and the very next one removes the layer, whole');
    });

    testWidgets('a brush drag paints a stroke on the selected layer',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.brush);
      await mount(tester, p);

      expect(find.byType(ViewerPaintLayer), findsOneWidget);
      // The hardware crosshair leads — the overlay asks the platform
      // for the precise pointer instead of hiding it, so aiming happens at
      // input rate however slowly the application is repainting. The ring is
      // decoration.
      expect(
        tester
            .widget<DrawnPointerRegion>(find.descendant(
                of: find.byType(ViewerPaintLayer),
                matching: find.byType(DrawnPointerRegion)))
            .cursor,
        SystemMouseCursors.precise,
      );
      expect(p.layer.getPaint(), isEmpty);

      final fitted = fittedRect(tester, p.comp);
      final gesture = await tester.startGesture(fitted.center);
      await tester.pump();
      for (var i = 0; i < 6; i++) {
        await gesture.moveBy(const Offset(10, 4));
        await tester.pump();
      }
      await gesture.up();
      await tester.pumpAndSettle();

      final strokes = p.layer.getPaint();
      expect(strokes, hasLength(1), reason: 'one drag, one stroke');
      expect(strokes.single.name, startsWith('Brush'));
      expect(strokes.single.mode, BridgePaintMode.paint);
      expect(strokes.single.points.length, greaterThan(1),
          reason: 'the path the pointer took, not one dab');
      expect(strokes.single.width, p.uiState.tools.brushSize);

      final size = p.comp.getSize();
      expect(strokes.single.points.first.x,
          closeTo(size.width / 2, size.width * 0.02));

      final typing = OverlayEntry(
          builder: (_) => Align(
              child: HouseTextField(
                  controller: TextEditingController(text: '24'),
                  autofocus: true)));
      Overlay.of(tester.element(find.byType(ViewerPaintLayer))).insert(typing);
      await tester.pumpAndSettle();
      await tester.sendKeyEvent(LogicalKeyboardKey.backspace);
      expect(p.layer.getPaint(), hasLength(1), reason: 'Backspace was typed');
      typing.remove();
      await tester.pumpAndSettle();

      p.state.project!.undo();
      p.uiState.model.refresh();
      expect(p.layer.getPaint(), isEmpty, reason: 'one undo step');
    });

    testWidgets('a stylus drag commits the pressure it was drawn with',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.brush);
      await mount(tester, p);
      final fitted = fittedRect(tester, p.comp);

      // The drag callbacks carry no pressure, so the events are made by hand:
      // this is exactly the stream a pen tablet raises.
      Future<void> penDrag(Offset from, List<double> presses) async {
        var at = from;
        tester.binding.handlePointerEvent(PointerDownEvent(
            pointer: 8,
            kind: PointerDeviceKind.stylus,
            position: at,
            pressure: presses.first,
            pressureMin: 0,
            pressureMax: 1));
        await tester.pump();
        for (final press in presses.skip(1)) {
          at += const Offset(12, 0);
          tester.binding.handlePointerEvent(PointerMoveEvent(
              pointer: 8,
              kind: PointerDeviceKind.stylus,
              position: at,
              delta: const Offset(12, 0),
              pressure: press,
              pressureMin: 0,
              pressureMax: 1));
          await tester.pump();
        }
        tester.binding.handlePointerEvent(PointerUpEvent(
            pointer: 8, kind: PointerDeviceKind.stylus, position: at));
        await tester.pumpAndSettle();
      }

      const presses = <double>[1, 0.9, 0.75, 0.5, 0.3, 0.2];
      await penDrag(fitted.center, presses);
      final pressed = p.layer.getPaint().single.points;
      expect(pressed.last.pressure, closeTo(0.2, 1e-6),
          reason: 'the press the pen ended on');
      expect(pressed.any((point) => point.pressure < 0.5), isTrue,
          reason: 'and the lighter part of the gesture came across');

      // With the toggle off the same pen leaves the stroke a mouse would: a
      // full press at every point, which the engine stores as none at all.
      p.uiState.tools.brushPressureSize = false;
      await tester.pumpAndSettle();
      await penDrag(fitted.center + const Offset(0, 40), presses);
      expect(
        p.layer.getPaint().last.points.map((point) => point.pressure),
        everyElement(1.0),
      );
    });

    testWidgets('the eraser and the clone stamp commit their own modes',
        (tester) async {
      final p = withLayer();
      p.uiState.tools.select(ToolMode.eraser);
      await mount(tester, p);
      final fitted = fittedRect(tester, p.comp);

      Future<void> paintAt(Offset from) async {
        final gesture = await tester.startGesture(from);
        await tester.pump();
        for (var i = 0; i < 6; i++) {
          await gesture.moveBy(const Offset(9, 0));
          await tester.pump();
        }
        await gesture.up();
        await tester.pumpAndSettle();
      }

      await paintAt(fitted.center);
      expect(p.layer.getPaint().single.mode, BridgePaintMode.erase);

      p.uiState.tools.select(ToolMode.cloneStamp);
      await tester.pump();
      await paintAt(fitted.center + const Offset(0, 40));
      expect(p.layer.getPaint(), hasLength(1),
          reason: 'no source yet, so nothing was stamped');
      expect(p.state.notice.value?.message, contains('clone source'));

      await tester.sendKeyDownEvent(LogicalKeyboardKey.altLeft);
      await tester.tapAt(fitted.center - const Offset(80, 0));
      await tester.pumpAndSettle();
      await tester.sendKeyUpEvent(LogicalKeyboardKey.altLeft);
      await paintAt(fitted.center + const Offset(0, 40));

      final strokes = p.layer.getPaint();
      expect(strokes, hasLength(2));
      expect(strokes.last.mode, BridgePaintMode.clone);
      expect(strokes.last.cloneOffsetX, lessThan(0),
          reason: 'the source was to the left of where the stroke began');
    });

    testWidgets('a shape drag with nothing selected makes a shape layer',
        (tester) async {
      final p = withLayer();
      p.uiState.clearSelection();
      p.uiState.tools.select(ToolMode.shapeRectangle);
      await mount(tester, p);

      final before = p.comp.getLayers().length;
      final fitted = fittedRect(tester, p.comp);
      final gesture = await tester.startGesture(fitted.center);
      await tester.pump();
      await gesture.moveBy(const Offset(40, 30));
      await tester.pump();
      await gesture.moveBy(const Offset(40, 30));
      await tester.pump();
      await gesture.up();
      await tester.pumpAndSettle();

      final layers = p.comp.getLayers();
      expect(layers.length, before + 1, reason: 'one drag, one shape layer');
      final shape = layers.first;
      expect(shape.getKind(), BridgeLayerKind.shape,
          reason: 'and it is at the top of the stack');
      final contents = shape.getShapeContents();
      expect(contents, hasLength(1));
      expect(contents.items.single.name, 'Rectangle');
      expect(contents.items.single.vertices, hasLength(4));
      expect(contents.items.single.fill, isNotNull,
          reason: "it takes the toolbar's fill");

      final size = p.comp.getSize();
      double still(dynamic s) => (s as dynamic).field0 as double;
      expect(still(shape.getTransform().positionX),
          closeTo(size.width / 2, size.width * 0.02));

      expect(p.uiState.selectedLayerIds, contains(shape.internallayerId));
      p.uiState.model.refresh();
      await tester.pumpAndSettle();
      final again = await tester.startGesture(fitted.center);
      await tester.pump();
      await again.moveBy(const Offset(-40, -30));
      await tester.pump();
      await again.moveBy(const Offset(-40, -30));
      await tester.pump();
      await again.up();
      await tester.pumpAndSettle();
      expect(p.comp.getLayers().length, before + 1);
      expect(shape.getShapeContents().items, hasLength(2));
      expect(shape.getMasks(), isEmpty);
    });

    testWidgets('the camera tools orbit, track and dolly the active camera',
        (tester) async {
      final p = withLayer();
      final camera = p.comp.addCameraLayer();
      p.uiState.model.refresh();
      p.uiState.tools.select(ToolMode.cameraOrbit);
      await mount(tester, p);

      double still(dynamic s) => (s as dynamic).field0 as double;
      final before = camera.getTransform();
      final centre = fittedRect(tester, p.comp).center;

      Future<void> drag(Offset by) async {
        final gesture = await tester.startGesture(centre);
        await tester.pump();
        for (var i = 0; i < 6; i++) {
          await gesture.moveBy(by / 6);
          await tester.pump();
        }
        await gesture.up();
        await tester.pumpAndSettle();
      }

      // The pose the tools work in: the layer's position is the **eye**, and
      // the pivot is the point `zoom` in front of it (docs/impl/camera.md §4).
      CameraPose poseOf(BridgeTransform tf) => CameraPose(
            position: (
              still(tf.positionX),
              still(tf.positionY),
              still(tf.positionZ)
            ),
            rotation: (
              still(tf.rotationX),
              still(tf.rotationY),
              still(tf.rotation)
            ),
            zoom: still(tf.camera!.zoom),
          );

      await drag(const Offset(120, 0));
      var after = camera.getTransform();
      expect(still(after.rotationY), isNot(still(before.rotationY)));
      expect(poseOf(after).pivot.$1, closeTo(poseOf(before).pivot.$1, 0.001),
          reason: 'an orbit swings round what the camera looks at');
      expect(still(after.positionX), isNot(still(before.positionX)),
          reason: 'and the eye is what moved');

      p.uiState.tools.select(ToolMode.cameraPan);
      await tester.pump();
      final beforeTrack = camera.getTransform();
      await drag(const Offset(0, 90));
      after = camera.getTransform();
      expect(still(after.positionY), isNot(still(beforeTrack.positionY)));
      expect(
          still(after.rotationY), closeTo(still(beforeTrack.rotationY), 1e-9));

      p.uiState.tools.select(ToolMode.cameraDolly);
      await tester.pump();
      final beforeDolly = camera.getTransform();
      await drag(const Offset(150, 0));
      after = camera.getTransform();
      final f = poseOf(beforeDolly).axes.forward;
      final (e0, e1) = (poseOf(beforeDolly).position, poseOf(after).position);
      expect(
          (e1.$1 - e0.$1) * f.$1 +
              (e1.$2 - e0.$2) * f.$2 +
              (e1.$3 - e0.$3) * f.$3,
          greaterThan(0));

      BridgeKeyframe key(int frame, double value) => BridgeKeyframe(
            time: p.comp.timeOfFrame(frame: frame),
            value: value,
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          );
      final placed = camera.getTransform();
      final x = still(placed.positionX);
      camera.setTransform(
        prop: BridgeTransformProp.positionX,
        value: BridgeScalar.keyframed([key(0, x), key(30, x + 200)]),
      );
      p.uiState.model.refresh();
      p.uiState.playheadFrame.value = 10;
      p.uiState.tools.select(ToolMode.cameraOrbit);
      await tester.pump();
      await drag(const Offset(120, 0));
      List<BridgeKeyframe> keysOfX() =>
          (camera.getTransform().positionX as BridgeScalar_Keyframed).field0;
      expect(keysOfX(), hasLength(3), reason: 'a key landed at the playhead');
      expect(camera.getTransform().rotationY, isA<BridgeScalar_Static>());
      expect(still(camera.getTransform().rotationY),
          isNot(closeTo(still(placed.rotationY), 1e-9)));
      p.state.project!.undo();
      expect(keysOfX(), hasLength(2), reason: 'the drag was one undo step');
      expect(still(camera.getTransform().rotationY),
          closeTo(still(placed.rotationY), 1e-9));
    });

    testWidgets('the Viewer places children of every kind of parent as the engine does',
        (tester) async {
      final p = withLayer();
      final comp = p.comp;
      void set(LayerReference l, Map<BridgeTransformProp, double> values) =>
          l.setTransforms(
              props: values.keys.toList(),
              values: [for (final v in values.values) BridgeScalar.static_(v)]);

      final flat = comp.addNullLayer();
      set(flat, {
        BridgeTransformProp.positionX: 300,
        BridgeTransformProp.positionZ: -50,
        BridgeTransformProp.rotationX: 60,
        BridgeTransformProp.rotation: 10,
      });
      final big = comp.addNullLayer();
      big.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
      set(big, {
        BridgeTransformProp.positionX: 900,
        BridgeTransformProp.scaleX: 200,
        BridgeTransformProp.scaleY: 200,
        BridgeTransformProp.rotationY: 20,
      });
      final onBig = comp.addCameraLayer();
      onBig.setParent(parent: big.internallayerId, frame: 0);
      set(onBig, {
        BridgeTransformProp.positionX: 40,
        BridgeTransformProp.positionY: -30,
        BridgeTransformProp.positionZ: -500,
        BridgeTransformProp.rotationY: 15,
      });
      final aimed = comp.addCameraLayer();
      final camera = aimed.getCameraSettings()!;
      aimed.setCameraSettings(
          settings: BridgeCameraSettings(
              twoNode: true,
              depthOfField: false,
              lockToZoom: camera.lockToZoom,
              filmSizeMm: camera.filmSizeMm,
              pxPerMetre: camera.pxPerMetre));
      set(aimed, {
        BridgeTransformProp.positionZ: -600,
        BridgeTransformProp.rotation: 20,
        BridgeTransformProp.poiX: 400,
        BridgeTransformProp.poiY: 300,
        BridgeTransformProp.poiZ: 200,
      });
      final beam = comp.addLightLayer(kind: 1);
      beam.setLightSettings(
          settings: const BridgeLightSettings(
              kind: BridgeLightKind.spot,
              falloff: BridgeLightFalloff.none,
              twoNode: true,
              castsShadows: false,
              inAir: false,
              noisy: false,
              source: null,
              background: false));
      set(beam, {
        BridgeTransformProp.positionZ: -300,
        BridgeTransformProp.rotation: -15,
        BridgeTransformProp.poiX: 700,
        BridgeTransformProp.poiY: 100,
        BridgeTransformProp.poiZ: 500,
      });
      final probes = [
        for (final parent in [flat, onBig, aimed, beam])
          () {
            final probe = comp.addLightLayer(kind: 0);
            probe.setParent(parent: parent.internallayerId, frame: 0);
            set(probe, {
              BridgeTransformProp.positionX: 30,
              BridgeTransformProp.positionY: -20,
              BridgeTransformProp.positionZ: 40,
            });
            return probe;
          }()
      ];

      const view = BridgeCameraPose(
          zoom: 2000,
          x: 900,
          y: 300,
          z: -2500,
          rotationX: -10,
          rotationY: 25,
          rotationZ: 0);
      final rows = comp.viewProjection(frame: 0, view: view);
      final marks = comp.wireframes(
          frame: 0,
          view: view,
          ground: false,
          grid: false,
          only: [for (final probe in probes) probe.internallayerId],
          mediaSizes: const []);
      final layers = comp.getModel().layers;
      final byId = {for (final e in layers) e.layer.internallayerId: e};
      for (final probe in probes) {
        final entry = byId[probe.internallayerId]!;
        final parent = parentMatrix(
          entry,
          byId,
          (e) => e.info.transform,
          (s, _, __) => (s as BridgeScalar_Static).field0,
          cameraPose: (c) => c.layer.cameraOwnPoseAt(frame: 0),
        )!;
        final m = parent.storage;
        final w = [
          for (var r = 0; r < 3; r++)
            m[r] * 30 + m[4 + r] * -20 + m[8 + r] * 40 + m[12 + r]
        ];
        double row(int r) =>
            rows[r * 4] * w[0] +
            rows[r * 4 + 1] * w[1] +
            rows[r * 4 + 2] * w[2] +
            rows[r * 4 + 3];
        final mark = marks.lights
            .firstWhere((l) => l.layer == probe.internallayerId)
            .at;
        expect(row(0) / row(2), closeTo(mark.x, 0.05),
            reason: 'x under ${entry.info.parent}');
        expect(row(1) / row(2), closeTo(mark.y, 0.05),
            reason: 'y under ${entry.info.parent}');
      }
    });

    testWidgets('relinking the missing footage clears the badge',
        (tester) async {
      final p = withLayer();
      final gone = p.state.project!.importFootage(path: 'C:/nowhere/gone.mp4');
      p.comp.addFootageLayer(footage: gone);
      await mount(tester, p);
      final badge = find.byKey(const ValueKey('viewer-missing'));
      await settleFrb(tester, until: () => badge.evaluate().isNotEmpty);
      expect(badge, findsOneWidget);

      await tester.runAsync(() => gone.relink(path: silentWavFile()));
      await settleFrb(tester, until: () => badge.evaluate().isEmpty);
      expect(badge, findsNothing);
    });
    // Without the built library there is nothing to test against; the harness
    // throws with the command to run.

    /// Moving the playhead from anywhere must repaint the Viewer. Only the
    /// Viewer's own transport used to render, so dragging the Timeline's
    /// playhead — or pressing an arrow key — moved the playhead and left the
    /// picture on the old frame.
    testWidgets('a playhead move from outside the Viewer renders',
        (tester) async {
      final p = withLayer();
      final sub = p.state.onWorkerResponse.listen((_) {});
      addTearDown(sub.cancel);
      await mount(tester, p);

      final before = p.uiState.frameArrived.value;
      p.uiState.playheadFrame.value = 12;
      await tester.pump();

      // The first render of a session also builds the renderer, so allow for
      // that before asserting anything about the picture. Frames arrive as
      // shared-texture handles; in a widget test the platform channel
      // has no handler so no texture registers, but every arrival still bumps
      // `frameArrived` — which is the fact being asserted.
      await settleFrb(
        tester,
        until: () => p.uiState.frameArrived.value > before,
        minRounds: 10,
        maxRounds: coldWorkerRounds,
      );
      expect(p.uiState.frameArrived.value, greaterThan(before),
          reason: 'a frame was rendered for the moved playhead');
    }, skip: zeroCopyViewerUnavailable);

    /// A still Viewer must go quiet. While the in-flight rule was being built
    /// it re-asked for the frame it had just been given, so the engine rendered
    /// the same picture over and over for as long as the panel was open.
    /// Scroll-zoom (docs/07 §2.2): the wheel leans the picture in about the
    /// cursor. Observable through the scale the Viewer reports to the engine —
    /// zooming in shows more comp pixels per screen pixel, so it rises — and
    /// through the picker showing a true percentage between its steps.
    testWidgets('the wheel zooms the picture about the cursor', (tester) async {
      final p = withLayer();
      // Auto, because this reads the magnification through the preview scale
      // and only Auto follows the panel; Full is the default.
      p.uiState.setPreviewResolution(PreviewResolution.auto);
      await mount(tester, p);

      final before = p.uiState.viewerScale;
      final centre = tester.getCenter(find.byType(ViewerPanelFrb));
      final pointer = TestPointer(1, PointerDeviceKind.mouse);
      pointer.hover(centre);
      for (var i = 0; i < 3; i++) {
        await tester.sendEventToBinding(pointer.scroll(const Offset(0, -120)));
        await tester.pump();
      }

      expect(p.uiState.viewerScale, greaterThan(before),
          reason: 'zooming in raises the on-screen fraction of the comp');
      expect(find.textContaining('%'), findsWidgets);

      // And back out well past fit. The picture really does get smaller — and
      // the resolution the engine is asked for does **not** follow it down:
      // zooming out means "let me see more of it", not "make it coarser", and
      // lowering it threw away every cached frame to do so.
      for (var i = 0; i < 8; i++) {
        await tester.sendEventToBinding(pointer.scroll(const Offset(0, 120)));
        await tester.pump();
      }
      expect(shownZoom(tester), lessThan(before));
      expect(p.uiState.viewerScale, closeTo(before, 1e-9));
    });

    testWidgets('a still playhead stops asking for renders', (tester) async {
      final p = withLayer();
      await mount(tester, p);

      var frames = 0;
      final sub = p.state.onWorkerResponse.listen((msg) {
        // **A published picture, and nothing else.** The idle cache fill is
        // SUPPOSED to work while the playhead is still and announces
        // each banked frame; what must go quiet is the PICTURE being
        // re-rendered and re-published.
        //
        // This used to count every message that was not a `CacheFilled`, which
        // has not meant "a render" for some time: one render also reports its
        // progress (docs/13 §7.1) and is measured an idle turn AFTER it
        // was served. Those arrive around the picture rather than with
        // it, so whether a trailing one landed before or after the count was
        // taken decided the test — and the count it was compared against was
        // taken the moment `frameArrived` bumped, which is the middle of that
        // spread. Counting the publish itself is both stabler and stricter: a
        // second picture is exactly the regression, and now nothing else can
        // stand in for one.
        if (msg is WorkerResponse_RenderedSharedTexture ||
            msg is WorkerResponse_RenderedDMABuf) {
          frames++;
        }
      });
      addTearDown(sub.cancel);

      await settleFrb(tester,
          minRounds: 10,
          maxRounds: coldWorkerRounds,
          until: () => p.uiState.frameArrived.value > 0);
      final settled = frames;

      await settleFrb(tester, minRounds: 20, maxRounds: 20);
      expect(frames, settled,
          reason: 'nothing moved, so nothing should have been rendered');
    });

    testWidgets('an edit with the playhead still redraws the picture',
        (tester) async {
      final p = withLayer();
      await mount(tester, p);
      await settleFrb(tester,
          minRounds: 10,
          maxRounds: coldWorkerRounds,
          until: () => p.uiState.frameArrived.value > 0);
      final before = p.uiState.frameArrived.value;
      final playhead = p.uiState.playheadFrame.value;

      p.layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: const BridgeScalar.static_(25),
      );
      await settleFrb(tester,
          minRounds: 8, until: () => p.uiState.frameArrived.value > before);

      expect(p.uiState.frameArrived.value, greaterThan(before),
          reason: 'the edit asked for the picture again');
      expect(p.uiState.playheadFrame.value, playhead,
          reason: 'and did it without moving the playhead to force it');
    }, skip: zeroCopyViewerUnavailable);

    /// Pressing play with the playhead already at the end used to do nothing at
    /// all: the clock read past the end on its first tick, so it stopped again
    /// immediately, and every-frame's pump had no frame left to ask for. The
    /// rewind is the engine's now — it is the half that knows where the end is.
    testWidgets('play from the end starts from the beginning', (tester) async {
      final p = withLayer();
      await mount(tester, p);
      final last = p.comp.durationFrames() - 1;
      p.uiState.playheadFrame.value = last;
      await tester.pump();

      p.uiState.togglePlay();
      await tester.pump();
      await settleFrb(tester,
          minRounds: 6,
          maxRounds: coldWorkerRounds,
          until: () => p.uiState.playheadFrame.value < last);

      expect(p.uiState.playheadFrame.value, lessThan(100),
          reason: 'it rewound rather than sitting at the end doing nothing');
    }, skip: zeroCopyViewerUnavailable);

    /// **LAST in this file**: `openProject` clears the engine's project
    /// registry, so every reference an earlier test holds dies here.
    ///
    /// The missing-file badge probes each footage layer over the bridge, one
    /// round trip each, and those answers can still be in flight when another
    /// document replaces the one they were asked about — which is exactly what
    /// opening a project does. Unguarded, the probe threw `InvalidProject` into
    /// nobody's hands and the console filled with an unhandled exception.
    testWidgets('a footage probe survives the document being replaced',
        (tester) async {
      final dir = Directory.systemTemp.createTempSync('lumit-viewer-swap');
      final other = '${dir.path}/other.lum';

      final p = withLayer();
      // Enough layers that the probe loop — one bridge round trip per layer,
      // in order — is still working through them when the open lands.
      for (var i = 0; i < 30; i++) {
        final gone =
            p.state.project!.importFootage(path: 'C:/nowhere/gone$i.mp4');
        p.comp.addFootageLayer(footage: gone);
      }
      p.state.project!.save(path: other);
      await settleFrb(tester, until: () => File(other).existsSync());

      await mount(tester, p);
      final adopted = p.state.project;
      p.state.openProject(other);
      await settleFrb(tester,
          until: () => !identical(p.state.project, adopted));

      expect(tester.takeException(), isNull);
    });

    testWidgets('a clip playing in the source view goes where it is sent',
        (tester) async {
      final p = freshProject();
      final view =
          ViewerSurface(id: 'source', engineId: 9, mode: ViewMode.footage);
      await tester.pumpWidget(hostPanel(
        child: SourceBar(
          view: view,
          facts: BridgeMediaInfo(
            width: 64,
            height: 36,
            fpsNum: 25,
            fpsDen: 1,
            duration: const BridgeRational(num: 40, den: 1),
            channels: 0,
            sampleRate: 0,
            audioStreams: 0,
            isStill: false,
            startFrame: 0,
            startDropFrame: false,
          ),
        ),
        state: p.state,
        uiState: p.uiState,
        size: const Size(900, 60),
      ));
      await tester.tap(find.byKey(const ValueKey('source-play')));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(view.sourceFrame, 25);

      p.uiState.seekFootageView(view, 500);
      await tester.pump(const Duration(milliseconds: 40));
      await tester.pump(const Duration(milliseconds: 40));
      expect(view.sourceFrame, 500);
      expect(p.uiState.sourcePlaying.value, isFalse);
    });
  }, skip: !engineAvailable);
}
