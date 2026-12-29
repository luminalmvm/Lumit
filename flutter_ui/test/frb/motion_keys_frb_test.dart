import 'package:flutter/gestures.dart' show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel, PanelPane;

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a key on the path moves, rolls and is added on the picture',
      (tester) async {
    const linear = BridgeSideInterp.linear();
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    final layer = comp.addSolidLayer();
    BridgeScalar keyed(List<double> values) => BridgeScalar.keyframed([
          for (var i = 0; i < values.length; i++)
            BridgeKeyframe(
                time: comp.timeOfFrame(frame: const [0, 20, 60, 90][i]),
                value: values[i],
                interpIn: linear,
                interpOut: linear),
        ]);
    layer.setSwitch(switch_: BridgeLayerSwitch.threeD, on_: true);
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
    layer.setCurvedPath(curved: true);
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

    final gizmo = find.byType(ViewerGizmoLayer);
    dynamic painter() => tester
        .widget<CustomPaint>(find.byKey(const ValueKey('viewer-gizmo')))
        .painter;
    LayerBox box() => (painter().motionPaths as List<LayerBox>).single;
    Handles3d handles() => (painter().handles3d as List<Handles3d>).single;
    Offset keyAt(int i) => motionKeyScreen(box(), box().motionPath!.keys[i]);
    List<double> values(BridgeScalar s) =>
        [for (final key in keysOf(s)) key.value];
    List<double> xs() => values(layer.getTransform().positionX);
    List<double> ys() => values(layer.getTransform().positionY);
    List<double> rolls() => values(layer.getTransform().rotationX);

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

    expect(handles().key, isNull);
    await tap(keyAt(1));
    expect(handles().key, 1);
    expect((handles().gizmo.centre - keyAt(1)).distance, lessThan(1e-6));

    await drag(handles().gizmo.tips[0]! - const Offset(6, 0),
        const Offset(40, 25));
    expect(xs()[1], greaterThan(740));
    expect([xs()[0], xs()[2], xs()[3]], [300, 1300, 1700]);
    expect(ys(), [800, 250, 250, 800]);
    p.state.undo();
    await tester.pump();
    expect(xs(), [300, 700, 1300, 1700]);

    final aim = handles().gizmo.centre - const Offset(0, 40);
    final grip = handles().ring!.rings[0].first.reduce(
        (a, b) => (a - aim).distance < (b - aim).distance ? a : b);
    await drag(grip, const Offset(0, 40));
    expect(rolls(), hasLength(4));
    expect(rolls()[1].abs(), greaterThan(20));
    expect([rolls()[0], rolls()[2], rolls()[3]], [0, 0, 0]);
    await tap(keyAt(1), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-reset')));
    await tester.pumpAndSettle();
    expect(rolls(), [0, 0, 0, 0]);

    await tap((keyAt(1) + keyAt(2)) / 2 - const Offset(0, 2) +
        Offset(0, _onLine(box(), (keyAt(1) + keyAt(2)) / 2)));
    expect(xs(), hasLength(5));
    expect(handles().key, 2);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.pump();
    final nudged = xs()[2];
    p.state.undo();
    await tester.pump();
    expect(nudged - xs()[2], closeTo(1, 1e-6));
    p.state.undo();
    await tester.pump();
    expect(xs(), hasLength(4));

    await tap(keyAt(0), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-join')));
    await tester.pumpAndSettle();
    expect((xs().length, xs().last, ys().last), (5, 300, 800));
    await drag(keyAt(0), const Offset(30, -20));
    expect(xs().first, greaterThan(310));
    expect((xs().last, ys().last), (xs().first, ys().first));
    await tap(keyAt(0), buttons: kSecondaryButton);
    await tester.tap(find.byKey(const ValueKey('viewer-key-join')));
    await tester.pumpAndSettle();
    expect(xs(), hasLength(4));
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
