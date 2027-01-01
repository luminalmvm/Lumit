import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/drive_chain.dart';
import 'package:lumit_flutter/panels/driver_levels.dart';
import 'package:lumit_flutter/panels/effect_controls_panel_frb.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show instanceParameters;
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show addEffectToLayers;
import 'package:lumit_flutter/src/rust/api/drive.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/effect_target.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:uuid/uuid.dart';

import 'frb_test_support.dart';

typedef _Rig = ({
  LumitState state,
  LumitUiState ui,
  LayerReference layer,
  UuidValue glow,
});

void main() {
  setUpAll(initEngineForTests);

  group('Drivers in Effect controls', () {
    _Rig rig() {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addSolidLayer().addEffect(name: 'glow');
      final layer = comp.getLayers().single;
      p.uiState
        ..setSelectedComp(comp)
        ..selectedLayer.value = layer
        ..activePane.value = Panel.effectControls.pane();
      return (
        state: p.state,
        ui: p.uiState,
        layer: layer,
        glow: layer.getEffects().single.id(),
      );
    }

    Future<void> mount(WidgetTester tester, _Rig p,
        {double width = 480,
        LumitColorScheme scheme = LumitColorScheme.dark}) async {
      tester.view.physicalSize = Size(width, 2400);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      p.ui.model.refresh();
      await tester.pumpWidget(hostPanel(
        child: Shortcuts(
          shortcuts: WidgetsApp.defaultShortcuts,
          child: Actions(
            actions: WidgetsApp.defaultActions,
            child: const ValueTabScope(child: EffectControlsPanelFrb()),
          ),
        ),
        state: p.state,
        uiState: p.ui,
        size: Size(width, 2400),
        scheme: scheme,
      ));
      await tester.pumpAndSettle();
    }

    BridgeInputRef glowRow(_Rig p, String row) =>
        BridgeInputRef.param(node: BridgeNodeRef.effect(p.glow), port: row);

    List<UuidValue> driversOf(LayerReference layer) =>
        [for (final d in layer.getGraphDrivers()) d.id()];

    Finder drives(UuidValue driver, [int at = 0]) =>
        find.byKey(ValueKey<String>('fx-drives-$driver-$at'));

    Finder card(UuidValue driver) =>
        find.byKey(ValueKey<String>('fx-card-$driver'));

    Finder within(Finder of, String text) =>
        find.descendant(of: of, matching: find.text(text));

    UuidValue driverNamed(LayerReference layer, String name) =>
        layer.getGraphDrivers().firstWhere((d) => d.name() == name).id();

    void wire(LayerReference layer, List<BridgeGraphEdge> edges) {
      final w = layer.getGraph().wiring;
      layer.setGraph(
        drivers: layer.getGraphDrivers(),
        wiring: BridgeGraphWiring(
          edges: edges,
          layout: w.layout,
          exposed: w.exposed,
          groups: w.groups,
          outUnwired: w.outUnwired,
        ),
      );
    }

    BridgeGraphEdge from(UuidValue driver, String port, BridgeInputRef to) =>
        BridgeGraphEdge(
            from: BridgeOutputRef.driver(node: driver, port: port), to: to);

    Future<void> open(WidgetTester tester, UuidValue driver) async {
      await tester.tap(find.byKey(ValueKey<String>('fx-twirl-$driver')));
      await tester.pumpAndSettle();
    }

    Future<void> pickRow(WidgetTester tester, UuidValue driver, String row,
        {int at = 0}) async {
      await tester.tap(find
          .descendant(of: drives(driver, at), matching: find.byType(Text))
          .last);
      await tester.pumpAndSettle();
      await tester.tap(find.text(row).last);
      await tester.pumpAndSettle();
    }

    testWidgets('a driver added from the menu is one picked line until opened',
        (tester) async {
      final p = rig();
      await mount(tester, p);
      expect(find.byKey(const ValueKey('fx-drivers-group')), findsNothing);

      p.ui.addEffect(p.layer, 'audio_level');
      await tester.pumpAndSettle();

      final level = driversOf(p.layer).single;
      expect(find.byKey(const ValueKey('fx-drivers-group')), findsOneWidget);
      expect(find.byKey(ValueKey<String>('fx-enabled-$level')), findsOneWidget);
      expect(p.ui.pickedDriver, level);
      final window = find.byKey(ValueKey<String>('fx-row-$level-window'));
      expect(window, findsNothing);
      expect(drives(level), findsNothing);

      await open(tester, level);
      expect(window, findsOneWidget);
      expect(within(drives(level), 'None'), findsOneWidget);
    });

    testWidgets('a layer with no effects still shows its drivers',
        (tester) async {
      final p = rig();
      p.layer.removeEffect(effect: p.layer.getEffects().single);
      p.layer.addEffect(name: 'oscillator');
      await mount(tester, p);
      expect(find.byKey(const ValueKey('fx-empty-add')), findsOneWidget);
      expect(card(driversOf(p.layer).single), findsOneWidget);
    });

    testWidgets('several layers each get the driver, and the panel shows one',
        (tester) async {
      final p = rig();
      final comp = p.ui.selectedComp!;
      comp.addSolidLayer();
      final other = comp
          .getLayers()
          .firstWhere((l) => l.internallayerId != p.layer.internallayerId);
      p.ui.setSelection([p.layer, other]);
      await mount(tester, p);

      addEffectToLayers(p.state, p.ui, [p.layer, other], 'oscillator');
      await tester.pumpAndSettle();
      final mine = driversOf(p.layer).single;
      expect(card(mine), findsOneWidget);
      expect(card(driversOf(other).single), findsNothing);
      expect(p.ui.pickedDriver, mine);

      p.state.project!.undo();
      expect(driversOf(p.layer), isEmpty);
      expect(driversOf(other), isEmpty);
    });

    testWidgets('Drives wires a sound to a row, moves it and lets it go',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);

      await pickRow(tester, level, 'Intensity');
      expect(within(drives(level), 'Glow › Intensity'), findsOneWidget);
      expect(find.byKey(ValueKey<String>('fx-driven-${p.glow}-intensity')),
          findsOneWidget);
      expect([for (final d in p.layer.getGraphDrivers()) d.name()],
          ['audio_level', 'remap', 'smooth']);

      await pickRow(tester, level, 'Threshold');
      expect(within(drives(level), 'Glow › Threshold'), findsOneWidget);
      expect(find.byKey(ValueKey<String>('fx-driven-${p.glow}-intensity')),
          findsNothing);
      expect(driversOf(p.layer), hasLength(3));

      await pickRow(tester, level, 'None');
      expect(within(drives(level), 'None'), findsOneWidget);
      expect(driversOf(p.layer), [level]);
      expect(p.layer.getGraph().wiring.edges, isEmpty);

      p.state.project!.undo();
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      expect(within(drives(level), 'Glow › Threshold'), findsOneWidget);
    });

    testWidgets('every row a driver feeds is listed, as the graph has it',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'oscillator');
      await mount(tester, p);
      final driver = driversOf(p.layer).single;
      await open(tester, driver);
      wire(p.layer, [
        from(driver, 'value', glowRow(p, 'intensity')),
        from(driver, 'value', glowRow(p, 'radius')),
      ]);
      p.ui.model.refresh();
      await tester.pumpAndSettle();

      expect(within(drives(driver), 'Glow › Intensity'), findsOneWidget);
      expect(within(drives(driver, 1), 'Glow › Radius'), findsOneWidget);

      await pickRow(tester, driver, 'None', at: 1);
      expect(p.layer.getGraph().wiring.edges,
          [from(driver, 'value', glowRow(p, 'intensity'))]);
      expect(drives(driver, 1), findsNothing);
    });

    BridgeEffectInstance driver(_Rig p, UuidValue id) =>
        p.layer.getGraphDrivers().firstWhere((d) => d.id() == id);

    List<double?> outOf(_Rig p, UuidValue remap) => [
          for (final row in ['out_low', 'out_high'])
            switch (driver(p, remap).getValue(id: row)) {
              BridgeEffectValue_Float(
                field0: BridgeScalar_Static(:final field0)
              ) =>
                field0,
              _ => null,
            },
        ];

    List<double> rangeOf(_Rig p, String row) {
      final info = p.layer.getEffects().single.getInfo();
      final held = info.values.firstWhere((v) => v.id == row).value;
      return [
        ((held as BridgeEffectValue_Float).field0 as BridgeScalar_Static).field0,
        driveRange(instanceParameters(info).firstWhere((r) => r.id == row).kind)
            .$2,
      ];
    }

    void setOut(_Rig p, UuidValue remap, double high) {
      final drivers = p.layer.getGraphDrivers();
      drivers.firstWhere((d) => d.id() == remap).setValue(
          id: 'out_high',
          value: BridgeEffectValue.float(BridgeScalar.static_(high)));
      p.layer
          .setGraph(drivers: drivers, wiring: p.layer.getGraph().wiring);
    }

    UuidValue remapInto(_Rig p, String row) {
      final graph = p.layer.getGraph();
      var at = (wiredInto(graph, glowRow(p, row)) as BridgeOutputRef_Driver).node;
      while (driver(p, at).name() != 'remap') {
        at = (wiredInto(
                graph,
                BridgeInputRef.param(
                    node: BridgeNodeRef.driver(at),
                    port: 'value')) as BridgeOutputRef_Driver)
            .node;
      }
      return at;
    }

    testWidgets('moving Drives fits the Remap, unless it was changed by hand',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);

      await pickRow(tester, level, 'Intensity');
      final remap = driverNamed(p.layer, 'remap');
      expect(outOf(p, remap), rangeOf(p, 'intensity'));
      await pickRow(tester, level, 'Radius');
      expect(outOf(p, remap), rangeOf(p, 'radius'));

      setOut(p, remap, 31);
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      await pickRow(tester, level, 'Threshold');
      expect(outOf(p, remap), [rangeOf(p, 'radius').first, 31]);
    });

    testWidgets('a row picked on a shared Remap gets one of its own',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);
      await pickRow(tester, level, 'Intensity');
      final shared = driverNamed(p.layer, 'remap');
      final smooth = driverNamed(p.layer, 'smooth');
      wire(p.layer, [
        ...p.layer.getGraph().wiring.edges,
        from(smooth, 'value', glowRow(p, 'radius')),
      ]);
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      expect(driversOf(p.layer), hasLength(3),
          reason: 'wiring made in the graph stays as it was made');
      final before = p.layer.getGraph().wiring.edges;

      await pickRow(tester, level, 'Softness', at: 1);
      final own = remapInto(p, 'knee');
      expect(own, isNot(shared));
      expect(outOf(p, own), rangeOf(p, 'knee'));
      expect(remapInto(p, 'intensity'), shared);
      expect(outOf(p, shared), rangeOf(p, 'intensity'));
      expect(driversOf(p.layer), hasLength(5));
      expect(p.layer.getGraph().wiring.edges, hasLength(6));
      expect(within(drives(level), 'Glow › Intensity'), findsOneWidget);
      expect(within(drives(level, 1), 'Glow › Softness'), findsOneWidget);

      p.state.project!.undo();
      expect(p.layer.getGraph().wiring.edges, before);
      expect(driversOf(p.layer), hasLength(3));
    });

    testWidgets('a row on a driver fed by another says driven', (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'oscillator');
      p.layer.addEffect(name: 'math');
      final feeding = driverNamed(p.layer, 'oscillator');
      final fed = driverNamed(p.layer, 'math');
      wire(p.layer, [
        from(feeding, 'value',
            BridgeInputRef.param(node: BridgeNodeRef.driver(fed), port: 'a')),
      ]);
      await mount(tester, p);
      await open(tester, fed);
      expect(find.byKey(ValueKey<String>('fx-driven-$fed-a')), findsOneWidget);
      expect(
          driverTargets(p.layer.getGraph(), fed, null, const {})
              .where((t) => t.to is BridgeInputRef_Param)
              .any((t) =>
                  (t.to as BridgeInputRef_Param).node ==
                  BridgeNodeRef.driver(feeding)),
          isFalse,
          reason: 'that would be a loop');
    });

    testWidgets('the word driven reads without the pointer on it',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'oscillator');
      wire(p.layer, [
        from(driverNamed(p.layer, 'oscillator'), 'value',
            glowRow(p, 'intensity')),
      ]);
      const scheme = LumitColorScheme.catppuccinLatte;
      await mount(tester, p, scheme: scheme);
      final word = find.descendant(
          of: find.byKey(
              ValueKey<String>('fx-driven-word-${p.glow}-intensity')),
          matching: find.byType(Text));
      expect(
          contrastOf(tester.widget<Text>(word).style!.color!,
              scheme.build().surface1),
          greaterThanOrEqualTo(4.5));
      for (final faded in tester.widgetList<Opacity>(
          find.ancestor(of: word, matching: find.byType(Opacity)))) {
        expect(faded.opacity, 1);
      }
    });

    testWidgets('switching off, editing and deleting a driver each undo',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);
      await pickRow(tester, level, 'Intensity');
      final edges = p.layer.getGraph().wiring.edges;

      await tester.tap(find.byKey(ValueKey<String>('fx-enabled-hit-$level')));
      await tester.pumpAndSettle();
      expect(p.layer.getGraphDrivers().first.getInfo().enabled, isFalse);
      expect(p.layer.getGraph().wiring.edges, edges);

      p.ui.pickDriver(level);
      await tester.pump();
      expect(p.ui.deleteClaim!(), isTrue);
      await tester.pumpAndSettle();
      expect(driversOf(p.layer), isEmpty,
          reason: 'the Remap and Smooth it alone fed go with it');
      expect(p.layer.getGraph().wiring.edges, isEmpty);
      expect(find.byKey(const ValueKey('fx-drivers-group')), findsNothing);
      expect(p.ui.pickedDriver, isNull);

      p.state.project!.undo();
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      expect(p.layer.getGraph().wiring.edges, edges);
      expect(within(drives(level), 'Glow › Intensity'), findsOneWidget);
    });

    testWidgets('a Remap and a Smooth sit inside the driver that feeds them',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      p.layer.addEffect(name: 'remap');
      await mount(tester, p);
      final level = driversOf(p.layer).first;
      final loose = driversOf(p.layer).last;
      await open(tester, level);
      await pickRow(tester, level, 'Intensity');
      final inside = driversOf(p.layer).skip(2).toList();
      expect(inside, hasLength(2));
      for (final id in inside) {
        expect(card(id), findsOneWidget);
        await open(tester, id);
        expect(drives(id), findsNothing);
      }
      expect(find.byType(DriverLevelBar), findsNWidgets(2));

      await open(tester, level);
      for (final id in inside) {
        expect(card(id), findsNothing);
      }
      expect(card(loose), findsOneWidget);

      p.ui.revealEffect.value = inside.last;
      await tester.pumpAndSettle();
      expect(card(inside.last), findsOneWidget);
    });

    testWidgets('removing a Smooth joins what fed it to what it fed',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);
      await pickRow(tester, level, 'Intensity');
      expect(removeDriver(p.layer, driverNamed(p.layer, 'smooth')), isTrue);
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      expect(within(drives(level), 'Glow › Intensity'), findsOneWidget);
      expect(driversOf(p.layer), hasLength(2));
    });

    testWidgets('a pick is one driver or some effects, in either panel',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'oscillator');
      await mount(tester, p);
      final driver = driversOf(p.layer).single;

      await tester.tap(find.descendant(
          of: find.byKey(ValueKey<String>('fx-card-$driver')),
          matching: find.text('Oscillator')));
      await tester.pump();
      expect(p.ui.graphNode.value, BridgeNodeRef.driver(driver));

      p.ui.pickEffect(p.layer, p.glow, order: [p.glow]);
      expect(p.ui.pickedDriver, isNull);
      p.ui.clearEffectSelection();
      expect(p.ui.pickedDriver, isNull);

      p.ui.pickDriver(driver);
      await tester.pump();
      await tester.sendKeyEvent(LogicalKeyboardKey.enter);
      await tester.pumpAndSettle();
      final name = find.descendant(
          of: find.byKey(ValueKey<String>('fx-card-$driver')),
          matching: find.byType(EditableText));
      await tester.enterText(name.first, 'Pulse');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(p.layer.getGraphDrivers().single.getInfo().customName, 'Pulse');
    });

    testWidgets('a driver opens, drives, moves and goes by keyboard',
        (tester) async {
      final p = rig();
      p.ui.addEffect(p.layer, 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      expect(p.ui.pickedDriver, level);

      bool on(Key key) {
        final at = FocusManager.instance.primaryFocus?.context;
        if (at == null) return false;
        var found = at.widget.key == key;
        at.visitAncestorElements((el) {
          found = found || el.widget.key == key;
          return !found;
        });
        return found;
      }

      Future<void> tabTo(String key) async {
        for (var i = 0; i < 80 && !on(ValueKey<String>(key)); i++) {
          if (FocusManager.instance.primaryFocus is ValueEditorFocusNode) {
            await tester.sendKeyEvent(LogicalKeyboardKey.escape);
            await tester.pump();
          }
          await tester.sendKeyEvent(LogicalKeyboardKey.tab);
          await tester.pump();
        }
        expect(on(ValueKey<String>(key)), isTrue, reason: 'Tab reaches $key');
      }

      Future<void> press(LogicalKeyboardKey key) async {
        await tester.sendKeyEvent(key);
        await tester.pumpAndSettle();
      }

      Finder renaming() => find.byKey(const ValueKey('fx-rename-field'));

      FocusManager.instance.rootScope.traversalDescendants.first.requestFocus();
      await tester.pump();
      await tabTo('fx-twirl-$level');
      await press(LogicalKeyboardKey.enter);
      expect(drives(level), findsOneWidget);
      expect(renaming(), findsNothing,
          reason: 'Enter was the arrow\'s, not the picked driver\'s');

      final button = 'fx-drives-$level-0';
      Future<void> pickByKeys(String row) async {
        await press(LogicalKeyboardKey.enter);
        expect(lumitPopupOpen, isTrue);
        await tester.enterText(find.byType(EditableText).last, row);
        await tester.pumpAndSettle();
        await press(LogicalKeyboardKey.arrowDown);
        await press(LogicalKeyboardKey.enter);
        expect(lumitPopupOpen, isFalse);
      }

      await tabTo(button);
      await pickByKeys('Intensity');
      expect(within(drives(level), 'Glow › Intensity'), findsOneWidget);
      expect(on(ValueKey<String>(button)), isTrue);
      expect(renaming(), findsNothing);
      await pickByKeys('Radius');
      expect(within(drives(level), 'Glow › Radius'), findsOneWidget);
      expect(on(ValueKey<String>(button)), isTrue);

      wire(p.layer, [
        ...p.layer.getGraph().wiring.edges,
        from(driverNamed(p.layer, 'smooth'), 'value',
            glowRow(p, 'intensity')),
      ]);
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      await tabTo('fx-drives-$level-1');
      await press(LogicalKeyboardKey.enter);
      await press(LogicalKeyboardKey.home);
      await press(LogicalKeyboardKey.enter);
      expect(drives(level, 1), findsNothing);
      expect(on(ValueKey<String>('fx-card-$level')), isTrue,
          reason: 'the row went, and the keyboard stays in the card');

      await tabTo('fx-remove-$level');
      await press(LogicalKeyboardKey.enter);
      expect(driversOf(p.layer), isEmpty);
      expect(FocusManager.instance.primaryFocus, isA<ControlFocusNode>());
    });

    testWidgets("a row a driver's Source switches off dims as an effect's does",
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p);
      final level = driversOf(p.layer).single;
      await open(tester, level);
      Finder row(Object id, String param) =>
          find.byKey(ValueKey<String>('fx-row-$id-$param'));

      expect(await drawnBright(tester, row(p.glow, 'edge_width')), isFalse);
      expect(await drawnBright(tester, row(level, 'audio')), isFalse);
      expect(await drawnBright(tester, row(level, 'clip')), isFalse);

      final drivers = p.layer.getGraphDrivers();
      drivers.single
          .setValue(id: 'source', value: const BridgeEffectValue.choice(1));
      p.layer.setGraph(drivers: drivers, wiring: p.layer.getGraph().wiring);
      p.ui.model.refresh();
      await tester.pumpAndSettle();
      expect(await drawnBright(tester, row(level, 'audio')), isTrue);
      expect(await drawnBright(tester, row(level, 'clip')), isFalse);
    });

    testWidgets("a clip's drivers are its own, and their rows write to it",
        (tester) async {
      final p = freshProject();
      final comp = p.state.project!.newComposition(name: 'Scene');
      comp.addFootageLayer(
          footage: p.state.project!.importFootage(path: 'C:/clips/shot.mov'));
      final layer = comp.getLayers().single;
      final clip = layer.getClips().single.id;
      p.uiState.setSelectedComp(comp);
      p.uiState.selectTimelineClip(layer, clip);
      final _Rig q = (state: p.state, ui: p.uiState, layer: layer, glow: clip);
      await mount(tester, q);

      expect(p.uiState.addEffect(layer, 'oscillator', clip: clip), isTrue);
      await tester.pumpAndSettle();
      final worn = layer.forGraph(clip);
      expect(driversOf(layer), isEmpty);
      final driver = driversOf(worn).single;
      await open(tester, driver);
      expect(drives(driver), findsOneWidget);

      final first = worn.getGraphDrivers().single.getInfo().values;
      final row = find.byKey(ValueKey<String>('fx-float-$driver-maximum'));
      await tester.ensureVisible(row);
      await tester.drag(row, const Offset(30, 0));
      await tester.pumpAndSettle();
      expect(worn.getGraphDrivers().single.getInfo().values, isNot(first));
    });

    testWidgets('a level is read for the playhead, and holds under no motion',
        (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'oscillator');
      await mount(tester, p);
      final driver = driversOf(p.layer).single;
      double? shown() => tester
          .widgetList<HouseProgressBar>(find.descendant(
              of: find.byType(DriverLevelBar),
              matching: find.byType(HouseProgressBar)))
          .firstOrNull
          ?.fraction;
      Future<double> read(int frame) async => (await tester
              .runAsync(() => driverLevels(layer: p.layer, frame: frame)))!
          .firstWhere((l) => l.driver == driver)
          .fill;

      await settleFrb(tester, until: () => shown() != null);
      final resting = shown()!;
      expect(resting, await read(0));

      p.ui.playheadFrame.value = 7;
      final moved = await read(7);
      expect(moved, isNot(resting));
      await settleFrb(tester, until: () => shown() == moved);
      expect(shown(), moved);

      p.ui.playing.value = true;
      p.ui.playheadFrame.value = 0;
      await settleFrb(tester);
      expect(shown(), moved);
      p.ui.playing.value = false;
      await settleFrb(tester, until: () => shown() == resting);
      expect(shown(), resting);
    });

    testWidgets('the section holds at the narrowest panel', (tester) async {
      final p = rig();
      p.layer.addEffect(name: 'audio_level');
      await mount(tester, p, width: 200);
      final level = driversOf(p.layer).single;
      await open(tester, level);
      await pickRow(tester, level, 'Intensity');
      expect(tester.takeException(), isNull);
    });
  }, skip: !engineAvailable);
}
