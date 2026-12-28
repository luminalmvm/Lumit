import 'dart:io';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/gestures.dart' show kDoubleTapMinTime, kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/palettes_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/palettes.dart';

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
            globalPosition: Offset.zero));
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
          colours: [...own.colours, ...own.colours])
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

    await copyAgain('close');
    expect(await library(), hasLength(1));
    await copyAgain('both');
    expect((await library()).map((p) => p.palette.name), ['Scene', 'Scene 2']);
    await copyAgain('replace');
    expect((await library()).map((p) => p.palette.colours.length), [2, 2]);
    expect((await library()).first.path, kept.single.path);

    await tester.tap(find.byKey(const ValueKey('palettes-library')));
    await settleFrb(tester);
    await tester.tap(find.text('Scene'));
    await tester.pump(kDoubleTapMinTime);
    await tester.tap(find.text('Scene'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText).last, 'Dusk');
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await settleFrb(tester);
    final dusk = (await library()).first;
    expect(dusk.palette.name, 'Dusk');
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
}
