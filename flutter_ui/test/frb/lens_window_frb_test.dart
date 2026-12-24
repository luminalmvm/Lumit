import 'dart:io' show File;

import 'package:flutter/gestures.dart' show kSecondaryButton;
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/lens_window.dart';
import 'package:lumit_flutter/src/rust/api/lens.dart';

import 'frb_test_support.dart';

void main() {
  setUpAll(initEngineForTests);

  testWidgets("the open lens's own menu keeps its edits", (tester) async {
    tester.view
      ..physicalSize = const Size(1200, 900)
      ..devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final p = freshProject();
    LensChoice? chosen;
    late BuildContext context;
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      size: const Size(1200, 900),
      child: Builder(builder: (c) {
        context = c;
        return const SizedBox.expand();
      }),
    ));
    Finder key(String of) => find.byKey(ValueKey(of));
    Future<void> open() async {
      pickLens(context: context, kept: null, model: 0, fstop: null)
          .then((c) => chosen = c);
      await tester.pumpAndSettle();
    }

    Future<void> menu(String entry, String row) async {
      await tester.tap(key('lens-entry-$entry'), buttons: kSecondaryButton);
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(ValueKey<String>('lens-menu-$row')));
      await tester.pumpAndSettle();
    }

    Future<void> addSurface() async {
      await tester.drag(find.byType(ListView).last, const Offset(0, -2000));
      await tester.pumpAndSettle();
      await tester.tap(key('lens-add-surface'));
      await tester.pumpAndSettle();
    }

    Future<void> saved(bool Function() until) =>
        settleFrb(tester, until: until, maxRounds: 250);

    final rows = libraryLens(index: 0)!.rows.length;
    await open();
    await addSurface();
    await menu('lib:0', 'use');
    expect(chosen!.lens!.rows, hasLength(rows + 1));

    await open();
    final had = {for (final f in userLenses()) f.path};
    await tester.tap(key('lens-save'));
    await saved(() => userLenses().length > had.length);
    final path = userLenses().firstWhere((f) => !had.contains(f.path)).path;
    addTearDown(() => File(path).deleteSync());
    await saved(() => key('lens-entry-file:$path').evaluate().isNotEmpty);
    await addSurface();
    await menu('file:$path', 'rename');
    await tester.enterText(key('theme-name-field'), 'Mine');
    await tester.tap(key('theme-name-ok'));
    await saved(() => userLenses().any((f) => f.name == 'Mine'));
    await tester.pumpAndSettle();
    await tester.tap(key('lens-use'));
    await tester.pumpAndSettle();
    expect(chosen!.lens!.name, 'Mine');
    expect(chosen!.lens!.rows, hasLength(rows + 1));

    chosen = null;
    await open();
    final mine = userLenses().firstWhere((f) => f.name == 'Mine').path;
    File(mine).writeAsStringSync('not a lens');
    await menu('file:$mine', 'use');
    await saved(() => find.text(l10n.lensNotALens).evaluate().isNotEmpty);
    expect(chosen, isNull);
  });
}
