import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/src/rust/api/library.dart'
    show libraryFolders, libraryUseHome;
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/keymap.dart';
import 'package:lumit_flutter/state/library.dart';
import 'package:lumit_flutter/state/profiles.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/theme/custom_theme.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

import 'frb_test_support.dart';

const _id = 'night';

class _Account extends AccountState {
  final said = <String>[];
  final holds = <Object?>[];
  int n = 2;
  bool gone = false;
  String hash = '0' * 64;
  int size = 4;

  Map<String, Object> get theirs => {
        'n': n,
        'files': [
          {'name': '', 'hash': hash, 'size': size},
        ],
        'size': size,
      };

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    if (method == 'GET' && path.startsWith('/v1/library')) {
      return {
        'items': [
          {
            'id': _id,
            'kind': 'themes',
            'path': 'night.lumtheme',
            'version': theirs,
            if (gone) 'gone': 1,
          },
        ],
      };
    }
    if (path == '/v1/library/here') holds.add((body as Map)['holds']);
    if (method == 'DELETE' || path.endsWith('/restore')) {
      said.add('$method ${path.split('/').last}');
      gone = method == 'DELETE';
      n++;
    }
    return const {};
  }
}

void main() {
  setUpAll(initEngineForTests);

  (LibraryState, _Account, Directory) open({bool conflict = false}) {
    TestWidgetsFlutterBinding.ensureInitialized();
    final sep = Platform.pathSeparator;
    final dir = Directory.systemTemp.createTempSync('lumit-library-test');
    Workspace.storeOverride = '${dir.path}${sep}workspace.json';
    addTearDown(() {
      Workspace.storeOverride = null;
      Workspace.libraryHome = null;
      libraryUseHome(home: null);
      dir.deleteSync(recursive: true);
    });
    final workspace = Workspace();
    final account = _Account()
      ..account = const CloudAccount(
          id: 'a', email: 'a@example.com', name: 'A', pro: true);
    final profiles = ProfilesState(workspace, account, afterApply: () {});
    addTearDown(profiles.dispose);
    final home = '${dir.path}${sep}library';
    profiles.current
      ..sync = true
      ..libraryHome = home;
    Workspace.libraryHome = home;
    libraryUseHome(home: home);
    expect(libraryFolders().lenses, startsWith(home),
        reason: 'the sync deletes files from the library it is given');
    if (conflict) {
      workspace.saveCustomTheme(CustomTheme.from('Night', LumitTheme.dark()));
      File('${dir.path}${sep}profiles$sep${profiles.current.id}.library.json')
        ..createSync(recursive: true)
        ..writeAsStringSync(jsonEncode({
          'account': 'a',
          'items': {
            _id: {
              'kind': 'themes',
              'path': 'night.lumtheme',
              'n': 1,
              'files': const <Object>[],
            },
          },
          'conflicts': {
            _id: {'path': 'night.lumtheme', 'version': account.theirs},
          },
        }));
    }
    final keymap = KeymapState();
    final library = LibraryState(
        account: account,
        profiles: profiles,
        workspace: workspace,
        keymap: () => keymap,
        presetsChanged: ValueNotifier(0));
    addTearDown(library.dispose);
    library.start();
    return (library, account, dir);
  }

  test('Delete on an item in two versions takes it off the account', () async {
    final (library, account, _) = open(conflict: true);
    await library.syncNow();
    final held = library.entries.firstWhere((e) => e.key == _id);
    expect(held.state, LibraryItemState.conflict);

    await library.delete([held]);
    expect(account.said, ['DELETE $_id?base=2']);
    expect(library.conflicts, isEmpty);
    expect(library.entries.where((e) => e.key == _id), isEmpty);

    await library.undelete(library.recentlyDeleted.single);
    await library.undo();
    expect(account.said.skip(1), ['POST restore', 'DELETE $_id?base=4']);
  }, skip: !engineAvailable);

  test('Remove from this computer is told to the account at once', () async {
    final (library, account, dir) = open();
    expect(Workspace.themesFolder(), startsWith(dir.path));
    final theme = File('${Workspace.themesFolder()}/night.lumtheme')
      ..createSync(recursive: true)
      ..writeAsStringSync('{}');
    account
      ..hash = sha256.convert(theme.readAsBytesSync()).toString()
      ..size = theme.lengthSync();
    await library.syncNow();
    expect(account.holds.last, {_id: 2});

    await library
        .removeHere(library.entries.firstWhere((e) => e.key == _id));
    expect(theme.existsSync(), isFalse);
    expect(account.holds.last, isEmpty);
  }, skip: !engineAvailable);

  test('a file saved by renaming another over it is noticed', () async {
    final (library, _, dir) = open();
    await library.syncNow();
    final folders = libraryFolders();
    for (final (kind, path) in [
      (LibraryKind.luts, '${folders.luts}/warm.cube'),
      (LibraryKind.exports, folders.exportPresets),
    ]) {
      expect(path, startsWith(dir.path));
      File('$path.part')
        ..writeAsStringSync('{}')
        ..renameSync(path);
      for (var i = 0; i < 100; i++) {
        if (library.entries.any((e) => e.kind == kind)) break;
        await Future<void>.delayed(const Duration(milliseconds: 100));
      }
      expect(library.entries.map((e) => e.kind), contains(kind));
    }
  }, skip: !engineAvailable);
}
