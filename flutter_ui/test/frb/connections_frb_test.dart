@Tags(['opens-project'])
library;

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:archive/archive.dart';
import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart' show LumitState;
import 'package:lumit_flutter/panels/project_panel_frb.dart';
import 'package:lumit_flutter/panels/timeline_drop.dart';
import 'package:lumit_flutter/shell/connection_question.dart';
import 'package:lumit_flutter/shell/resolve_project.dart';
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart';
import 'package:lumit_flutter/src/rust/api/extensions.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/state/extension_host.dart';
import 'package:lumit_flutter/state/file_dialogs.dart' show pickOtioToOpen;
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/theme.dart';

import 'frb_test_support.dart';

final class Touches extends IOOverrides {
  final paths = <String>[];

  @override
  File createFile(String path) {
    paths.add(path);
    return super.createFile(path);
  }

  @override
  Directory createDirectory(String path) {
    paths.add(path);
    return super.createDirectory(path);
  }

  Iterable<String> get away => paths.where((p) => p.contains('host.invalid'));
}

class NoSurface implements ExtensionSurface {
  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}

Future<String> projectWithFiles(
    WidgetTester tester, LumitState state, List<String> files) async {
  final folder = Directory.systemTemp.createTempSync('lumit-connections');
  addTearDown(() => folder.deleteSync(recursive: true));
  final empty = File('${folder.path}/empty.lum');
  await tester.runAsync(() => state.project!.save(path: empty.path));
  final zip = ZipDecoder().decodeBytes(empty.readAsBytesSync());
  final project = jsonDecode(utf8.decode(zip.findFile('project.json')!.content))
      as Map<String, dynamic>;
  project['items'] = [
    for (var i = 0; i < files.length; i++)
      {
        'Footage': {
          'id': '01900000-0000-7000-8000-${i.toString().padLeft(12, '0')}',
          'name': files[i].split(r'\').last,
          'media': {'relative_path': files[i]},
        }
      }
  ];
  zip.add(ArchiveFile.string('project.json', jsonEncode(project)));
  final file = File('${folder.path}/scene.lum');
  file.writeAsBytesSync(ZipEncoder().encodeBytes(zip));
  return file.path;
}

Future<void> openFiles(
    WidgetTester tester, LumitState state, String path) async {
  final before = state.project;
  unawaited(state.openProject(path, recover: false, ask: false));
  await settleFrb(tester, until: () => !identical(before, state.project));
  expect(identical(before, state.project), isFalse);
  state.previewReady();
  await settleFrb(tester);
}

void main() {
  setUpAll(initEngineForTests);

  testWidgets('Not now defers every computer until the project is opened again',
      (tester) async {
    final p = freshProject();
    const files = [
      r'\\other.invalid\shots\city.wav',
      r'\\cut.invalid\foley\bird.wav',
      r'\\CUT.invalid\music\title.wav',
    ];
    final path = await projectWithFiles(tester, p.state, files);
    final asked = <BridgeConnection>[];
    p.state.askConnection = (request) async {
      asked.add(request);
      return false;
    };
    await openFiles(tester, p.state, path);
    expect(asked.single.name, 'cut.invalid');
    expect(asked.single.count, 2);
    expect(asked.single.location, r'\\cut.invalid');
    unawaited(p.state.offerConnections());
    await settleFrb(tester);
    expect(asked, hasLength(1));
    final copy = File('${File(path).parent.path}/copy.lum');
    await tester.runAsync(() => p.state.project!.save(path: copy.path));
    final saved = ZipDecoder().decodeBytes(copy.readAsBytesSync());
    final json =
        jsonDecode(utf8.decode(saved.findFile('project.json')!.content));
    expect([
      for (final item in json['items'])
        item['Footage']['media']['relative_path']
    ], files);
    await p.state.newProject(ask: false, blank: true);
    await openFiles(tester, p.state, path);
    expect(asked, hasLength(2));
    expect(asked.last.name, 'cut.invalid');
  }, skip: !engineAvailable);

  testWidgets('a missing badge asks again and Connect loads the file in place',
      (tester) async {
    final p = freshProject();
    const file = r'\\stage.invalid\audio\rain.wav';
    await tester.runAsync(() => forgetComputer(name: 'stage.invalid'));
    addTearDown(() => forgetComputer(name: 'stage.invalid'));
    final path = await projectWithFiles(tester, p.state, [file]);
    File(silentWavFile()).copySync('${File(path).parent.path}/$file');
    await tester.pumpWidget(hostPanel(
      state: p.state,
      uiState: p.uiState,
      child: Builder(builder: (context) {
        p.state.askConnection = (request) => askConnection(context, request);
        return const ProjectPanelFrb();
      }),
    ));
    await openFiles(tester, p.state, path);
    final opened = p.state.project!;
    final item = (opened.getItems().single as ItemReference_Footage).field0;
    final badge = find.byKey(ValueKey('relink-${item.internalid}'));
    expect(badge, findsOneWidget);
    final later = find.byKey(const ValueKey('connection-later'));
    expect(later, findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settleFrb(tester);
    expect(later, findsNothing);
    expect(await tester.runAsync(item.getStatus), LumitMediaStatus.missing);
    await tester.tap(badge);
    await tester.pump(const Duration(milliseconds: 400));
    await settleFrb(tester, until: () => later.evaluate().isNotEmpty);
    expect(later, findsOneWidget);
    FocusManager.instance.primaryFocus!.nextFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await settleFrb(tester, until: () => badge.evaluate().isEmpty);
    expect(p.state.project, same(opened));
    expect(await tester.runAsync(item.getStatus), LumitMediaStatus.ready);
    expect(badge, findsNothing);
    expect(await tester.runAsync(knownComputers), contains('stage.invalid'));
  }, skip: !engineAvailable || Platform.isWindows);

  testWidgets('an imported file survives removal, save, reopen and relink',
      (tester) async {
    final p = freshProject();
    final project = p.state.project!;
    final folder = Directory.systemTemp.createTempSync('lumit-import');
    addTearDown(() => folder.deleteSync(recursive: true));
    final path = '${folder.path}/scene.lum';
    const file = r'\\archive.invalid\media\shot.wav';
    await tester.runAsync(() => pickedFiles(paths: [file]));
    addTearDown(() => forgetComputer(name: 'archive.invalid'));
    project.importFootage(path: file);
    await tester.runAsync(() => forgetComputer(name: 'archive.invalid'));
    await tester.runAsync(() => project.save(path: path));
    final requests = <BridgeConnection>[];
    p.state.askConnection = (request) async {
      requests.add(request);
      return false;
    };
    await p.state.newProject(ask: false, blank: true);
    await openFiles(tester, p.state, path);
    expect(requests.single.location, r'\\archive.invalid\media');
    final item = p.state.project!
        .getItems()
        .whereType<ItemReference_Footage>()
        .single
        .field0;
    final sound = File(silentWavFile())
        .copySync(folder.uri.resolve('local.wav').toFilePath());
    await tester.runAsync(() => item.relink(path: sound.path));
    await tester.runAsync(() => p.state.project!.save(path: path));
    await p.state.newProject(ask: false, blank: true);
    await openFiles(tester, p.state, path);
    expect(requests, hasLength(1));
    final again = p.state.project!
        .getItems()
        .whereType<ItemReference_Footage>()
        .single
        .field0;
    expect(await tester.runAsync(again.getStatus), LumitMediaStatus.ready);
  }, skip: !engineAvailable || Platform.isWindows);

  testWidgets('Settings removes a computer chosen in the file picker',
      (tester) async {
    final p = freshProject();
    final longName = [...List.filled(4, 'x' * 58), 'مثال'].join('.');
    await tester.runAsync(() => pickedFiles(paths: [
          r'\\Stage.invalid\footage\river.wav',
          r'\\STAGE.invalid\sound',
          '\\\\$longName\\footage\\river.wav',
        ]));
    addTearDown(() => forgetComputer(name: 'stage.invalid'));
    addTearDown(() => forgetComputer(name: longName));
    const size = Size(1200, 900);
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    late BuildContext host;
    await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        size: size,
        shape: ThemeShape.lantern,
        child: Builder(builder: (context) {
          host = context;
          return const SizedBox.expand();
        })));
    showSettingsWindowFrb(host);
    final remove = find.byKey(const ValueKey('forget-stage.invalid'));
    await settleFrb(tester, until: () => remove.evaluate().isNotEmpty);
    await tester.ensureVisible(remove);
    await tester.pumpAndSettle();
    await tester.tap(remove);
    await settleFrb(tester, until: () => remove.evaluate().isEmpty);
    expect(remove, findsNothing);
    expect(await tester.runAsync(knownComputers),
        isNot(contains('stage.invalid')));
    final longRow = find.byKey(ValueKey('forget-$longName'));
    await tester.ensureVisible(longRow);
    await tester.pumpAndSettle();
    await tester.tap(longRow);
    await settleFrb(tester, until: () => longRow.evaluate().isEmpty);
    expect(await tester.runAsync(knownComputers), isNot(contains(longName)));
  }, skip: !engineAvailable);

  testWidgets('a link cannot open or remember another computer',
      (tester) async {
    final p = freshProject();
    late BuildContext host;
    await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: Builder(builder: (context) {
          host = context;
          return const SizedBox.expand();
        })));
    final touches = Touches();
    for (final id in [null, '01900000-0000-7000-8000-000000000000']) {
      String? opened = 'waiting';
      unawaited(IOOverrides.runWithIOOverrides(
          () => locateResolveProject(p.state, r'\\host.invalid\s\a.lum', id,
                  context: host)
              .then((path) => opened = path),
          touches));
      final cancel = find.byKey(const ValueKey('resolve-project-missing-cancel'));
      await settleFrb(tester, until: () => cancel.evaluate().isNotEmpty);
      await tester.tap(cancel);
      await settleFrb(tester, until: () => opened == null);
      expect(opened, isNull);
    }
    expect(touches.away, isEmpty);
    expect(await tester.runAsync(knownComputers),
        isNot(contains('host.invalid')));
  }, skip: !engineAvailable);

  testWidgets('an extension cannot look for files on another computer',
      (tester) async {
    final p = freshProject();
    final replies = <Map<String, Object?>>[];
    final host = ExtensionHost(
      extension: const BridgeExtension(
        id: 'guard',
        name: 'Guard',
        version: '1',
        summary: '',
        author: '',
        homepage: '',
        folder: '',
        panel: true,
        entry: '',
        permissions: [BridgeExtensionPermission.import_],
        hosts: [],
        broken: false,
        effects: [],
        native: false,
      ),
      app: p.state,
      surface: NoSurface(),
      approvedFolders: {},
      onFoldersChanged: () {},
    )..post = replies.add;
    final touches = Touches();
    Future<void> ask(List<String> paths) async {
      replies.clear();
      unawaited(IOOverrides.runWithIOOverrides(
          () => host.handle({
                'id': 1,
                'method': 'import.files',
                'params': {'paths': paths},
              }),
          touches));
      await settleFrb(tester, until: () => replies.isNotEmpty);
    }

    const away = r'\\host.invalid\s\a.wav';
    await ask([away]);
    expect(replies.single['ok'], isFalse);
    await ask([away, silentWavFile(), 'missing.wav']);
    expect(replies.single['result'], {'imported': 1});
    expect(touches.away, isEmpty);
  }, skip: !engineAvailable);

  testWidgets('the library waits for a computer to be allowed', (tester) async {
    const away = r'\\host.invalid\s\a.wav';
    final home = Directory.systemTemp.createTempSync('lumit-library');
    final prior = Workspace.libraryHome;
    Workspace.libraryHome = home.path;
    final touches = Touches();
    IOOverrides.global = touches;
    addTearDown(() {
      IOOverrides.global = null;
      Workspace.libraryHome = prior;
      home.deleteSync(recursive: true);
      return forgetComputer(name: 'host.invalid');
    });
    final p = freshProject();
    late final MediaLibrary library;
    await tester.runAsync(() async {
      library = MediaLibrary.current;
      await library.add([
        LibraryAsset('file', 'Away', AssetKind.media, path: away),
        LibraryAsset('folder', 'Shared', AssetKind.external,
            path: r'\\host.invalid\s'),
      ]);
    });
    Future<void> look(List<String> at) async {
      await tester.pumpWidget(hostPanel(
          child: const ProjectPanelFrb(),
          state: p.state,
          uiState: p.uiState,
          size: const Size(800, 600)));
      await tester.tap(find.byKey(const ValueKey('asset-tab-library')));
      await settleFrb(tester);
      for (final name in at) {
        await tester.tap(find.text(name).first);
        await tester.pump(const Duration(milliseconds: 50));
        await tester.tap(find.text(name).first);
        await settleFrb(tester);
      }
      await tester.pumpWidget(const SizedBox());
    }

    await look(['Away', 'Shared']);
    Object? refused;
    await tester.runAsync(() async {
      try {
        await library.copy(away);
      } on FileSystemException catch (e) {
        refused = e;
      }
    });
    expect(refused, isNotNull);
    expect(touches.away, isEmpty);
    expect(await tester.runAsync(knownComputers),
        isNot(contains('host.invalid')));
    await tester.runAsync(() => pickedFiles(paths: [away]));
    await look(const []);
    expect(touches.away, isNotEmpty);
  }, skip: !engineAvailable || Platform.isWindows);

  testWidgets('a file dropped on the timeline counts as chosen',
      (tester) async {
    final p = freshProject();
    const away = r'\\drop.invalid\s\a.wav';
    addTearDown(() => forgetComputer(name: 'drop.invalid'));
    Object? dropped;
    await tester.pumpWidget(hostPanel(
        state: p.state,
        uiState: p.uiState,
        child: TimelineDropTarget(
            onWillAcceptWithDetails: (_) => true,
            onMove: (_) {},
            onLeave: (_) {},
            onAcceptWithDetails: (d) => dropped = d.data,
            builder: (_, __, ___) => const SizedBox.expand())));
    tester.widget<DropTarget>(find.byType(DropTarget)).onDragDone!(
        DropDoneDetails(
            files: [DropItemFile(away)],
            localPosition: Offset.zero,
            globalPosition: tester.getCenter(find.byType(DropTarget))));
    await settleFrb(tester, until: () => dropped != null);
    expect((dropped! as TimelineFiles).paths, [away]);
    expect(await tester.runAsync(knownComputers), contains('drop.invalid'));
  }, skip: !engineAvailable);

  testWidgets('a timeline picked from another computer allows it',
      (tester) async {
    freshProject();
    const away = r'\\edit.invalid\s\cut.otio';
    await tester.runAsync(() => forgetComputer(name: 'edit.invalid'));
    addTearDown(() => forgetComputer(name: 'edit.invalid'));
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        const MethodChannel('plugins.flutter.io/file_selector'),
        (_) async => [away]);
    expect(await tester.runAsync(pickOtioToOpen), away);
    expect(await tester.runAsync(knownComputers), contains('edit.invalid'));
  }, skip: !engineAvailable);
}
