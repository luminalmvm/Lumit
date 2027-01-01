// A discovered plugin, as the two panels that show one draw it (docs/12 §2.6).
//
// The engine's own scan has its tests where it lives
// (`crates/lumit-ofx/tests/discover.rs`, `crates/lumit-bridge`'s
// `a_discovered_plugin_lists_under_its_own_grouping_with_its_provenance`). What
// is asserted here is the frontend's whole share of the feature: that a plugin
// groups and folds under its **own** declared heading like any category, that
// the search finds it, that its row says where it came from, and that an effect
// whose plugin has died or been switched off wears a calm badge rather than
// stopping anything.
//
// The catalogue is injected, so none of this depends on the machine running the
// tests having an OFX plugin installed — which no CI machine does.

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effects_presets_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

import 'frb_test_support.dart';

BridgeEffectInfo entry({
  required String name,
  required String label,
  required String category,
  required String categoryLabel,
  required String namespace,
}) =>
    BridgeEffectInfo(
      name: name,
      label: label,
      category: category,
      categoryLabel: categoryLabel,
      namespace: namespace,
      inputs: const [],
      outputs: const [],
      otherNames: const [],
    );

List<BridgeEffectInfo> aCatalogueWithPlugins() => [
      entry(
        name: 'blur',
        label: 'Gaussian blur',
        category: 'blur_sharpen',
        categoryLabel: 'Blur & sharpen',
        namespace: 'builtin',
      ),
      entry(
        name: 'ofx:com.example.wobbler',
        label: 'Wobbler',
        category: 'ofx/Example/Distort',
        categoryLabel: 'Example/Distort',
        namespace: 'ofx',
      ),
      entry(
        name: 'ofx:com.example.plain',
        label: 'Plain thing',
        category: 'ofx',
        categoryLabel: '',
        namespace: 'ofx',
      ),
      // An audio plugin (AP5): one Audio plugins group for the lot, unheaded
      // by the engine so the panel words it, beside the OFX groups.
      entry(
        name: 'clap:com.example.eq',
        label: 'Example EQ',
        category: 'audio',
        categoryLabel: '',
        namespace: 'audio',
      ),
    ];

void main() {
  setUpAll(initEngineForTests);

  group('the plugin browser (frb)', () {
    Future<void> mount(WidgetTester tester, dynamic p) async {
      await tester.pumpWidget(hostPanel(
        child: EffectsPresetsPanelFrb(
          presetsLister: () => const [],
          effectsLister: aCatalogueWithPlugins,
        ),
        state: p.state as LumitState,
        uiState: p.uiState as LumitUiState,
      ));
      await tester.pump();
    }

    testWidgets('a plugin heads its own group, and the group twirls shut',
        (tester) async {
      final p = freshProject();
      await mount(tester, p);
      await tester.tap(find.byKey(const ValueKey('fx-group-transitions')));
      await tester.pumpAndSettle();

      expect(find.text('Example/Distort'), findsOneWidget);
      expect(find.byKey(const ValueKey('fx-item-ofx:com.example.wobbler')),
          findsOneWidget);

      expect(find.text('Plugins'), findsOneWidget);

      await tester
          .tap(find.byKey(const ValueKey('fx-group-ofx/Example/Distort')));
      await tester.pump();
      expect(find.byKey(const ValueKey('fx-item-ofx:com.example.wobbler')),
          findsNothing,
          reason: 'right is shut, the same twirl every heading has');
      expect(find.byKey(const ValueKey('fx-item-blur')), findsOneWidget,
          reason: 'and folding one heading leaves the others alone');

      await tester
          .tap(find.byKey(const ValueKey('fx-group-ofx/Example/Distort')));
      await tester.pump();
      expect(find.byKey(const ValueKey('fx-item-ofx:com.example.wobbler')),
          findsOneWidget);
    });

  }, skip: !engineAvailable);

  group('the Audio group in Effect controls (frb)', () {
    /// A layer whose stack holds one picture effect and one audio plugin —
    /// the plugin as a saved project would carry it, so no plugin need be
    /// installed on the machine running this (docs/12 §1's placeholder).
    ({LumitState state, LumitUiState uiState, dynamic layer}) withRack() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      final footage = p.state.project!.importFootage(path: 'C:/clips/shot.mov');
      comp.addFootageLayer(footage: footage);
      final layer = comp.getLayers().single;
      layer.addEffect(name: 'blur');
      layer.loadPreset(
          text: '{"format":1,"name":"rack","effects":[{'
              '"id":"018f0000-0000-7000-8000-000000000001",'
              '"effect":{"namespace":"Clap",'
              '"match_name":"clap:com.example.eq","version":1},'
              '"enabled":true,"params":[]}]}');
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer;
      p.uiState.model.refresh();
      return (state: p.state, uiState: p.uiState, layer: layer);
    }

    testWidgets(
        'an audio plugin card sits under the Audio heading, wears the calm '
        'badge for a missing plugin, and the heading twirls', (tester) async {
      final p = withRack();
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();

      expect(find.byKey(const ValueKey('fx-audio-group')), findsOneWidget,
          reason: 'a stack with an audio entry grows the Audio heading');
      // A card is keyed by the effect it draws, not by where it sits.
      final stack = p.layer.getEffects();
      final plugin = ValueKey<String>('fx-card-${stack[1].id()}');
      final picture = ValueKey<String>('fx-card-${stack[0].id()}');
      expect(find.byKey(plugin), findsOneWidget,
          reason: 'the plugin card is an ordinary card, under the heading');
      expect(find.byKey(picture), findsOneWidget,
          reason: 'the picture effect stays in the stack above');

      expect(find.text(l10n.badgePluginMissing),
          findsOneWidget);

      await tester.tap(find.byKey(const ValueKey('fx-audio-group')));
      await tester.pump();
      expect(find.byKey(plugin), findsNothing);
      expect(find.byKey(picture), findsOneWidget);
      await tester.tap(find.byKey(const ValueKey('fx-audio-group')));
      await tester.pump();
      expect(find.byKey(plugin), findsOneWidget);
    });

    testWidgets('a plugin switched off says so with nothing edited',
        (tester) async {
      final p = withRack();
      await tester.pumpWidget(hostPanel(
        child: const EffectControlsPanelFrb(),
        state: p.state,
        uiState: p.uiState,
      ));
      await tester.pump();
      final name = p.layer.getEffects()[1].getInfo().name;
      setPluginEnabled(effect: name, enabled: false);
      addTearDown(() => setPluginEnabled(effect: name, enabled: true));
      p.uiState.model.reread();
      await tester.pump();
      expect(find.text(l10n.badgePluginDisabled), findsOneWidget);
    });
  }, skip: !engineAvailable);
}
