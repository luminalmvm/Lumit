import 'dart:io';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/gestures.dart' show kDoubleTapMinTime, kSecondaryButton;
import 'package:flutter/services.dart' show SystemChannels;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:uuid/uuid.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/animation_lane_controls.dart';
import 'package:lumit_flutter/panels/animation_lanes.dart';
import 'package:lumit_flutter/panels/graph_channels.dart';
import 'package:lumit_flutter/panels/palettes_panel_frb.dart';
import 'package:lumit_flutter/panels/layer_fold_frb.dart' show effectPath;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/palettes.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/state/palettes.dart';

import 'frb_test_support.dart';

void _ppm(File file) => file.writeAsBytesSync([
      ...'P6 64 64 255\n'.codeUnits,
      for (var i = 0; i < 64 * 64; i++)
        ...(i < 64 * 4 ? const [40, 200, 60] : const [20, 30, 90]),
    ]);

void main() {
  setUpAll(initEngineForTests);

  testWidgets(
      'a palette taken from the frame and the composition reaches the library and the picker',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    comp.addSolidLayer();
    p.uiState.setSelectedComp(comp);
    await tester.pumpWidget(hostPanel(
      child: const PalettesPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await settleFrb(tester);

    final dir = Directory.systemTemp.createTempSync('palette-drop');
    addTearDown(() => dir.deleteSync(recursive: true));
    final picture = File('${dir.path}/Harbour.ppm');
    _ppm(picture);
    tester.widget<DropTarget>(find.byType(DropTarget)).onDragDone!(
        DropDoneDetails(
            files: [DropItemFile(picture.path)],
            localPosition: Offset.zero,
            globalPosition: tester.getCenter(find.byType(DropTarget))));
    await settleFrb(tester, until: () => project.projectPalettes().length == 1);
    final dropped = project.projectPalettes().single;
    expect(dropped.name, 'Harbour');
    expect(dropped.colours, hasLength(2));
    expect(dropped.colours.last.g, greaterThan(0.7));
    project.setProjectPalettes(palettes: []);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);

    await tester.tap(find.byKey(const ValueKey('palettes-composition')));
    await settleFrb(tester, until: () => project.projectPalettes().length == 1);
    await tester.tap(find.byKey(const ValueKey('palettes-frame')));
    await settleFrb(tester, until: () => project.projectPalettes().length == 2);
    final [set, seen] = project.projectPalettes();
    expect(set.name, 'Scene');
    expect(set.colours, hasLength(1));
    expect(seen.colours, hasLength(1));
    expect(seen.colours.single.r, closeTo(set.colours.single.r, 0.01));
    expect(seen.colours.single.g, closeTo(set.colours.single.g, 0.01));
    expect(seen.colours.single.b, closeTo(set.colours.single.b, 0.01));

    await tester.tap(find.text('Scene'), buttons: kSecondaryButton);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('palette-menu-move')));
    await settleFrb(tester, until: () => project.projectPalettes().length == 1);
    expect(project.projectPalettes().single.id, seen.id);
    final kept = (await tester.runAsync(listLibraryPalettes))!;
    expect(kept.single.palette.name, 'Scene');
    expect(kept.single.path, endsWith('Scene.lumprop'));
    Future<List<BridgeLibraryPalette>> library() async =>
        (await tester.runAsync(listLibraryPalettes))!;
    addTearDown(() => tester.runAsync(() async {
          for (final palette in await listLibraryPalettes()) {
            await deleteLibraryPalette(path: palette.path);
          }
        }));

    final own = project.projectPalettes().single;
    project.setProjectPalettes(palettes: [
      BridgePalette(
          id: own.id,
          name: 'Scene',
          colours: [...own.colours, ...own.colours],
          board: const [])
    ]);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);
    Future<void> copyAgain(String answer) async {
      await tester.tap(find.text('Scene'), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('palette-menu-copy')));
      final button = find.byKey(ValueKey('same-palette-$answer'));
      await settleFrb(tester, until: () => button.evaluate().isNotEmpty);
      await tester.tap(button);
      await settleFrb(tester);
    }

    Future<void> settleLibrary(
        Object? Function(BridgeLibraryPalette) read, List<Object?> want) async {
      for (var i = 0; i < 100; i++) {
        if (listEquals((await library()).map(read).toList(), want)) return;
        await settleFrb(tester);
      }
      expect((await library()).map(read), want);
    }

    await copyAgain('close');
    expect(await library(), hasLength(1));
    await copyAgain('both');
    await settleLibrary((p) => p.palette.name, ['Scene', 'Scene 2']);
    await copyAgain('replace');
    await settleLibrary((p) => p.palette.colours.length, [2, 2]);
    expect((await library()).first.path, kept.single.path);

    await tester.tap(find.byKey(const ValueKey('palettes-library')));
    await settleFrb(tester);
    await tester.tap(find.text('Scene'));
    await tester.pump(kDoubleTapMinTime);
    await tester.tap(find.text('Scene'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).last, 'Dusk');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await settleLibrary((p) => p.palette.name, ['Dusk', 'Scene 2']);
    await settleFrb(tester);
    final dusk = (await library()).first;
    expect(dusk.path, endsWith('Dusk.lumprop'));
    await tester.tap(find.byKey(ValueKey('palette-colour-${dusk.path}-0')));
    await settleFrb(tester,
        until: () => find
            .byKey(const Key('colour-picker-palette-0'))
            .evaluate()
            .isNotEmpty);
    expect(find.byKey(const Key('colour-picker-palette')), findsOneWidget);
    expect(find.byKey(const Key('colour-picker-palette-0')), findsOneWidget);
    await tester.tap(find.byKey(const Key('colour-picker-cancel')));
    await tester.pumpAndSettle();
  }, skip: !engineAvailable);

  testWidgets('using a palette gives a colour to the selected property',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    layer.addEffect(name: 'fill');
    project.setProjectPalettes(palettes: [
      freshPalette('Brand', const [
        BridgeSwatch(r: 1, g: 0, b: 0, a: 1, name: ''),
        BridgeSwatch(r: 0, g: 0, b: 1, a: 1, name: ''),
      ])
    ]);
    final id = project.projectPalettes().single.id;
    p.uiState.setSelectedComp(comp);
    p.uiState.workspace.paletteUse = true;
    addTearDown(() => p.uiState.workspace.paletteUse = false);
    await tester.pumpWidget(hostPanel(
      child: const PalettesPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await settleFrb(tester);

    BridgeColour fill() => (layer.getEffects().single.getValue(id: 'colour')
            as BridgeEffectValue_Colour)
        .field0;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform, (_) async => null);
    addTearDown(() => tester.binding.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, null));
    final tile = find.byKey(ValueKey('palette-use-$id-0'));
    Future<void> clickOnce() async {
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 350)));
      await tester.tap(tile);
    }

    await clickOnce();
    await settleFrb(tester);
    expect(fill().g, const BridgeScalar.static_(1));

    final effect = p.uiState.model.layers.first.info.effects
        .firstWhere((e) => e.name == 'fill');
    p.uiState.selectedProperties.value = [
      '${effectPath(layer.internallayerId.toString(), effect.id.toString())}/colour'
    ];
    await clickOnce();
    await settleFrb(tester);
    expect(fill().r, const BridgeScalar.static_(1));
    expect(fill().g, const BridgeScalar.static_(0));

    BridgeKeyframe key(int second, double value) => BridgeKeyframe(
          time: BridgeRational(num: second, den: 1),
          value: value,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        );
    final stack = layer.getEffects();
    stack.single.setValue(
        id: 'colour',
        value: BridgeEffectValue.colour(BridgeColour(
          r: BridgeScalar.keyframed([key(0, 0.5), key(2, 0.5)]),
          g: const BridgeScalar.static_(0.5),
          b: const BridgeScalar.static_(0.5),
          a: const BridgeScalar.static_(1),
        )));
    layer.setEffects(effects: stack);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);
    await clickOnce();
    await settleFrb(tester);
    List<double> values(BridgeScalar scalar) =>
        [for (final k in (scalar as BridgeScalar_Keyframed).field0) k.value];
    expect(values(fill().r), [1, 0.5]);
    expect(values(fill().g), [0, 0.5]);
    expect(values(fill().b), [0, 0.5]);

    final again = layer.getEffects();
    again.single.setValue(
        id: 'colour',
        value: const BridgeEffectValue.colour(BridgeColour(
          r: BridgeScalar.static_(0.5),
          g: BridgeScalar.static_(0.5),
          b: BridgeScalar.static_(0.5),
          a: BridgeScalar.static_(1),
        )));
    layer.setEffects(effects: again);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);
    await clickOnce();
    await tester.tap(tile);
    await settleFrb(tester);
    final linked = BridgeColourSpot(owner: effect.id, slot: 'colour');
    expect(layer.colourLink(spot: linked)?.palette, id);
    final held = project.projectPalettes().single;
    project.setProjectPalettes(palettes: [
      held.replacedBy(const [
        BridgeSwatch(r: 0, g: 1, b: 0, a: 1, name: ''),
        BridgeSwatch(r: 0, g: 0, b: 1, a: 1, name: ''),
      ])
    ]);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);
    expect(fill().r, const BridgeScalar.static_(0));
    expect(fill().g, const BridgeScalar.static_(1));

    final path =
        '${effectPath(layer.internallayerId.toString(), effect.id.toString())}/colour';
    final lane = UuidValue.fromString(const Uuid().v4());
    expect(
        changeLanes(p.uiState, path, (lanes, c) {
          if (colourPartOf(c) == null) return;
          lanes.add(BridgeAnimationLane(
              id: lane,
              name: '',
              enabled: true,
              linked: false,
              blend: BridgeLaneBlend.multiply,
              value: const BridgeScalar.static_(0),
              weight: const BridgeScalar.static_(50)));
        }),
        isTrue);
    p.uiState.selectedProperties.value = ['$path/lane/$lane/value'];
    await settleFrb(tester);
    await clickOnce();
    await settleFrb(tester);
    double laneAt(BridgeScalar s) =>
        (s.lanes.single.value as BridgeScalar_Static).field0;
    expect([laneAt(fill().r), laneAt(fill().g)], [0, 100]);
    expect(fill().g.baseCurve, const BridgeScalar.static_(1));
    expect(layer.colourLink(spot: linked)?.palette, id);
    p.uiState.selectedProperties.value = [path];

    final before = tester.getSize(tile);
    final seam = find.byWidgetPredicate((w) =>
        w.key is ValueKey<String> &&
        RegExp(r'^board-(row|column)-').hasMatch((w.key! as ValueKey<String>).value));
    await tester.drag(seam.first, const Offset(40, 40));
    await settleFrb(tester);
    expect(tester.getSize(tile), isNot(before));
    expect(project.projectPalettes().single.board, isNotEmpty);
  }, skip: !engineAvailable);

  testWidgets('a double click on a palette colour is one undo step',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final comp = project.newComposition(name: 'Scene');
    comp.addSolidLayer();
    final layer = comp.getLayers().single;
    project.setProjectPalettes(palettes: [
      freshPalette('Brand',
          const [BridgeSwatch(r: 1, g: 0, b: 0, a: 1, name: '')])
    ]);
    final id = project.projectPalettes().single.id;
    p.uiState.setSelectedComp(comp);
    p.uiState.setSelection([layer]);
    p.uiState.workspace.paletteUse = true;
    addTearDown(() => p.uiState.workspace.paletteUse = false);
    await tester.pumpWidget(hostPanel(
      child: const PalettesPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await settleFrb(tester);

    BridgeScalar green() =>
        p.uiState.model.layers.single.info.transform.ownColour!.g;
    bool linked() =>
        layer
            .colourLink(
                spot: BridgeColourSpot(
                    owner: layer.internallayerId, slot: 'fill'))
            ?.palette ==
        id;
    Future<void> doubleClick() async {
      await tester.runAsync(
          () => Future<void>.delayed(const Duration(milliseconds: 350)));
      final tile = find.byKey(ValueKey('palette-use-$id-0'));
      await tester.tap(tile);
      await tester.tap(tile);
      await settleFrb(tester);
    }

    Future<void> undo() async {
      p.state.undo();
      await settleFrb(tester);
    }

    final was = green();
    await doubleClick();
    expect(linked(), isTrue);
    expect(green(), const BridgeScalar.static_(0));
    await doubleClick();
    expect(linked(), isTrue);
    expect(p.state.notice.value, isNull);
    await undo();
    expect(linked(), isFalse);
    expect(green(), was);

    BridgeKeyframe key(int second) => BridgeKeyframe(
          time: BridgeRational(num: second, den: 1),
          value: 0.5,
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        );
    layer.setTransforms(props: const [
      BridgeTransformProp.ownColourG
    ], values: [
      BridgeScalar.keyframed([key(0), key(2)])
    ]);
    p.state.notifyDocumentChanged();
    await settleFrb(tester);
    await doubleClick();
    expect(linked(), isFalse);
    expect(p.state.notice.value?.message, l10n.paletteNotLinked);
    expect([
      for (final k in (green() as BridgeScalar_Keyframed).field0) k.value
    ], [0, 0.5]);
  }, skip: !engineAvailable);

  testWidgets('a full palette keeps its colours when another is dropped on it',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    const red = BridgeSwatch(r: 1, g: 0, b: 0, a: 1, name: '');
    const blue = BridgeSwatch(r: 0, g: 0, b: 1, a: 1, name: '');
    project.setProjectPalettes(palettes: [
      freshPalette('Spare', const [red]),
      freshPalette('Full', List.filled(64, blue)),
      freshPalette('Room', const [blue]),
    ]);
    final [spare, full, room] = project.projectPalettes();
    p.uiState.workspace.paletteUse = false;
    await tester.pumpWidget(hostPanel(
      child: const PalettesPanelFrb(),
      state: p.state,
      uiState: p.uiState,
    ));
    await settleFrb(tester);
    Offset chip(BridgePalette palette) => tester
        .getCenter(find.byKey(ValueKey('palette-colour-${palette.id}-0')));
    Future<void> dropOn(BridgePalette onto) async {
      final from = chip(spare), to = chip(onto);
      final drag = await tester.startGesture(from);
      await drag.moveTo(Offset.lerp(from, to, 0.5)!);
      await tester.pump();
      await drag.moveTo(to);
      await tester.pump();
      await drag.up();
      await settleFrb(tester);
    }

    await dropOn(full);
    await dropOn(room);
    final [_, stillFull, grown] = project.projectPalettes();
    expect(stillFull.colours, full.colours);
    expect([for (final c in grown.colours) c.r], [1, 0]);
  }, skip: !engineAvailable);
}
