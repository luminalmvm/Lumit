// Keys under an expression: a key command on them keeps the expression.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show EffectParamRowExpression;
import 'package:lumit_flutter/panels/expression_editor.dart' show axisAsKeys;
import 'package:lumit_flutter/panels/expressions_panel_frb.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/graph_edits.dart';
import 'package:lumit_flutter/panels/graph_maths.dart' show easyEase;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/state/comp_time.dart' show clearCompTimeCache;

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  BridgeKeyframe key(int seconds, double value) => BridgeKeyframe(
        time: BridgeRational(num: seconds, den: 1),
        value: value,
        interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear(),
      );

  testWidgets('a row stands still while its project closes', (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    p.uiState.setSelectedComp(comp);
    p.uiState.playheadFrame.value = 5;
    await tester.pumpWidget(hostPanel(
      child: EffectParamRowExpression(
        value: const BridgeScalar_Expression(
            '50', BridgeExpressionLanguage.javaScript),
        comp: comp,
        layer: layer,
        frame: 5,
        set: (_) {},
        setLive: (_) {},
      ),
      state: p.state,
      uiState: p.uiState,
    ));
    p.state.project!.close();
    clearCompTimeCache();
    p.uiState.playheadFrame.value = 0;
    expect(tester.takeException(), isNull);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('Apply takes one undo step', (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: const BridgeScalar.expression(
            '50', BridgeExpressionLanguage.javaScript));
    p.uiState
      ..setSelectedComp(comp)
      ..selectedLayer.value = layer;
    p.uiState.model.refresh();
    p.uiState.selectedProperties.value = [
      '${layer.internallayerId}/transform/opacity'
    ];
    await tester.pumpWidget(hostPanel(
      child: const ExpressionsPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await tester.pumpAndSettle();
    final code = find.byKey(const ValueKey('expr-code'));
    await tester.tap(code);
    await tester.enterText(
        find.descendant(of: code, matching: find.byType(EditableText)), '20');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('expr-apply')));
    await tester.pumpAndSettle();
    String now() =>
        (layer.getTransform().opacity as BridgeScalar_Expression).field0;
    expect(now(), '20');
    p.state.project!.undo();
    expect(now(), '50');
  });

  test('each axis turned into keys keeps its own numbers', () {
    const js = BridgeExpressionLanguage.javaScript;
    const x = BridgeScalar.expression('1', js) as BridgeScalar_Expression;
    const y = BridgeScalar.expression('2', js) as BridgeScalar_Expression;
    const still = BridgeScalar.static_(5);
    BridgeScalar keysOf(BridgeScalar_Expression e) =>
        BridgeScalar.keyframed([key(0, double.parse(e.field0))]);
    const edited = BridgeScalar.expression('3', js) as BridgeScalar_Expression;
    expect(axisAsKeys(x, x, edited, keysOf), keysOf(edited));
    expect(axisAsKeys(y, x, edited, keysOf), keysOf(y));
    expect(axisAsKeys(still, x, edited, keysOf), still);
    expect(axisAsKeys(still, still, edited, keysOf), keysOf(edited));
  });

  test('F9 eases keys under an expression and keeps the expression', () {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
    comp.addFootageLayer(footage: footage);
    final layer = comp.getLayers().single;
    p.uiState.setSelectedComp(comp);
    layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.keyframed([key(0, 0), key(2, 100)]));
    layer.setTransform(
        prop: BridgeTransformProp.opacity,
        value: BridgeScalar.expression(
            'loopOut()', BridgeExpressionLanguage.javaScript));
    p.uiState.model.refresh();
    final id = layer.internallayerId.toString();
    final channels = graphChannels(
        layers: p.uiState.model.layers, selected: ['$id/transform/opacity']);
    expect(channels.single.keys, hasLength(2));
    expect(channels.single.ownKeyIndex(0), 0,
        reason: 'a diamond picked on the layer lane finds its key');
    applyInterpToSelection(
      channels: channels,
      selectedKeys: {'${channels.single.id}#0'},
      side: easyEase,
    );
    final now = layer.getTransform().opacity;
    expect(now, isA<BridgeScalar_Expression>());
    final keys = (now as BridgeScalar_Expression).field2!;
    expect(keys, hasLength(2));
    expect(keys[0].interpOut, easyEase);
  });
}
