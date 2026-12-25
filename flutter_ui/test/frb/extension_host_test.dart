import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/extensions.dart';
import 'package:lumit_flutter/state/extension_host.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

import 'frb_test_support.dart';

const _still =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==';

class _Surface implements ExtensionSurface {
  @override
  void openShare({String? invite, String? relay}) {}

  @override
  Future<String?> shareNow({String? password}) async => null;

  @override
  Future<String?> chooseFolder() async => null;
}

class _LostShare implements Directory {
  int looks = 0;

  @override
  String get path => 'lost';

  @override
  Future<bool> exists() async => true;

  @override
  Stream<FileSystemEntity> list(
      {bool recursive = false, bool followLinks = true}) {
    looks++;
    return looks == 1
        ? const Stream.empty()
        : StreamController<FileSystemEntity>().stream;
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => super.noSuchMethod(invocation);
}

void main() {
  setUpAll(initEngineForTests);

  ({
    LumitState app,
    Directory folder,
    Future<void> Function(String) watch,
    List<Map<String, Object?>> said
  }) watching() {
    TestWidgetsFlutterBinding.ensureInitialized();
    final folder = Directory.systemTemp.createTempSync('lumit-watch');
    addTearDown(() => folder.deleteSync(recursive: true));
    final app = freshProject().state;
    final said = <Map<String, Object?>>[];
    final host = ExtensionHost(
      extension: const BridgeExtension(
        id: 'watcher',
        name: 'Watcher',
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
      app: app,
      surface: _Surface(),
      approvedFolders: {folder.path, 'lost'},
      onFoldersChanged: () {},
    )..post = said.add;
    addTearDown(host.dispose);
    return (
      app: app,
      folder: folder,
      said: said,
      watch: (path) => runZoned(
            () => host.handle({
              'id': 1,
              'method': 'import.watch',
              'params': {'folder': path},
            }),
            zoneSpecification: ZoneSpecification(
              createPeriodicTimer: (self, parent, zone, period, beat) =>
                  parent.createPeriodicTimer(
                      zone, const Duration(milliseconds: 10), beat),
            ),
          ),
    );
  }

  String still(Directory folder, String name) =>
      (File('${folder.path}${Platform.pathSeparator}$name')
            ..writeAsBytesSync(base64Decode(_still)))
          .path;

  Future<void> beats(bool Function() done) async {
    for (var i = 0; i < 300 && !done(); i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
  }

  test('a file that turns up while Lumit is busy is imported afterwards',
      () async {
    final p = watching();
    final items = p.app.project!.getItems().length;
    still(p.folder, 'before.png');
    await p.watch(p.folder.path);
    expect(p.said.single['ok'], isTrue);
    p.said.clear();

    p.app.busy.value = 'Busy';
    final path = still(p.folder, 'after.png');
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(p.said, isEmpty);

    p.app.busy.value = null;
    await beats(() => p.said.isNotEmpty);
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(p.said, [
      {
        'event': 'import.added',
        'data': {'path': path},
      },
    ]);
    expect(p.app.project!.getItems(), hasLength(items + 1));
  }, skip: !engineAvailable);

  test('a watched folder that stops answering holds nothing up', () async {
    final p = watching();
    final lost = _LostShare();
    await IOOverrides.runZoned(
      () => p.watch('lost'),
      createDirectory: (path) =>
          path == 'lost' ? lost : Zone.root.run(() => Directory(path)),
    );
    expect(p.said.single['ok'], isTrue);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    expect(lost.looks, 2);

    await p.watch(p.folder.path);
    p.said.clear();
    still(p.folder, 'after.png');
    await beats(() => p.said.isNotEmpty);
    expect(p.said.single['event'], 'import.added');
  }, skip: !engineAvailable);
}
