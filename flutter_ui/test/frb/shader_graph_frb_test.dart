// Entering a Custom shader's inner graph (custom-shader.md §4.2, §8
// item 28): double-click the box, the Graph panel shows the inside with a
// breadcrumb back; Escape returns; the view you left is the view you return
// to, held in the session and never in the document.

import 'dart:convert';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  group('Shader graph (frb)', () {
    ({LumitState state, LumitUiState uiState, LayerReference layer})
        withShader() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer();
      final layer = comp.getLayers().single;
      layer.addEffect(name: 'custom_shader');
      p.uiState.selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    Future<void> mount(WidgetTester tester, dynamic p) async {
      const size = Size(900, 600);
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1.0;
      addTearDown(tester.view.reset);
      await tester.pumpWidget(hostPanel(
        child: const GraphPanelFrb(),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
        size: size,
      ));
      await tester.pump();
    }

    String effectKey(LayerReference layer) => graphNodeKey(layer
        .getGraph()
        .nodes
        .firstWhere((n) => n.matchName == 'custom_shader')
        .node);

    Future<void> enter(WidgetTester tester, LayerReference layer) async {
      // On the first socket row, clear of the picture under the rows, which
      // opens on one click.
      final box = tester.getTopLeft(
              find.byKey(ValueKey<String>('graph-node-${effectKey(layer)}'))) +
          const Offset(75, 30);
      await tester.tapAt(box);
      await tester.pump(kDoubleTapMinTime);
      await tester.tapAt(box);
      await tester.pump();
    }

    testWidgets('entering a shader shows a breadcrumb and escape returns',
        (tester) async {
      final p = withShader();
      await mount(tester, p);

      await enter(tester, p.layer);
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsOneWidget,
          reason: 'double-clicking the box opens the inside');
      expect(find.byKey(const ValueKey<String>('shader-node-1')),
          findsOneWidget);
      expect(
          p.layer
              .getEffects()
              .single
              .shaderGraph(),
          isNull,
          reason: 'entering is not an edit');

      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsNothing,
          reason: 'Escape returns to the layer graph');
      expect(find.byKey(const ValueKey<String>('graph-toolbar')),
          findsOneWidget);

      await enter(tester, p.layer);
      await tester
          .tap(find.byKey(const ValueKey<String>('shader-crumb-layer')));
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsNothing);
    });

    testWidgets('Delete, Cut and Duplicate inside leave the effect',
        (tester) async {
      final p = withShader();
      await mount(tester, p);
      await enter(tester, p.layer);
      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.selectedEffects.value, hasLength(1));
      p.uiState.deleteClaim?.call();
      cutSelectionFrb(p.state, p.uiState);
      duplicateSelectionFrb(p.state, p.uiState);
      expect(p.layer.getEffects(), hasLength(1));
    });

    testWidgets('a duplicated Parameter box gets a name of its own',
        (tester) async {
      final p = withShader();
      await mount(tester, p);
      await enter(tester, p.layer);
      p.uiState.activePane.value = Panel.graph.pane();
      p.uiState.consoleClaim!();
      await tester.pump();
      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-Parameter')));
      await tester.pump();
      List<Map<String, dynamic>> params() => [
            for (final n in jsonDecode(p.layer
                .getEffects()
                .single
                .shaderGraph()!)['nodes'] as List)
              if (n['kind'] == 'param') n as Map<String, dynamic>,
          ];
      await tester.tapAt(tester.getTopLeft(find.byKey(
              ValueKey<String>('shader-node-${params().single['id']}'))) +
          const Offset(30, 8));
      await tester.pump(const Duration(seconds: 1));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(params(), hasLength(2));
      expect({for (final n in params()) (n['settings'] as Map)['id']},
          hasLength(2));
    });

    testWidgets('points on a wire follow a copy and go with the box',
        (tester) async {
      final p = withShader();
      final stack = p.layer.getEffects();
      Map<String, dynamic> param(int id) => {
            'id': id,
            'kind': 'param',
            'settings': {'id': 'p$id', 'kind': 'slider', 'min': 0, 'max': 1},
          };
      stack.single.setShaderGraph(
          graph: jsonEncode({
        'nodes': [
          {'id': 1, 'kind': 'result'},
          param(2),
          {'id': 3, 'kind': 'add'},
        ],
        'edges': [
          {'from': 2, 'from_port': 0, 'to': 3, 'to_port': 0},
        ],
        'ties': [
          {
            'x': 200.0,
            'y': 60.0,
            'wires': ['n3/0'],
            'point': true,
          },
        ],
      }));
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await mount(tester, p);
      await enter(tester, p.layer);
      p.uiState.activePane.value = Panel.graph.pane();
      await tester.pump();
      List ties() =>
          jsonDecode(p.layer.getEffects().single.shaderGraph()!)['ties']
              as List? ??
          const [];
      Offset box(int id) =>
          tester.getTopLeft(find.byKey(ValueKey<String>('shader-node-$id')));
      expect(ties(), hasLength(1));

      final from = box(2);
      final press = await tester.startGesture(from + const Offset(30, 8));
      await press.moveBy(const Offset(60, 60));
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await press.up();
      await tester.pump();
      expect(box(2), from);
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsOneWidget);

      await tester.tapAt(const Offset(700, 560), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.text(l10n.menuSelectAll));
      await tester.pumpAndSettle();
      await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
      await tester.sendKeyEvent(LogicalKeyboardKey.keyD);
      await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
      await tester.pump();
      expect(ties(), hasLength(2));
      expect(ties().last['wires'], isNot(['n3/0']));
      await tester.sendKeyEvent(LogicalKeyboardKey.delete);
      await tester.pump();
      expect(ties(), hasLength(1));
    });

    testWidgets('a cut box keeps its place and name, and a press moves none',
        (tester) async {
      final p = withShader();
      final stack = p.layer.getEffects();
      Map<String, dynamic> param(int id, String name) => {
            'id': id,
            'kind': 'param',
            'settings': {'id': name, 'kind': 'slider', 'min': 0, 'max': 1},
          };
      stack.single.setShaderGraph(
          graph: jsonEncode({
        'nodes': [
          {'id': 1, 'kind': 'result'},
          param(2, 'glow'),
          param(3, 'tint'),
        ],
        'edges': [],
      }));
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await mount(tester, p);
      await enter(tester, p.layer);
      p.uiState.activePane.value = Panel.graph.pane();
      await tester.pump();
      Rect box(int id) =>
          tester.getRect(find.byKey(ValueKey<String>('shader-node-$id')));
      final from = box(2);
      final apart = box(3).topLeft - from.topLeft;

      final press =
          await tester.startGesture(from.topLeft + const Offset(30, 8));
      await press.moveBy(const Offset(1, 1));
      await tester.pump();
      expect(box(2), from);
      await press.up();
      await tester.pump(const Duration(seconds: 1));

      Future<void> withCtrl(LogicalKeyboardKey key) async {
        await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
        await tester.sendKeyEvent(key);
        await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
        await tester.pump(const Duration(seconds: 1));
      }

      await tester.tapAt(from.topLeft + const Offset(30, 8));
      await tester.pump(const Duration(seconds: 1));
      await tester.sendKeyDownEvent(LogicalKeyboardKey.shiftLeft);
      await tester.tapAt(box(3).topLeft + const Offset(30, 8));
      await tester.sendKeyUpEvent(LogicalKeyboardKey.shiftLeft);
      await tester.pump(const Duration(seconds: 1));
      await withCtrl(LogicalKeyboardKey.keyX);
      await withCtrl(LogicalKeyboardKey.keyV);
      final nodes = [
        for (final n in jsonDecode(p.layer
            .getEffects()
            .single
            .shaderGraph()!)['nodes'] as List)
          if (n['kind'] == 'param') n as Map<String, dynamic>,
      ];
      expect([for (final n in nodes) (n['settings'] as Map)['id']],
          ['glow', 'tint']);
      expect(
          box(nodes.last['id'] as int).topLeft -
              box(nodes.first['id'] as int).topLeft,
          offsetMoreOrLessEquals(apart, epsilon: 0.5));
    });

    testWidgets('going from one shader into another shows the other',
        (tester) async {
      final p = withShader();
      p.layer.addEffect(name: 'custom_shader');
      final stack = p.layer.getEffects();
      stack.first.setShaderGraph(
          graph: '{"nodes":[{"id":1,"kind":"result"},{"id":2,"kind":"uv"}],'
              '"edges":[]}');
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      final ids = [for (final fx in p.layer.getEffects()) fx.id()];
      await mount(tester, p);
      p.uiState.enterShaderGraph(p.layer, ids.first, effectName: 'A');
      await tester.pump();
      p.uiState.enterShaderGraph(p.layer, ids.last, effectName: 'B');
      await tester.pump();
      p.uiState.activePane.value = Panel.graph.pane();
      p.uiState.consoleClaim!();
      await tester.pump();
      await tester.tap(
          find.byKey(const ValueKey<String>('fx-console-item-Parameter')));
      await tester.pump();
      final [a, b] = [for (final fx in p.layer.getEffects()) fx.shaderGraph()];
      expect(a, isNot(contains('"param"')));
      expect(b, allOf(contains('"param"'), isNot(contains('"uv"'))));

      final named = p.layer.getEffects();
      named.last.setShaderGraph(
          graph: '{"nodes":[{"id":1,"kind":"result"}],"edges":[]}');
      named.last.setValue(
          id: 'param2',
          value: const BridgeEffectValue.float(BridgeScalar.static_(7)));
      p.layer.setEffects(effects: named);
      p.uiState.model.refresh();
      await tester.pump();
      p.uiState.consoleClaim!();
      await tester.pump();
      await tester.tap(
          find.byKey(const ValueKey<String>('fx-console-item-Parameter')));
      await tester.pump();
      expect(p.layer.getEffects().last.shaderGraph(), contains('"param3"'));
    });

    testWidgets('the console adds a box, committed as one undo step',
        (tester) async {
      final p = withShader();
      await mount(tester, p);
      await enter(tester, p.layer);

      p.uiState.activePane.value = Panel.graph.pane();
      expect(p.uiState.consoleClaim!(), isTrue,
          reason: 'the inner graph claims Ctrl+Space while it is the face');
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('fx-console-bar')),
          findsOneWidget);
      expect(find.byKey(const ValueKey<String>('fx-console-item-Parameter')),
          findsOneWidget);

      await tester
          .tap(find.byKey(const ValueKey<String>('fx-console-item-UV')));
      await tester.pump();

      final json = p.layer.getEffects().single.shaderGraph();
      expect(json, isNotNull, reason: 'the first gesture writes the graph');
      expect(json, contains('"uv"'));

      p.state.project!.undo();
      p.uiState.model.refresh();
      await tester.pump();
      expect(p.layer.getEffects().single.shaderGraph(), isNull,
          reason: 'one gesture, one undo step');
    });

    testWidgets("the box's thumbnail opens the graph and draws it",
        (tester) async {
      final p = withShader();
      final effect = p.layer.getEffects().single.id();
      await mount(tester, p);

      final empty = find.byKey(ValueKey<String>('shader-thumb-empty-$effect'));
      expect(empty, findsOneWidget,
          reason: 'a shader with no graph says where to click');
      await tester.tap(find.byKey(ValueKey<String>('shader-thumb-$effect')));
      await tester.pump();
      expect(find.byKey(const ValueKey<String>('shader-breadcrumb')),
          findsOneWidget,
          reason: 'one click on the picture is a double-click on the box');
      await tester.sendKeyEvent(LogicalKeyboardKey.escape);
      await tester.pump();

      final stack = p.layer.getEffects();
      stack.single.setShaderGraph(
          graph: '{"nodes":[{"id":1,"kind":"result"},{"id":2,"kind":"uv"}],'
              '"edges":[]}');
      p.layer.setEffects(effects: stack);
      p.uiState.model.refresh();
      await tester.pump();
      expect(empty, findsNothing);
      expect(find.byKey(ValueKey<String>('shader-thumb-graph-$effect')),
          findsOneWidget,
          reason: 'a stored graph is drawn in place of the words');
    });
  });
}
