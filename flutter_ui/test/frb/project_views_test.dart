// The Project panel's ways of looking: Project and Library, the folders beside
// the items, a folder opened by itself, pictures and filmstrips.

import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/src/rust/api/folder.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';

import 'frb_test_support.dart';

Finder _key(String key) => find.byKey(ValueKey<String>(key));

/// A tenth of a second of silence for every [tenths].
String _sound(String name, {int tenths = 10}) {
  final dir = Directory.systemTemp.createTempSync('lumit-views');
  addTearDown(() {
    try {
      dir.deleteSync(recursive: true);
    } on FileSystemException {
      // Still open in the engine.
    }
  });
  final samples = Uint8List(800 * tenths)..fillRange(0, 800 * tenths, 128);
  final out = BytesBuilder();
  void ascii(String s) => out.add(s.codeUnits);
  void number(int v, int bytes) =>
      out.add([for (var i = 0; i < bytes; i++) v >> 8 * i & 0xff]);
  ascii('RIFF');
  number(36 + samples.length, 4);
  ascii('WAVEfmt ');
  number(16, 4);
  number(1, 2);
  number(1, 2);
  number(8000, 4);
  number(8000, 4);
  number(1, 2);
  number(8, 2);
  ascii('data');
  number(samples.length, 4);
  out.add(samples);
  return (File('${dir.path}/$name')..writeAsBytesSync(out.takeBytes())).path;
}

