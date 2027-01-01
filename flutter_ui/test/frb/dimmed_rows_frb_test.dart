import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/panels/fx_section.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

import 'frb_test_support.dart';

const _dark = BridgeColour(
  r: BridgeScalar.static_(0.05),
  g: BridgeScalar.static_(0),
  b: BridgeScalar.static_(0),
  a: BridgeScalar.static_(1),
);

bool _quietOn(BridgeParamKind kind) =>
    kind is BridgeParamKind_File ||
    kind is BridgeParamKind_Gradient ||
    kind is BridgeParamKind_Shape;

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(initEngineForTests);

  testWidgets('a row that is off dims whatever kind of value it holds',
      (tester) async {
    final p = freshProject();
    final comp = p.state.project!.newComposition(name: 'Scene');
    final layer = comp.addSolidLayer();
    layer.addEffect(name: 'blur');
    p.uiState.setSelectedComp(comp);
    p.uiState.model.refresh();

    final kinds = <Type, (String, BridgeParamInfo)>{};
    for (final e in listEffects()) {
      for (final param in listParameters(effect: e.name)) {
        kinds.putIfAbsent(param.kind.runtimeType, () => (e.name, param));
      }
    }
    expect(kinds.length, greaterThan(15));

    for (final (effect, param) in kinds.values) {
      final value = switch (param.kind) {
        BridgeParamKind_Colour() => const BridgeEffectValue.colour(_dark),
        BridgeParamKind_Text() => const BridgeEffectValue.text('Words'),
        BridgeParamKind_File() => const BridgeEffectValue.file(BridgeFileParam(
            paths: ['/warm.cube'], index: BridgeScalar.static_(0))),
        final kind => defaultEffectValue(kind),
      };
      final enabled = ValueNotifier(false);
      addTearDown(enabled.dispose);
      await tester.pumpWidget(KeyedSubtree(
          key: UniqueKey(),
          child: hostPanel(
            state: p.state,
            uiState: p.uiState,
            child: Align(
              alignment: Alignment.topLeft,
              child: RepaintBoundary(
                child: SizedBox(
                  width: 420,
                  child: ValueListenableBuilder<bool>(
                    valueListenable: enabled,
                    builder: (context, on, _) => EffectParamRowFrb(
                      effectId: layer.getEffects().single.id(),
                      param: param,
                      value: value,
                      comp: comp,
                      playheadFrame: 0,
                      onSeek: (_) {},
                      onWrite: (_, __, ___) {},
                      onLive: (_, __, ___) {},
                      onAction: (_, __) {},
                      ownerLayerId: layer.internallayerId,
                      ownerLayers: p.uiState.model.layers,
                      siblings: {
                        if (param.kind
                            case BridgeParamKind_Gradient(
                              :final from,
                              :final to
                            )) ...{
                          from: const BridgeEffectValue.colour(_dark),
                          to: const BridgeEffectValue.colour(_dark),
                        }
                      },
                      twoColumn: true,
                      enabled: on,
                    ),
                  ),
                ),
              ),
            ),
          )));
      final row = find.byType(EffectParamRowFrb);
      final where = '$effect ${param.id} ${param.kind.runtimeType}';
      expect(await drawnBright(tester, row), isFalse, reason: '$where is off');
      expect(
          FocusManager.instance.rootScope.traversalDescendants.where((n) =>
              n.context?.findAncestorWidgetOfExactType<EffectParamRowFrb>() !=
              null),
          isEmpty,
          reason: '$where takes no keyboard focus while off');
      enabled.value = true;
      await tester.pump();
      expect(
          await drawnBright(tester, row,
              from: fxKeyColumnWidth + fxLabelWidthFor(420) + 10),
          !_quietOn(param.kind),
          reason: '$where is on');
      enabled.value = false;
      await tester.pump();
      expect(await drawnBright(tester, row), isFalse, reason: '$where again');
    }
  });
}
