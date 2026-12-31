import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/workspace.dart';

void main() {
  late Directory folder;
  late File store;

  setUp(() {
    folder = Directory.systemTemp.createTempSync('lumit-aside');
    store = File('${folder.path}/workspace.json');
    Workspace.storeOverride = store.path;
  });
  tearDown(() {
    Workspace.storeOverride = null;
    folder.deleteSync(recursive: true);
  });

  List<String> recents() =>
      ((jsonDecode(store.readAsStringSync()) as Map)['palette_recents'] as List)
          .cast();
  List<String> files() => [
        for (final f in folder.listSync().whereType<File>())
          f.uri.pathSegments.last,
      ];

  test('a session is saved without the window waiting', () async {
    final w = Workspace()..save();
    w.paletteRecents.add('One');
    final done = w.saveAside();
    expect(recents(), isEmpty, reason: 'the call came back before the write');
    await done;
    expect(recents(), ['One']);
    expect(files(), ['workspace.json']);
  });

  test('a newer save is never replaced by an older one', () async {
    final w = Workspace()..save();
    for (var i = 0; i < 40; i++) {
      w.paletteRecents
        ..clear()
        ..add('older $i');
      final older = w.saveAside();
      await Future<void>.delayed(Duration(microseconds: i * 200));
      w.paletteRecents
        ..clear()
        ..add('newer $i');
      w.save();
      expect(recents(), ['newer $i']);
      await older;
      expect(recents(), ['newer $i']);
    }
    expect(files(), ['workspace.json']);
  });

  test('saves at once finish in order', () async {
    final w = Workspace()..save();
    final all = <Future<void>>[];
    for (var i = 0; i < 10; i++) {
      w.paletteRecents
        ..clear()
        ..add('$i');
      all.add(w.saveAside());
    }
    await Future.wait(all);
    expect(recents(), ['9']);
    expect(files(), ['workspace.json']);
  });

  test('a save still waiting its turn never replaces a newer one', () async {
    final counts = File('${folder.path}/counts.json');
    final first = writeAside(counts, 'first');
    final waiting = writeAside(counts, 'waiting');
    writeWhole(counts, 'newest');
    expect(await first, isFalse);
    expect(await waiting, isFalse);
    expect(counts.readAsStringSync(), 'newest');
    expect(files(), ['counts.json']);
  });

  test("another window's change is kept", () async {
    final w = Workspace()..load();
    w.save();
    final file = jsonDecode(store.readAsStringSync()) as Map<String, dynamic>;
    store.writeAsStringSync(jsonEncode({...file, 'share_usage': false}));
    w.paletteRecents.add('One');
    await w.saveAside();
    expect(recents(), ['One']);
    expect((jsonDecode(store.readAsStringSync()) as Map)['share_usage'], false);
  });

  test('a deleted file stays deleted', () async {
    for (var i = 0; i < 20; i++) {
      final counts = File('${folder.path}/counts.json')
        ..writeAsStringSync('old');
      final done = writeAside(counts, 'new');
      await Future<void>.delayed(Duration(microseconds: i * 200));
      deleteWhole(counts);
      await done;
      expect(counts.existsSync(), isFalse);
    }
  });

  test('a first save makes the folder', () async {
    Workspace.storeOverride = '${folder.path}/new/workspace.json';
    store = Workspace.storeFile();
    final w = Workspace()..paletteRecents.add('One');
    await w.saveAside();
    expect(recents(), ['One']);
  });

  test('quitting straight after a command keeps it', () {
    final w = Workspace()..save();
    w.noteCommandRun('One');
    w.flushSession();
    expect(recents(), ['One']);
  });
}
