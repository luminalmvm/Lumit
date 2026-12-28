import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/palettes_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/palettes.dart';

import 'frb_test_support.dart';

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
    addTearDown(() => tester
        .runAsync(() => deleteLibraryPalette(path: kept.single.path)));

    await tester.tap(find.byKey(const ValueKey('palettes-library')));
    await settleFrb(tester);
    await tester
        .tap(find.byKey(ValueKey('palette-colour-${kept.single.path}-0')));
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
