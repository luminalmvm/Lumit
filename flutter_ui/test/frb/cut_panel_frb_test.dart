import 'dart:convert';
import 'dart:io';
import 'dart:ui' show PointerDeviceKind;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart' show LumitState;
import 'package:lumit_flutter/panels/cut_pan_crop.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart' show cutOpacityY;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart';
import 'package:lumit_flutter/state/file_dialogs.dart' show footageIn;
import 'package:lumit_flutter/state/ui_state.dart';
import 'package:lumit_flutter/state/viewer_views.dart';
import 'package:uuid/uuid.dart';

import 'package:lumit_flutter/widgets/controls.dart';

import 'frb_test_support.dart';

const _still =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

typedef _Cut = ({
  LumitState state,
  LumitUiState uiState,
  CompositionReference comp,
  CompositionReference shot,
});

void main() {
  setUpAll(initEngineForTests);

  CompositionReference compAt(LumitState state, String name, int fps) {
    final comp = state.project!.newComposition(name: name);
    final was = comp.getSettings();
    comp.setSettings(
        settings: BridgeCompSettings(
            name: was.name,
            width: was.width,
            height: was.height,
            fpsNum: fps,
            fpsDen: 1,
            duration: const BridgeRational(num: 10, den: 1),
            background: was.background,
            shutterAngle: was.shutterAngle,
            motionBlurSamples: was.motionBlurSamples,
            motionBlurLimit: was.motionBlurLimit));
    return comp;
  }

  _Cut withComp() {
    final p = freshProject();
    final shot = compAt(p.state, 'Shot', 60);
    final comp = compAt(p.state, 'Edit', 24);
    p.uiState
      ..setSelectedComp(comp)
      ..activePane.value = Panel.cutTimeline.pane();
    return (state: p.state, uiState: p.uiState, comp: comp, shot: shot);
  }

  Future<void> mount(WidgetTester tester, _Cut p, {Widget? beside}) async {
    p.uiState.model.refresh();
    tester.view.physicalSize = const Size(1400, 500);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      size: const Size(1400, 500),
      child: Column(children: [
        if (beside != null) beside,
        const Expanded(child: CutTimelinePanelFrb()),
      ]),
    ));
    await tester.pump();
    await tester.pump();
  }

  Finder laneOf(LayerReference layer) => find.byWidgetPredicate((w) =>
      w is CustomPaint &&
      w.painter is CutTrackPainter &&
      (w.painter! as CutTrackPainter).track.entry.layer.internallayerId ==
          layer.internallayerId);

  CutTrackPainter painterOf(WidgetTester tester, LayerReference layer) =>
      tester.widget<CustomPaint>(laneOf(layer)).painter! as CutTrackPainter;

  Offset clipAt(WidgetTester tester, LayerReference layer, int frame) =>
      tester.getCenter(laneOf(layer)).translate(0, 8).withX(
          tester.getTopLeft(laneOf(layer)).dx +
              painterOf(tester, layer).axis.xOf(frame.toDouble()));

  group('Cut (frb)', () {
    testWidgets('Shift and a click let go of a clip and what goes with it',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      final other = p.comp.addSequenceLayer();
      for (final row in [layer, other]) {
        p.comp.cutPlaceComp(target: row, comp: p.shot, atFrame: 0);
      }
      final group = UuidValue.fromString(const Uuid().v4());
      for (final row in [layer, other]) {
        row.setClipGroup(clip: row.getClips().single.id, group: group);
      }
      await mount(tester, p);

      await tester.tapAt(clipAt(tester, layer, 120));
      await tester.pump(const Duration(seconds: 1));
      expect(painterOf(tester, layer).selected, hasLength(2));

      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(clipAt(tester, layer, 120));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump(const Duration(seconds: 1));
      expect(painterOf(tester, layer).selected, isEmpty);
    });

    testWidgets('Pan/Crop keeps a mirrored clip mirrored', (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      p.comp.cutPlaceComp(target: layer, comp: p.shot, atFrame: 0);
      final id = layer.getClips().single.id;
      layer.addClipEffect(clip: id, name: 'transform');
      BridgeEffectInstance transform() => layer
          .getClipEffects(clip: id, onCompClock: true)
          .firstWhere((e) => e.name() == 'transform');
      final mirrored = layer.getClipEffects(clip: id, onCompClock: true);
      mirrored.firstWhere((e) => e.name() == 'transform').setValue(
          id: 'scale_x',
          value: const BridgeEffectValue.float(BridgeScalar.static_(-100)));
      layer.setEffects(effects: mirrored);
      late BuildContext context;
      await mount(tester, p, beside: Builder(builder: (c) {
        context = c;
        return const SizedBox.shrink();
      }));
      tester.view.physicalSize = const Size(1400, 1200);
      await tester.runAsync(() async {
        showCutPanCrop(context,
            comp: p.comp,
            layer: layer,
            clip: layer.getClips().single,
            onChanged: () {});
        await Future<void>.delayed(const Duration(milliseconds: 300));
      });
      await tester.pumpAndSettle();
      final width = tester
          .widgetList<DragValueField>(find.byType(DragValueField))
          .firstWhere((f) => f.value == p.shot.getSize().width);
      width.onChanged(width.value / 2);
      double scale(String row) =>
          ((transform().getValue(id: row) as BridgeEffectValue_Float).field0
                  as BridgeScalar_Static)
              .field0;
      expect((scale('scale_x'), scale('scale_y')), (-200, 200));
    });

    testWidgets('a Level drag keys the playhead, and Escape puts it back',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      p.comp.cutPlaceComp(target: layer, comp: p.shot, atFrame: 0);
      BridgeScalar level() => layer.getInfo().transform.opacity;
      layer.setTransform(
          prop: BridgeTransformProp.opacity,
          value: const BridgeScalar.keyframed([
            BridgeKeyframe(
                time: BridgeRational(num: 0, den: 1),
                value: 80,
                interpIn: BridgeSideInterp.linear(),
                interpOut: BridgeSideInterp.linear()),
          ]));
      await mount(tester, p);
      final bar = find.byKey(
          ValueKey<String>('ctl-mix-level-${layer.internallayerId}'));
      Future<TestGesture> drag() async {
        final g = await tester.startGesture(tester.getCenter(bar),
            kind: PointerDeviceKind.mouse);
        await g.moveBy(const Offset(-20, 0));
        await g.moveBy(const Offset(-20, 0));
        await tester.pump();
        return g;
      }

      final was = level();
      final given = await drag();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await given.up();
      await tester.pump(const Duration(seconds: 1));
      expect(level(), was);

      p.uiState.playheadFrame.value = 48;
      await (await drag()).up();
      await tester.pump(const Duration(seconds: 1));
      final keys = (level() as BridgeScalar_Keyframed).field0;
      expect([for (final k in keys) k.time.num / k.time.den], [0, 2]);
      expect(keys.first.value, 80);
    });

    testWidgets('the clock reads from the start timecode', (tester) async {
      final p = withComp();
      p.comp.setStartTimecode(start: const BridgeRational(num: 3600, den: 1));
      await mount(tester, p);
      expect(
          find.descendant(
              of: find.byKey(const ValueKey('ctl-timecode')),
              matching: find.textContaining('01:00:00')),
          findsOneWidget);
    });

    testWidgets('one undo takes the default transition off every track',
        (tester) async {
      final p = withComp();
      final rows = [p.comp.addSequenceLayer(), p.comp.addSequenceLayer()];
      for (final row in rows) {
        p.comp.cutPlaceComp(target: row, comp: p.shot, atFrame: 0);
      }
      await mount(tester, p);
      List<String> made() => [
            for (final row in rows)
              for (final clip in row.getClips())
                '${clip.fadeIn.seconds} ${clip.fadeOut.seconds}',
          ];
      final before = made();

      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump(const Duration(seconds: 1));
      final after = made();
      expect(after.first, isNot(before.first));
      expect(after.last, isNot(before.last));

      p.state.project!.undo();
      expect(made(), before);
    });

    testWidgets('a composition at another rate is held at its real length',
        (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      p.comp.cutPlaceComp(target: layer, comp: p.shot, atFrame: 100);
      await mount(tester, p,
          beside: Draggable<CompDragData>(
            data: CompDragData(p.shot, 'Shot'),
            hitTestBehavior: HitTestBehavior.opaque,
            feedback: const SizedBox(width: 1, height: 1),
            child: const SizedBox(
                key: ValueKey('held'), width: 40, height: 40),
          ));

      final gesture = await tester
          .startGesture(tester.getCenter(find.byKey(const ValueKey('held'))));
      await gesture.moveBy(const Offset(0, 40));
      await tester.pump();
      await gesture.moveTo(clipAt(tester, layer, 10));
      await tester.pump();
      await gesture.moveBy(const Offset(1, 0));
      await tester.pump();

      expect(tester.getSize(find.byKey(const ValueKey('ctl-landing'))).width,
          closeTo(240 * painterOf(tester, layer).axis.perFrame, 0.5));
      await gesture.up();
      await tester.pump(const Duration(seconds: 1));
    });

    testWidgets('every picked composition lands, end to end', (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      final other = compAt(p.state, 'Other', 24);
      p.comp.cutPlaceComp(target: layer, comp: p.shot, atFrame: 700);
      await mount(tester, p,
          beside: Draggable<CompDragData>(
            data: CompDragData(p.shot, '2 items', items: [
              ItemReference.composition(p.shot),
              ItemReference.composition(other),
            ]),
            hitTestBehavior: HitTestBehavior.opaque,
            feedback: const SizedBox(width: 1, height: 1),
            child: const SizedBox(
                key: ValueKey('held'), width: 40, height: 40),
          ));

      final gesture = await tester
          .startGesture(tester.getCenter(find.byKey(const ValueKey('held'))));
      await gesture.moveBy(const Offset(0, 40));
      await tester.pump();
      await gesture.moveTo(clipAt(tester, layer, 20));
      await tester.pump();
      await gesture.up();
      await tester.pump(const Duration(seconds: 1));

      final clips = layer.getClips();
      expect(clips, hasLength(3));
      expect([for (final c in clips) c.endFrame - c.startFrame],
          [240, 240, 240]);
      expect(clips[1].startFrame, clips[0].endFrame);
      p.state.project!.undo();
      expect(layer.getClips(), hasLength(1));
    });

    testWidgets('sources land one after another past the end, marks clear',
        (tester) async {
      final p = withComp();
      final folder = Directory.systemTemp.createTempSync('lumit-run').path;
      final frames = [
        for (var i = 1; i <= 3; i++)
          (File('$folder/shot.000$i.png')..writeAsBytesSync(base64Decode(_still)))
              .path,
      ];
      await tester.runAsync(() => p.state.importFootagePaths([frames.first]));
      final run = footageIn(p.state.project!.getItems()).single;
      await mount(tester, p);
      final ui = p.uiState..openFootageView(run);
      final view = ui.views.views.firstWhere((v) => v.itemId != null);
      ui.views.views.add(ViewerSurface(id: 'comp', engineId: 9));
      await settleFrb(tester, until: () => ui.itemFacts(run) != null);

      view.sourceFrame = 1;
      ui.markSource(view, markIn: true);
      expect(run.trim().trimIn, isNotNull);
      ui.clearSourceMarks(view);
      expect(run.trim().trimIn, isNull);

      ui.playheadFrame.value = 239;
      ui.placeSource(view, insert: false);
      final first = p.comp.getLayers().expand((l) => l.getClips()).single;
      expect(ui.playheadFrame.value, first.endFrame);

      ui.clearSourceView(view);
      expect(ui.views.active?.id, isNot(view.id));
    });

    testWidgets('Shift on a level line adds to the selection', (tester) async {
      final p = withComp();
      final layer = p.comp.addSequenceLayer();
      for (final at in [0, 240]) {
        p.comp.cutPlaceComp(target: layer, comp: p.shot, atFrame: at);
      }
      await mount(tester, p);
      await tester.tapAt(clipAt(tester, layer, 60));
      await tester.pump(const Duration(seconds: 1));
      final lane = tester.getRect(laneOf(layer));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(Offset(clipAt(tester, layer, 400).dx,
          lane.top + cutOpacityY(1, lane.height)));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump(const Duration(seconds: 1));
      expect(painterOf(tester, layer).selected, hasLength(2));
    });
  }, skip: !engineAvailable);
}

extension on Offset {
  Offset withX(double x) => Offset(x, dy);
}