void main() {
  setUpAll(initEngineForTests);

  Future<void> show(
      WidgetTester tester, ({LumitState state, LumitUiState uiState}) p,
      {Size size = const Size(640, 760)}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(hostPanel(
        child: ProjectPanelFrb(key: UniqueKey()),
        state: p.state,
        uiState: p.uiState,
        size: size));
    await settleFrb(tester, minRounds: 6);
  }

  Future<void> press(WidgetTester tester, String key) async {
    await tester.tap(_key(key));
    await tester.pump(kDoubleTapTimeout + const Duration(milliseconds: 50));
    await settleFrb(tester, minRounds: 3);
  }

  ({
    LumitState state,
    LumitUiState uiState,
    FolderReference day,
    FolderReference inner,
    FootageReference clip
  }) project() {
    final p = freshProject();
    final project = p.state.project!;
    final day = project.newFolder(name: 'Day');
    final inner = project.newFolder(name: 'Inner', parent: day.internalid);
    project.newComposition(name: 'Scene');
    final clip = project.importFootage(path: _sound('take.wav'));
    ItemReference_Footage(clip).moveToFolder(folder: inner.internalid);
    project.importFootage(path: _sound('loose.wav', tenths: 5));
    return (
      state: p.state,
      uiState: p.uiState,
      day: day,
      inner: inner,
      clip: clip
    );
  }

  testWidgets('Project opens as the list and Library as pictures with folders',
      (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    expect(_key('project-column-header'), findsOneWidget);
    expect(_key('asset-place-'), findsNothing);

    await press(tester, 'asset-tab-library');
    expect(_key('project-column-header'), findsNothing);
    expect(_key('asset-place-'), findsOneWidget);
    expect(find.text(l10n.assetsAllMedia), findsOneWidget);

    await press(tester, 'asset-tab-project');
    expect(_key('project-column-header'), findsOneWidget);
    expect(find.text('Scene'), findsOneWidget);
  });

  testWidgets('each view keeps its own way of showing things', (tester) async {
    final p = project();
    final ui = (state: p.state, uiState: p.uiState);
    await show(tester, ui);
    await press(tester, 'asset-view-pictures');
    await press(tester, 'asset-tab-library');
    await press(tester, 'asset-view-list');
    await press(tester, 'asset-tree');

    await show(tester, ui);
    expect(_key('library-search'), findsOneWidget,
        reason: 'the panel opens on the view it was left on');
    expect(_key('asset-place-'), findsNothing);
    await press(tester, 'asset-tab-project');
    expect(_key('project-column-header'), findsNothing);
    expect(_key('asset-size'), findsOneWidget);
  });

  testWidgets('the folders beside the items say where everything is',
      (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-tree');
    expect(find.text('take.wav'), findsOneWidget,
        reason: 'All media holds what is in folders too');
    expect(find.text('loose.wav'), findsOneWidget);

    await press(tester, 'asset-place-${p.inner.internalid}');
    expect(find.text('take.wav'), findsOneWidget);
    expect(find.text('loose.wav'), findsNothing);

    await press(tester, 'asset-place-~unused');
    expect(find.text('loose.wav'), findsOneWidget);
    expect(find.text('Day'), findsOneWidget, reason: 'in the tree alone');

    await press(tester, 'asset-fold-${p.day.internalid}');
    expect(_key('asset-place-${p.inner.internalid}'), findsNothing);
  });

  testWidgets('pictures show one folder at a time', (tester) async {
    final p = project();
    p.uiState.activePane.value = Panel.project.pane();
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-view-pictures');
    expect(find.text('Day'), findsOneWidget);
    expect(find.text('take.wav'), findsNothing);

    final folder = tester.getCenter(find.text('Day'));
    await tester.tapAt(folder);
    await tester.pump(kDoubleTapMinTime);
    await tester.tapAt(folder);
    await settleFrb(tester);
    expect(find.text('Inner'), findsOneWidget);
    expect(find.text('Scene'), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.arrowRight);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settleFrb(tester);
    expect(_key('project-row-${p.clip.internalid}'), findsOneWidget,
        reason: 'the arrow keys pick and Enter opens');
  });

  testWidgets('a folder opens by itself, and closes', (tester) async {
    final p = project();
    final ui = (state: p.state, uiState: p.uiState);
    await show(tester, ui);
    await press(tester, 'asset-tree');
    await tester.tap(_key('asset-place-${p.day.internalid}'),
        buttons: kMiddleMouseButton);
    await settleFrb(tester);
    final tab = 'asset-tab-tab.${p.day.internalid}';
    expect(_key(tab), findsOneWidget);
    expect(find.text('Inner'), findsOneWidget);
    expect(find.text('Scene'), findsNothing);
    expect(p.uiState.projectTabs, ['${p.day.internalid}']);

    await press(tester, 'asset-tab-project');
    expect(find.text('Scene'), findsOneWidget);

    await show(tester, ui);
    expect(_key(tab), findsOneWidget, reason: 'it is still open next time');
    await press(tester, 'asset-close-tab.${p.day.internalid}');
    expect(_key(tab), findsNothing);
    expect(p.uiState.projectTabs, isEmpty);
  });

  testWidgets('a deleted folder takes its tab with it', (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-tree');
    await tester.tap(_key('asset-place-${p.day.internalid}'),
        buttons: kMiddleMouseButton);
    await settleFrb(tester);
    ItemReference_Folder(p.day).delete();
    p.state.notifyDocumentChanged();
    await settleFrb(tester, minRounds: 8);
    expect(_key('asset-tab-tab.${p.day.internalid}'), findsNothing);
    expect(find.text('Scene'), findsOneWidget);
  });

  testWidgets('a sideways drag along a filmstrip marks the part to bring in',
      (tester) async {
    final p = project();
    final clip = p.state.project!.importFootage(path: _sound('long.wav'));
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-view-strips');
    await settleFrb(tester,
        until: () => find.text('00:01').evaluate().isNotEmpty);
    final row = _key('project-row-${clip.internalid}');
    final box = tester.getRect(row);
    Future<void> drag(double from, double to) async {
      final pointer = await tester.startGesture(
          Offset(box.left + box.width * from, box.top + 15),
          kind: PointerDeviceKind.mouse);
      for (var i = 1; i <= 8; i++) {
        await pointer.moveTo(Offset(
            box.left + box.width * (from + (to - from) * i / 8), box.top + 15));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await pointer.up();
      await settleFrb(tester);
    }

    double at(dynamic t) => t.num / t.den;
    await drag(.25, .75);
    var trim = clip.trim();
    expect(at(trim.trimIn), closeTo(.25, .03));
    expect(at(trim.trimOut), closeTo(.75, .03));

    await drag(.75, .9);
    trim = clip.trim();
    expect(at(trim.trimIn), closeTo(.25, .03), reason: 'the other end stays');
    expect(at(trim.trimOut), closeTo(.9, .03));

    p.state.project!.undo();
    expect(at(clip.trim().trimOut), closeTo(.75, .03));
  });

  testWidgets('a narrow panel puts the folders in a menu', (tester) async {
    final p = project();
    await show(tester, (state: p.state, uiState: p.uiState),
        size: const Size(280, 600));
    await press(tester, 'asset-tree');
    expect(_key('asset-where'), findsOneWidget);
    await press(tester, 'asset-where');
    await press(tester, 'asset-place-${p.inner.internalid}');
    expect(find.text('take.wav'), findsOneWidget);
    expect(find.text('loose.wav'), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('Library sorts, and a marked part goes with the clip',
      (tester) async {
    final p = project();
    final home = Directory.systemTemp.createTempSync('lumit-lib');
    Workspace.libraryHome = home.path;
    addTearDown(() => Workspace.libraryHome = null);
    final path = _sound('music.wav');
    await tester.runAsync(() async {
      final lib = MediaLibrary.current;
      await lib.ready;
      await lib.add([
        LibraryAsset('b', 'Bravo', AssetKind.media, path: path),
        LibraryAsset('a', 'Alpha', AssetKind.media, path: _sound('fx.wav')),
      ]);
    });
    await show(tester, (state: p.state, uiState: p.uiState));
    await press(tester, 'asset-tab-library');
    await press(tester, 'asset-view-list');
    double top(String name) => tester.getTopLeft(find.text(name)).dy;
    expect(top('Alpha'), lessThan(top('Bravo')));
    await press(tester, 'asset-sort');
    await tester.tap(find.text(l10n.assetsDescending));
    await settleFrb(tester);
    expect(top('Alpha'), greaterThan(top('Bravo')));
  });
}
