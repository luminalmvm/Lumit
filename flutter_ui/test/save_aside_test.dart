import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/workspace.dart';

Future<int> _otherLumit((String, int) at) => Isolate.run(() async {
      final (path, owner) = at;
      besideOwner = owner;
      var kept = 0;
      for (var i = 0; i < 60; i++) {
        final text = jsonEncode({'from': owner, 'body': '$i' * 40000 * owner});
        try {
          if (await writeAside(File(path), text)) kept++;
        } on FileSystemException {
          continue;
        }
      }
      return kept;
    });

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

  test('two Lumits saving at once never leave half a file', () async {
    writeWhole(store, '{}');
    var writing = true;
    final both = Future.wait([
      _otherLumit((store.path, 1)),
      _otherLumit((store.path, 3)),
    ]).whenComplete(() => writing = false);
    var read = 0;
    while (writing) {
      try {
        jsonDecode(await store.readAsString());
        read++;
      } on FileSystemException {
        await Future<void>.delayed(const Duration(milliseconds: 1));
      }
    }
    expect((await both).every((kept) => kept > 0), isTrue);
    expect(read, greaterThan(0));
    jsonDecode(store.readAsStringSync());
    expect(files(), ['workspace.json']);
  });

  test('two windows saving at once keep both changes', () async {
    Workspace().save();
    final (one, two) = (Workspace()..load(), Workspace()..load());
    for (var i = 0; i < 20; i++) {
      one.paletteRecents
        ..clear()
        ..add('$i');
      two.sessions['p$i'] = SavedSession(frame: i);
      await Future.wait([one.saveAside(), two.saveAside()]);
      expect(recents(), contains('$i'));
      final j = jsonDecode(store.readAsStringSync()) as Map;
      expect((j['sessions'] as Map).keys, contains('p$i'));
    }
  });

  test('what a crash left beside the settings goes a day later', () {
    final names = ['workspace.json.7.aside', 'workspace.json.7.next'];
    for (final name in [...names, 'mine.7.aside']) {
      File('${folder.path}/$name')
        ..writeAsStringSync('')
        ..setLastModifiedSync(DateTime.now().subtract(const Duration(days: 2)));
    }
    File('${folder.path}/workspace.json.8.aside').writeAsStringSync('');
    Workspace().load();
    expect(files(), unorderedEquals(['mine.7.aside', 'workspace.json.8.aside']));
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
