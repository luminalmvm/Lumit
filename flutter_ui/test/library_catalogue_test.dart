import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/media_library.dart';
import 'package:lumit_flutter/state/workspace.dart';

void main() {
  late Directory home;

  setUp(() async {
    home = await Directory.systemTemp.createTemp('lumit-catalogue-');
    final prior = Workspace.libraryHome;
    Workspace.libraryHome = home.path;
    addTearDown(() async {
      Workspace.libraryHome = prior;
      await home.delete(recursive: true);
    });
  });

  MediaLibrary another() {
    Workspace.libraryHome = '${home.path}/elsewhere';
    MediaLibrary.current;
    Workspace.libraryHome = home.path;
    return MediaLibrary.current;
  }

  LibraryAsset media(String id) =>
      LibraryAsset(id, id, AssetKind.media, path: '/$id.png');

  File catalogue() => File('${MediaLibrary.current.root}/catalog.json');

  test('an entry this version cannot read is kept, and the rest still load',
      () async {
    await MediaLibrary.current.add([media('a')]);
    const strange = {'id': 'z', 'name': 'Z', 'kind': 'hologram', 'depth': 3};
    final list = jsonDecode(await catalogue().readAsString()) as List;
    await catalogue().writeAsString(jsonEncode([...list, strange]));

    final library = another();
    await library.ready;
    expect(library.failed, isFalse);
    expect(library.entries.keys, ['a']);
    await library.add([media('b')]);
    expect(
        jsonDecode(await catalogue().readAsString()), contains(equals(strange)));
  });

  test('a cycle in saved folders cannot hang a move', () async {
    final first = MediaLibrary.current;
    await first.add([media('m')]);
    await catalogue().writeAsString(jsonEncode([
      media('m'),
      LibraryAsset('a', 'A', AssetKind.folder, parent: 'b'),
      LibraryAsset('b', 'B', AssetKind.folder, parent: 'a'),
    ]));
    final library = another();
    await library.move({'m'}, 'a');
    expect(library.entries['m']!.parent, 'a');
    expect(library.entries.values.where((item) => item.parent.isEmpty), hasLength(1));
  });

  test('a damaged catalogue falls back to the last good one', () async {
    await MediaLibrary.current.add([media('a')]);
    await MediaLibrary.current.add([media('b')]);
    await catalogue().writeAsString('[{"id": "a", "na');

    final library = another();
    await library.ready;
    expect(library.entries.keys, ['a']);
    await library.add([media('c')]);
    expect(library.entries.keys, ['a', 'c']);
    expect(
        Directory(library.root)
            .listSync()
            .where((f) => f.path.contains('catalog.damaged-')),
        hasLength(1));
    expect(await library.unused(), isEmpty);
  });

  test('two windows keep what the other added', () async {
    final first = MediaLibrary.current;
    await first.ready;
    final second = another();
    await second.ready;
    for (var i = 0; i < 6; i++) {
      await (i.isEven ? first : second).add([media('$i')]);
    }
    await first.refresh();
    expect(first.entries, hasLength(6));
  });

  test('a change within the same tick of the clock is still seen', () async {
    final first = MediaLibrary.current;
    await first.add([media('a')]);
    final at = (await catalogue().stat()).modified;
    final second = another();
    await second.add([media('b')]);
    await catalogue().setLastModified(at);
    await first.refresh();
    expect(first.entries, hasLength(2));
  });

  test('two windows saving at once keep both', () async {
    final first = MediaLibrary.current, second = another();
    await Future.wait([
      for (var i = 0; i < 6; i++) (i.isEven ? first : second).add([media('$i')])
    ]);
    await first.refresh();
    expect(first.entries, hasLength(6));
  });

  test('removing a saved item frees its package and nothing else', () async {
    final library = MediaLibrary.current;
    await library.add([
      for (final id in ['a', 'b'])
        LibraryAsset(id, id, AssetKind.composition, path: 'edits/$id.lumt'),
      LibraryAsset('m', 'm', AssetKind.media, path: 'media/m.png'),
    ]);
    File at(String path) => File('${library.root}/$path');
    for (final path in ['edits/a.lumt', 'edits/b.lumt', 'media/m.png']) {
      await at(path).create(recursive: true);
    }
    await library.add([
      LibraryAsset('bad', 'bad', AssetKind.arrangement,
          path: 'edits/../outside.lumt'),
    ]);
    await at('outside.lumt').create();
    await library.remove({'a', 'm', 'bad'});
    expect(await at('outside.lumt').exists(), isTrue);
    expect(await at('edits/a.lumt').exists(), isFalse);
    expect(await at('edits/b.lumt').exists(), isTrue);
    expect(await at('media/m.png').exists(), isTrue,
        reason: 'a project may still use the copy');
  });

  test('clearing copies only removes the unused files confirmed', () async {
    final library = MediaLibrary.current;
    await library.ready;
    File copy(String id) => File('${library.root}/media/$id.png');
    for (final id in ['a', 'b', 'c']) {
      final file = await copy(id).create(recursive: true);
      await file.setLastModified(DateTime.now().subtract(const Duration(days: 2)));
    }
    await another().add([
      LibraryAsset('b', 'b', AssetKind.media, path: 'media/b.png'),
    ]);
    await library.clearUnused({'media/a.png', 'media/b.png'});
    expect(await copy('a').exists(), isFalse);
    expect(await copy('b').exists(), isTrue);
    expect(await copy('c').exists(), isTrue);
  });

  test('stopping a job stops the save under way and starts no other', () async {
    final library = MediaLibrary.current;
    await library.ready;
    var stops = 0, saves = 0;
    await library.run(() async {
      final first = await library.save<int>(() => stops++, () async {
        saves++;
        library.cancel();
        return null;
      });
      expect(first, isNull);
      expect(await library.save(() => stops++, () async => ++saves), isNull);
    });
    library.cancel();
    expect((stops, saves), (1, 1));
  });
}
