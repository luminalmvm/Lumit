import 'package:flutter/gestures.dart' show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/motion_keys.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel, PanelPane;
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/tools.dart';

import 'frb_test_support.dart';

const _linear = BridgeSideInterp.linear();

class _Rig {
  _Rig(this.tester, this.p, this.comp, this.layer);

  final WidgetTester tester;
  final dynamic p;
  final CompositionReference comp;
  final LayerReference layer;

  static Future<_Rig> open(WidgetTester tester,
      {bool deep = true,
      bool slow = false,
      BridgeSideInterp side = _linear}) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    final layer = comp.addSolidLayer();
    BridgeScalar keyed(List<double> values) => BridgeScalar.keyframed([
          for (var i = 0; i < values.length; i++)
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: const [0, 20, 60, 90][i]),
                value: values[i],
                interpIn: side,
                interpOut: side),
        ]);
    layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: deep);
    layer.setTransforms(props: const [
      BridgeTransformProp.positionX,
      BridgeTransformProp.positionY,
      BridgeTransformProp.scaleX,
      BridgeTransformProp.scaleY,
    ], values: [
      keyed([300, 700, 1300, 1700]),
      keyed([800, 250, 250, 800]),
      const BridgeScalar.static_(4),
      const BridgeScalar.static_(4),
    ]);
    if (slow) {
      final group = comp.createLayerGroup(name: 'Slow');
      comp.moveGroupEntries(
          entries: [layer.internallayerId],
          target: group,
          drop: BridgeGroupDrop.inside);
      comp.setGroupRetime(
          group: group,
          enabled: true,
          value: BridgeScalar.keyframed([
            for (final (at, value) in [(0, 0.0), (4, 2.0)])
              BridgeKeyframe(
                  time: BridgeRational(num: at, den: 1),
                  value: value,
                  interpIn: _linear,
                  interpOut: _linear),
          ]));
      clearGroupClocks();
      addTearDown(clearGroupClocks);
    }
    p.uiState.setSelection([layer]);
    p.uiState.selectedProperties.value = [
      '${layer.internallayerId}/transform'
    ];
    p.uiState.model.refresh();
    await tester.pumpWidget(hostPanel(
      child: const ViewerPanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(900, 640),
    ));
    p.uiState.activePane.value = Panel.viewer.pane();
    await tester.pump();
    return _Rig(tester, p, comp, layer);
  }

  final gizmo = find.byType(ViewerGizmoLayer);

  dynamic painter() => tester
      .widget<CustomPaint>(find.byKey(const ValueKey('viewer-gizmo')))
      .painter;
  LayerBox box() => (painter().motionPaths as List<LayerBox>).single;
  Handles3d handles() => (painter().handles3d as List<Handles3d>).single;
  Offset keyAt(int i) => motionKeyScreen(box(), box().motionPath!.keys[i]);
  Offset lineAt(int frame) {
    final path = box().motionPath!;
    final (x, y, z) = sampleOf(path, frame - path.firstFrame);
    return compToScreen(box(), x, y, box().map.projected ? z : null);
  }

  static List<double> values(BridgeScalar s) =>
      [for (final key in keysOf(s)) key.value];
  List<double> xs() => values(layer.getTransform().positionX);
  List<double> ys() => values(layer.getTransform().positionY);
  List<double> rolls() => values(layer.getTransform().rotationX);
  List<int> frames() => [
        for (final key in keysOf(layer.getTransform().positionX))
          (rationalSeconds(key.time) * 60).round(),
      ];

  Future<void> tap(Offset at, {int buttons = 1}) async {
    await tester.tapAt(tester.getTopLeft(gizmo) + at,
        kind: PointerDeviceKind.mouse, buttons: buttons);
    await tester.pumpAndSettle(const Duration(milliseconds: 400));
  }

  Future<void> drag(Offset from, Offset by) async {
    final hand = await tester.startGesture(tester.getTopLeft(gizmo) + from,
        kind: PointerDeviceKind.mouse);
    for (var i = 0; i < 4; i++) {
      await hand.moveBy(by / 4);
      await tester.pump();
    }
    await hand.up();
    await tester.pumpAndSettle();
  }

  Future<void> roll() async {
    final aim = handles().gizmo.centre - const Offset(0, 40);
    final grip = handles().ring!.rings[0].first.reduce(
        (a, b) => (a - aim).distance < (b - aim).distance ? a : b);
    await drag(grip, const Offset(0, 40));
  }

  Future<void> choose(int key, String row) async {
    await tap(keyAt(key), buttons: kSecondaryButton);
    await tester.tap(find.byKey(ValueKey(row)));
    await tester.pumpAndSettle();
  }
}

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a key on the path moves, rolls and is added on the picture',
      (tester) async {
    final r = await _Rig.open(tester);
    r.layer.setCurvedPath(curved: true);
    r.p.uiState.model.refresh();
    await tester.pump();

    expect(r.handles().key, isNull);
    await r.tap(r.keyAt(1));
    expect(r.handles().key, 1);
    expect((r.handles().gizmo.centre - r.keyAt(1)).distance, lessThan(1e-6));

    await r.drag(r.handles().gizmo.tips[0]! - const Offset(6, 0),
        const Offset(40, 25));
    expect(r.xs()[1], greaterThan(740));
    expect([r.xs()[0], r.xs()[2], r.xs()[3]], [300, 1300, 1700]);
    expect(r.ys(), [800, 250, 250, 800]);
    r.p.state.undo();
    await tester.pump();
    expect(r.xs(), [300, 700, 1300, 1700]);

    final aim = r.handles().gizmo.centre - const Offset(0, 40);
    final grip = r.handles().ring!.rings[0].first.reduce(
        (a, b) => (a - aim).distance < (b - aim).distance ? a : b);
    await r.drag(grip, const Offset(0, 40));
    expect(r.rolls(), hasLength(4));
    expect(r.rolls()[1].abs(), greaterThan(20));
    expect([r.rolls()[0], r.rolls()[2], r.rolls()[3]], [0, 0, 0]);
    await r.tap(r.keyAt(1), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-reset')));
    await tester.pumpAndSettle();
    expect(r.rolls(), [0, 0, 0, 0]);

    await r.tap((r.keyAt(1) + r.keyAt(2)) / 2 - const Offset(0, 2) +
        Offset(0, _onLine(r.box(), (r.keyAt(1) + r.keyAt(2)) / 2)));
    expect(r.xs(), hasLength(5));
    expect(r.handles().key, 2);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.pump();
    final nudged = r.xs()[2];
    r.p.state.undo();
    await tester.pump();
    expect(nudged - r.xs()[2], closeTo(1, 1e-6));
    r.p.state.undo();
    await tester.pump();
    expect(r.xs(), hasLength(4));

    await r.tap(r.keyAt(0), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-join')));
    await tester.pumpAndSettle();
    expect((r.xs().length, r.xs().last, r.ys().last), (5, 300, 800));
    await r.drag(r.keyAt(0), const Offset(30, -20));
    expect(r.xs().first, greaterThan(310));
    expect((r.xs().last, r.ys().last), (r.xs().first, r.ys().first));
    await r.tap(r.keyAt(0), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-join')));
    await tester.pumpAndSettle();
    expect(r.xs(), hasLength(4));
  });

  testWidgets('a picked key\'s arrows lean as the layer does at that key',
      (tester) async {
    final r = await _Rig.open(tester);
    r.layer.setTransforms(props: const [
      BridgeTransformProp.rotation
    ], values: [
      BridgeScalar.keyframed([
        for (final (frame, value) in [(0, 0.0), (90, 90.0)])
          BridgeKeyframe(
              time: r.comp.timeOfFrame(frame: frame),
              value: value,
              interpIn: _linear,
              interpOut: _linear),
      ])
    ]);
    r.p.uiState.model.refresh();
    await tester.pumpAndSettle();
    Future<List<Offset?>> arrowsAt(int frame) async {
      r.p.uiState.playheadFrame.value = frame;
      await tester.pumpAndSettle();
      return r.handles().gizmo.tips;
    }

    await r.tap(r.keyAt(3));
    final there = await arrowsAt(90);
    expect(await arrowsAt(0), there);
    await r.tap(r.keyAt(0));
    expect(r.handles().gizmo.tips, isNot(there));
  });

  testWidgets('in a slowed group, frames are the layer\'s own', (tester) async {
    final r = await _Rig.open(tester, deep: false, slow: true);
    await r.tap(r.lineAt(40));
    expect(r.frames(), [0, 20, 40, 60, 90]);
    r.p.state.undo();
    await tester.pumpAndSettle();
    await r.choose(0, 'viewer-key-join');
    expect(r.frames(), hasLength(5));
    expect((r.frames().first, r.frames().last), (0, 90));
  });

  testWidgets('a press on a tangent handle adds no key', (tester) async {
    final r = await _Rig.open(tester,
        deep: false,
        side: const BridgeSideInterp.bezier(
            BridgeBezierSide(speed: 0, influence: 1 / 3)));
    for (var i = 0; i < 4; i++) {
      for (final side in HandleSide.values) {
        if (motionHandleScreen(r.box(), i, side) case final at?) {
          await r.tap(at);
        }
      }
    }
    expect(r.frames(), [0, 20, 60, 90]);
  });

  testWidgets('Delete takes the picked key, its roll with it', (tester) async {
    final r = await _Rig.open(tester);
    await r.tap(r.keyAt(1));
    await r.roll();
    expect(r.rolls()[1].abs(), greaterThan(20));
    expect(r.p.uiState.deleteClaim?.call(), isTrue);
    await tester.pumpAndSettle();
    expect(r.frames(), [0, 60, 90]);
    expect(r.rolls(), [0, 0, 0]);

    bool picked() => r.painter().keyInHand != null;
    await r.tap(r.keyAt(1));
    expect(picked(), isTrue);
    await r.drag(const Offset(30, 30), const Offset(9, 9));
    r.p.uiState.setSelection([r.layer]);
    await tester.pumpAndSettle();
    expect(picked(), isFalse);
    await r.tap(r.keyAt(1));
    r.p.uiState.clearSelection();
    await tester.pumpAndSettle();
    r.p.uiState.setSelection([r.layer]);
    await tester.pumpAndSettle();
    expect(picked(), isFalse);
    await r.tap(r.keyAt(1));
    r.p.uiState.tools.select(ToolMode.hand);
    await tester.pumpAndSettle();
    expect(picked(), isFalse);
    r.p.uiState.tools.select(ToolMode.select);
    await tester.pumpAndSettle();
    await r.tap(r.keyAt(1));
    expect(picked(), isTrue);
    r.p.uiState.setSelection([r.layer, r.comp.addSolidLayer()]);
    r.p.uiState.model.refresh();
    await tester.pumpAndSettle();
    expect(picked(), isFalse);
  });

  testWidgets('a key keeps its pick on a layer shown through its row',
      (tester) async {
    final r = await _Rig.open(tester, deep: false);
    final ui = r.p.uiState;
    final row = ui.selectedProperties.value;
    ui.setSelection([r.comp.addSolidLayer()]);
    ui.selectedProperties.value = row;
    ui.model.refresh();
    await tester.pumpAndSettle();
    await r.tap(r.keyAt(1));
    expect(r.painter().keyInHand?.index, 1);
    expect(ui.deleteClaim?.call(), isTrue);
    await tester.pumpAndSettle();
    expect(r.frames(), [0, 60, 90]);

    await r.tap(r.keyAt(1));
    await r.choose(0, 'viewer-key-join');
    expect(r.painter().keyInHand, isNull);
    r.p.state.undo();

    ui.clearSelection();
    ui.selectedProperties.value = row;
    r.layer.setTransforms(props: const [
      BridgeTransformProp.scaleX,
      BridgeTransformProp.scaleY,
    ], values: const [
      BridgeScalar.static_(20),
      BridgeScalar.static_(20),
    ]);
    ui.model.refresh();
    await tester.pumpAndSettle();
    final at = r.lineAt(4);
    expect(r.box().contains(at), isTrue);
    await r.tap(at);
    expect(r.frames(), [0, 60, 90]);
  });

  testWidgets('no key is offered with another tool or on another layer',
      (tester) async {
    final r = await _Rig.open(tester, deep: false);
    final at = tester.getTopLeft(r.gizmo) + r.lineAt(40);
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: at + const Offset(1, 40));
    await mouse.moveTo(at);
    await tester.pump();
    expect(r.painter().addsAt, isNotNull);
    await mouse.down(at);
    await mouse.up();
    await tester.pumpAndSettle(const Duration(milliseconds: 400));
    expect((r.frames().length, r.painter().addsAt), (5, null));
    r.p.state.undo();
    await tester.pumpAndSettle();
    await mouse.moveTo(at + const Offset(1, 40));
    await mouse.moveTo(at);
    await tester.pump();
    expect(r.painter().addsAt, isNotNull);
    r.p.uiState.tools.select(ToolMode.hand);
    await tester.pumpAndSettle();
    expect(r.painter().addsAt, isNull);
    r.p.uiState.tools.select(ToolMode.select);
    r.p.uiState.setSelection([r.layer, r.comp.addSolidLayer()]);
    r.p.uiState.model.refresh();
    await tester.pumpAndSettle();
    await r.tap(r.lineAt(40));
    expect(r.frames(), [0, 20, 60, 90]);
  });
}

double _onLine(LayerBox box, Offset near) {
  final line = motionPathRuns(box).expand((run) => run);
  return line
          .reduce((a, b) =>
              (a.dx - near.dx).abs() < (b.dx - near.dx).abs() ? a : b)
          .dy -
      near.dy +
      2;
}
