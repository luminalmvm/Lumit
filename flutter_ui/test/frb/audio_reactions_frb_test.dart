import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/graph_panel.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';

import 'frb_test_support.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  ({LumitState state, LumitUiState uiState, LayerReference layer}) scene() {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    p.uiState.setSelectedComp(comp);
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    p.uiState.selectedLayer.value = layer;
    p.uiState.model.refresh();
    return (state: p.state, uiState: p.uiState, layer: layer);
  }

  Future<void> mount(WidgetTester tester, dynamic p, Widget child) async {
    const size = Size(1400, 900);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.reset);
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(
        SystemChannels.platform, (call) async => null);
    addTearDown(() =>
        messenger.setMockMethodCallHandler(SystemChannels.platform, null));
    await tester.pumpWidget(hostPanel(
        child: child, state: p.state, uiState: p.uiState, size: size));
    await tester.pump();
  }

  Future<void> choose(WidgetTester tester, List<String> keys) async {
    for (final key in keys) {
      await tester.tap(find.byKey(ValueKey<String>(key)));
      await tester.pumpAndSettle();
    }
  }

  int bandsOn(LayerReference layer) => layer.frequencyBands(frame: 0).length;

  testWidgets('an effect row takes a reaction, and a second shares its band',
      (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    p.uiState.model.refresh();
    await mount(tester, p, const EffectControlsPanelFrb());
    final row = find.byWidgetPredicate(
        (w) => w is EffectParamRowFrb && w.param.id == 'radius');
    Future<void> open() async {
      await tester.tapAt(tester.getTopLeft(row) + const Offset(60, 8),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
    }

    await open();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-radius',
      'param-menu-react-radius-pulse',
      'param-menu-react-radius-pulse-comp',
    ]);
    expect(bandsOn(p.layer), 1);
    final band = p.layer.frequencyBands(frame: 0).single;

    await open();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-radius',
      'param-menu-react-radius-bounce',
      'param-menu-react-radius-bounce-${band.id}',
    ]);
    expect(bandsOn(p.layer), 1);

    p.state.project!.undo();
    p.state.project!.undo();
    expect(bandsOn(p.layer), 0);
  });

  testWidgets('Scale reacts through a Transform effect, in one undo step',
      (tester) async {
    final p = scene();
    p.uiState.workspace.interface.transformInEffectControls = true;
    await mount(tester, p, const EffectControlsPanelFrb());
    await tester.tapAt(tester.getCenter(find.text('Scale').first),
        buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await choose(tester, [
      'param-menu-drive',
      'param-menu-react-scale_x-scale_y',
      'param-menu-react-scale_x-scale_y-pulse',
      'param-menu-react-scale_x-scale_y-pulse-comp',
    ]);
    expect(p.layer.getEffects().single.name(), 'transform');
    expect(bandsOn(p.layer), 1);
    p.state.project!.undo();
    expect(p.layer.getEffects(), isEmpty);
    expect(bandsOn(p.layer), 0);
  });

  testWidgets('a copied range goes onto another band', (tester) async {
    final p = scene();
    p.layer.addEffect(name: 'blur');
    final blur = p.layer.getEffects().single.id();
    for (final param in ['radius', 'radius']) {
      p.layer.react(
          effect: blur,
          params: [param],
          reaction: 'pulse',
          hearing: const BridgeHearing.comp(),
          frame: 0);
    }
    final bands = p.layer.frequencyBands(frame: 0);
    final first = bands.first;
    p.layer.pasteBand(
      band: BridgeBand(
          id: first.id,
          from: 300,
          to: 3000,
          floor: -50,
          ceiling: -20,
          threshold: 40),
      onto: [first.id],
    );
    p.uiState.model.refresh();
    await mount(tester, p, const GraphPanelFrb());
    Future<void> open(BridgeBand band) async {
      final key = graphNodeKey(BridgeNodeRef.driver(band.id));
      await tester.tapAt(
          tester.getTopLeft(find.byKey(ValueKey<String>('graph-node-$key'))) +
              const Offset(20, 8),
          buttons: kSecondaryButton);
      await tester.pumpAndSettle();
    }

    await open(first);
    await choose(tester, ['graph-menu-copy-range']);
    p.layer.pasteBand(
      band: BridgeBand(
          id: first.id,
          from: 40,
          to: 120,
          floor: -40,
          ceiling: -10,
          threshold: 50),
      onto: [first.id],
    );
    await open(first);
    await choose(tester, ['graph-menu-paste-range']);
    final now = p.layer.frequencyBands(frame: 0).first;
    expect((now.from, now.to, now.floor, now.ceiling, now.threshold),
        (300, 3000, -50, -20, 40));
  });
}
