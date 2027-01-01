import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:isolate';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/platform.dart';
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

String Function() _reading((String, int, SendPort) of) => () {
      final (path, ms, open) = of;
      final file = File(path).openSync();
      open.send(null);
      sleep(Duration(milliseconds: ms));
      final text = utf8.decode(file.readSync(file.lengthSync()));
      file.closeSync();
      return text;
    };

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

  Workspace opened() {
    Workspace().save();
    return Workspace.open();
  }

  test('a session is saved without the window waiting', () async {
    final w = opened();
    w.paletteRecents.add('One');
    final done = w.save();
    expect(recents(), isEmpty, reason: 'the call came back before the write');
    await done;
    expect(recents(), ['One']);
    expect(files(), ['workspace.json']);
  });

  test('a newer save is never replaced by an older one', () async {
    final w = opened();
    for (var i = 0; i < 40; i++) {
      w.paletteRecents
        ..clear()
        ..add('older $i');
      final older = w.save();
      await Future<void>.delayed(Duration(microseconds: i * 200));
      w.paletteRecents
        ..clear()
        ..add('newer $i');
      await w.save();
      expect(recents(), ['newer $i']);
      await older;
      expect(recents(), ['newer $i']);
    }
    expect(files(), ['workspace.json']);
  });

  test('saves at once finish in order', () async {
    final w = opened();
    final all = <Future<void>>[];
    for (var i = 0; i < 10; i++) {
      w.paletteRecents
        ..clear()
        ..add('$i');
      all.add(w.save());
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
    final w = Workspace.open();
    await w.save();
    final file = jsonDecode(store.readAsStringSync()) as Map<String, dynamic>;
    store.writeAsStringSync(jsonEncode({...file, 'share_usage': false}));
    w.paletteRecents.add('One');
    await w.save();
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
    final (one, two) = (Workspace.open(), Workspace.open());
    for (var i = 0; i < 20; i++) {
      one.paletteRecents
        ..clear()
        ..add('$i');
      two.sessions['p$i'] = SavedSession(frame: i);
      await Future.wait([one.save(), two.save()]);
      expect(recents(), contains('$i'));
      final j = jsonDecode(store.readAsStringSync()) as Map;
      expect((j['sessions'] as Map).keys, contains('p$i'));
    }
  });

  test('a save waits for a window that is slow to write', () async {
    final w = opened();
    final lock = File('${store.path}.lock')..createSync();
    final other = jsonDecode(store.readAsStringSync()) as Map;
    w.paletteRecents.add('One');
    final done = w.save();
    await Future<void>.delayed(const Duration(milliseconds: 800));
    other['sessions'] = {'p': SavedSession(frame: 1).toJson()};
    store.writeAsStringSync(jsonEncode(other));
    lock.deleteSync();
    await done;
    expect(recents(), ['One']);
    final j = jsonDecode(store.readAsStringSync()) as Map;
    expect((j['sessions'] as Map).keys, ['p']);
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

  test('a lock a crash left never holds up a save for good', () async {
    final w = opened();
    final lock = File('${store.path}.lock')
      ..createSync()
      ..setLastModifiedSync(DateTime.now().subtract(const Duration(seconds: 9)));
    w.paletteRecents.add('One');
    await w.save();
    expect(recents(), ['One']);
    lock
      ..createSync()
      ..setLastModifiedSync(DateTime.now().subtract(const Duration(minutes: 1)));
    await w.save();
    expect(files(), ['workspace.json']);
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
    final w = Workspace.open()..paletteRecents.add('One');
    await w.save();
    expect(recents(), ['One']);
  });

  test('quitting straight after a command keeps it', () async {
    final w = opened();
    w.noteCommandRun('One');
    await w.flushSession();
    expect(recents(), ['One']);
  });

  Future<Future<String>> readFor(int ms) async {
    final open = ReceivePort();
    final read = Isolate.run(_reading((store.path, ms, open.sendPort)));
    await open.first;
    return read;
  }

  test('a save waits for whoever is reading the settings', () async {
    final w = opened();
    final was = store.readAsStringSync();
    var read = await readFor(60);
    w.paletteRecents.add('One');
    await w.save();
    expect(await read, was);
    expect(recents(), ['One']);

    final then = store.readAsStringSync();
    read = await readFor(60);
    w.paletteRecents.add('Two');
    await w.save();
    expect(await read, then);
    expect(recents(), ['One', 'Two']);
    expect(files(), ['workspace.json']);
  });

  test('a delete waits for whoever is reading the file', () async {
    store.writeAsStringSync('old');
    final read = await readFor(60);
    deleteWhole(store);
    expect(store.existsSync(), isFalse);
    expect(await read, 'old');
    deleteWhole(store);
  });

  test('a save that is never let through is made at quitting', () async {
    final w = opened();
    final was = store.readAsStringSync();
    final read = await readFor(1100);
    w.paletteRecents.add('One');
    await w.save();
    expect(store.readAsStringSync(), was);
    expect(files(), ['workspace.json']);
    await w.flushSession();
    expect(recents(), ['One']);
    expect(await read, was);
    expect(files(), ['workspace.json']);
  }, skip: Platform.isWindows ? false : 'only Windows refuses');

  test('a save that failed is made at quitting', () async {
    final w = opened();
    final blocked = Directory('${store.path}.$pid.next')..createSync();
    w.paletteRecents.add('One');
    await w.save();
    expect(recents(), isEmpty);
    blocked.deleteSync();
    await w.flushSession();
    expect(recents(), ['One']);
  });

  test('settings that can\'t be read yet are neither reset nor lost', () {
    (Workspace()..paletteRecents.add('One')).save();
    final held = store.openSync(mode: FileMode.append)..lockSync();
    final w = Workspace()..load();
    expect(w.paletteRecents, isEmpty);
    held
      ..unlockSync()
      ..closeSync();
    expect(files(), ['workspace.json']);
    w.save();
    expect(recents(), ['One']);
  }, skip: Platform.isWindows ? false : 'only Windows refuses');

  test('settings still being written are read once they are whole', () async {
    (Workspace()..paletteRecents.add('One')).save();
    final path = store.path;
    final text = store.readAsStringSync();
    store.writeAsStringSync(text.substring(0, 40));
    final rest = Isolate.run(() {
      sleep(const Duration(milliseconds: 60));
      File(path).writeAsStringSync(text);
    });
    await Future<void>.delayed(const Duration(milliseconds: 20));
    final w = Workspace()..load();
    expect(w.paletteRecents, ['One']);
    expect(files(), ['workspace.json']);
    await rest;
  }, skip: Platform.isWindows ? false : 'only Windows writes straight in');

  test('damaged settings are kept beside and saved over', () {
    store.writeAsBytesSync([0xff, 0xfe, 0x7b, 0x22]);
    final w = Workspace()..load();
    expect(files(), unorderedEquals(['workspace.json', 'workspace.json.bad']));
    w
      ..paletteRecents.add('One')
      ..save();
    expect(recents(), ['One']);
  });
}
