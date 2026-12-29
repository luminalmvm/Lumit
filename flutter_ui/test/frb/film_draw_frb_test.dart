import 'package:flutter/gestures.dart' show PointerDeviceKind;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/graph_maths.dart';
import 'package:lumit_flutter/panels/motion_keys.dart';
import 'package:lumit_flutter/panels/viewer_gizmo.dart';
import 'package:lumit_flutter/panels/viewer_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/film_path.dart';
import 'package:lumit_flutter/state/dock.dart' show Panel, PanelPane;
import 'package:lumit_flutter/state/film_draw.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets('a drawn path is one step, and leaving it changes nothing',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer()..addEffect(name: 'film_strip');
    p.uiState.setSelectedComp(comp);
    p.uiState.setSelection([layer]);
    final strip = layer.getInfo().effects.single.id;

    int keys() => keysOf(layer.getTransform().positionX).length;
    bool deep() => layer.getInfo().switches.threeD;
    bool follows() => filmFollows(layer.getInfo().effects.single);
    FilmDraw draw() => p.uiState.filmDraw.value!;

    FilmDraw.start(p.state, p.uiState, layer, strip);
    expect((follows(), deep(), keys()), (true, true, 0));
    draw().add((100, 200, 0));
    expect((keys(), draw().canFinish), (0, false));
    draw().add((900, 300, 50));
    draw().add((1500, 800, -200));
    expect((keys(), draw().canClose), (3, true));
    draw().back();
    expect(keys(), 2);
    draw().back();
    expect((follows(), keys(), draw().points.length), (true, 0, 1));
    draw().add((900, 300, 50));
    draw().add((1500, 800, -200));
    draw().close();
    expect(p.uiState.filmDraw.value, isNull);
    expect((keys(), p.uiState.penKeys.isEmpty), (4, true));

    p.state.undo();
    expect((follows(), deep(), keys()), (false, false, 0));

    FilmDraw.start(p.state, p.uiState, layer, strip);
    draw().add((100, 200, 0));
    draw().add((900, 300, 50));
    draw().abandon();
    expect((follows(), deep(), keys()), (false, false, 0));

    FilmDraw.start(p.state, p.uiState, layer, strip);
    draw().add((100, 200, 0));
    draw().add((900, 300, 50));
    p.state.undo();
    expect((draw().points.length, follows(), keys()), (1, true, 0));
    p.state.undo();
    p.state.undo();
    expect(p.uiState.filmDraw.value, isNull);
    expect((follows(), deep(), keys()), (false, false, 0));
  });

  testWidgets('a film keeps its path in view, and its ring lies across it',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer()..addEffect(name: 'film_strip');
    p.uiState.setSelectedComp(comp);
    final strip = layer.getInfo().effects.single.id;
    layer.layFilm(strip: strip, path: BridgeNewPath.wave);
    p.uiState.setSelection([layer]);
    p.uiState.model.refresh();
    p.uiState.setEffectSelection(layer, [strip]);
    await tester.pumpWidget(hostPanel(
      child: const ViewerPanelFrb(),
      state: p.state,
      uiState: p.uiState,
      size: const Size(900, 640),
    ));
    p.uiState.activePane.value = Panel.viewer.pane();
    await tester.pumpAndSettle();

    final gizmo = find.byType(ViewerGizmoLayer);
    dynamic painter() => tester
        .widget<CustomPaint>(find.byKey(const ValueKey('viewer-gizmo')))
        .painter;
    LayerBox box() => (painter().motionPaths as List<LayerBox>).single;
    int keys() => keysOf(layer.getTransform().positionX).length;
    Future<void> tap(Offset at) async {
      await tester.tapAt(tester.getTopLeft(gizmo) + at,
          kind: PointerDeviceKind.mouse);
      await tester.pumpAndSettle(const Duration(milliseconds: 400));
    }

    final path = box().motionPath!;
    await tap(motionKeyScreen(box(), path.keys[3]));
    final set = (painter().handles3d as List<Handles3d>).single;
    expect(set.key, 3);
    final (x, y, z) = headingAt(path, path.keys[3].frame)!;
    final (a, b, c) = set.ring!.turns[0];
    final long = Offset(Offset(x, y).distance, z).distance;
    expect((a * x + b * y + c * z) / long, closeTo(1, 1e-6));

    final before = keys();
    final between = (path.keys[4].frame + path.keys[5].frame) ~/ 2;
    final (u, v, w) = sampleOf(path, between - path.firstFrame);
    final on = compToScreen(box(), u, v, w);
    expect(box().contains(on), isTrue);
    await tap(on);
    expect(keys(), before + 1);
  });
}
