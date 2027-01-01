// Backup, and the two things it must never do to a project file: write an
// earlier version over work the server does not hold, and leave half a
// download where a good file was. And the one thing it must not do to a
// version's picture: stop it being one.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:crypto/crypto.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart' show LumitState, LumitUiState;
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart' show saveProjectFrb;
import 'package:lumit_flutter/shell/project_history_window.dart';
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/backup.dart';
import 'package:lumit_flutter/state/transfer.dart';
import 'package:lumit_flutter/state/workspace.dart';

import 'frb_test_support.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

class _Fetching extends BackupState {
  final asked = Completer<void>(), answer = Completer<void>();

  _Fetching(super.app, super.account, super.profiles)
      : super(looking: () => (null, 0));

  @override
  String? get id => 'p';

  @override
  Future<int?> versionOnDisk() async => 1;

  @override
  Future<void> fetch(String id, BackupVersion version, String path,
      {bool home = false}) async {
    asked.complete();
    await answer.future;
    File(path).writeAsStringSync('an earlier version');
  }
}

class _FetchingUi extends LumitUiState {
  final LumitState app;
  _FetchingUi(this.app) : super(app, workspace: Workspace());

  @override
  // ignore: overridden_fields
  late final BackupState backup = _Fetching(app, account, profiles);
}

class _Served extends AccountState {
  final sent = <String>[];
  Map<String, dynamic>? head;

  @override
  Future<Map<String, dynamic>> call(String method, String path,
      {Object? body,
      List<int>? bytes,
      String? contentType,
      Map<String, String>? headers}) async {
    if (method == 'DELETE') return const {};
    if (head case final head? when method == 'GET') {
      return {
        'project': {'id': path.split('/').last, 'head': head},
        'versions': [head],
      };
    }
    if (body case {'hash': final String hash, 'size': final int size}) {
      sent.add(hash);
      return {
        'version': {
          'n': sent.length,
          'hash': hash,
          'size': size,
          'thumb': true,
        },
      };
    }
    throw const CloudError('not_found', 404);
  }
}

void main() {
  setUpAll(initEngineForTests);

  Directory scratch() {
    final dir = Directory.systemTemp.createTempSync('lumit-backup');
    addTearDown(() => dir.deleteSync(recursive: true));
    return dir;
  }

  test('a download that is cut off or wrong leaves the file as it was',
      () async {
    final dir = scratch();
    final file = File('${dir.path}${Platform.pathSeparator}Project.lum')
      ..writeAsStringSync('the good one');
    final sent = utf8.encode('an earlier version');
    final hash = sha256.convert(sent).toString();

    Stream<List<int>> cutOff() async* {
      yield sent.sublist(0, 5);
      throw const SocketException('the connection went');
    }

    await expectLater(writeChecked(cutOff(), hash, file.path),
        throwsA(isA<CloudError>()));
    expect(file.readAsStringSync(), 'the good one');

    await expectLater(
        writeChecked(Stream.value(utf8.encode('other bytes')), hash, file.path),
        throwsA(isA<CloudError>().having((e) => e.code, 'code', 'bad_hash')));
    expect(file.readAsStringSync(), 'the good one');
    expect(dir.listSync(), hasLength(1),
        reason: 'and nothing half-written is left beside it');

    await writeChecked(Stream.value(sent), hash, file.path);
    expect(file.readAsBytesSync(), sent);

    // Footage is carried on from where it was cut off. Until it is whole
    // there is nothing where the engine reads, only the file beside it.
    final clip = '${dir.path}${Platform.pathSeparator}standin.mp4';
    await expectLater(writeChecked(cutOff(), null, clip, resume: true),
        throwsA(isA<CloudError>()));
    expect(File(clip).existsSync(), isFalse);
    expect(File('$clip.part').readAsBytesSync(), sent.sublist(0, 5));
    await writeChecked(Stream.value(sent.sublist(5)), null, clip, resume: true);
    expect(File(clip).readAsBytesSync(), sent);
    expect(File('$clip.part').existsSync(), isFalse);
  }, skip: !engineAvailable);

  test('putting a version back never writes over work that was not sent',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final path = '${scratch().path}${Platform.pathSeparator}Project.lum';
    final p = freshProject();
    final app = p.state;
    final ui = p.uiState;
    // An account with Pro and no way to the server: nothing here is signed
    // in, so every request is refused before it is made.
    ui.account.account = const CloudAccount(
        id: 'a', email: 'a@example.com', name: 'A', pro: true);
    // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
    ui.account.notifyListeners();

    bool? owed;
    ui.backup.addListener(() {
      if (ui.backup.status != BackupStatus.sending) return;
      final sep = Platform.pathSeparator;
      owed ??= File('${Workspace.storeFile().parent.path}${sep}profiles'
              '$sep${ui.profiles.current.id}.backup.json')
          .readAsStringSync()
          .contains('"owed": true');
    });
    app.project!.newComposition(name: 'Scene');
    await saveProjectFrb(app, ui, forcePicker: true, picker: () async => path);
    expect(ui.backup.id, isNotNull, reason: 'the save gave it a backup id');
    expect(owed, isTrue, reason: 'a quit now leaves it to send next time');

    app.project!.newComposition(name: 'Not saved yet');
    expect(app.project!.isDirty(), isTrue);

    final earlier = BackupVersion(
        n: 1, hash: '0' * 64, size: 1, created: DateTime.now());
    expect(await putBackVersion(app, ui, earlier), isFalse);

    expect(app.project!.isDirty(), isFalse,
        reason: 'the unsaved work was saved first');
    expect(app.comps(), hasLength(2),
        reason: 'and the open project still has it');
    // Stopped because the project as it stands could not be sent, which is
    // before anything is fetched. A fetch that failed would say otherwise.
    expect(app.notice.value?.message, l10n.backupPutBackUnsent);
    expect(app.notice.value?.error, isTrue);

    ui.account.account =
        const CloudAccount(id: 'a', email: 'a@example.com', name: 'A');
    // ignore: invalid_use_of_protected_member, invalid_use_of_visible_for_testing_member
    ui.account.notifyListeners();
    app.project!.newComposition(name: 'Nor this');
    expect(await putBackVersion(app, ui, earlier), isFalse);
    expect(app.comps(), hasLength(3));
    expect(app.notice.value?.message, l10n.backupPutBackUnsent);
  }, skip: !engineAvailable);

  test('Put back stops when its window closed or the project was saved',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    for (final closed in [true, false]) {
      final path = '${scratch().path}${Platform.pathSeparator}Project.lum';
      final app = LumitState()..newProject();
      final ui = _FetchingUi(app);
      settleProgressOf(ui);
      addTearDown(ui.dispose);
      addTearDown(() => app.project?.close());
      await saveProjectFrb(app, ui, forcePicker: true, picker: () async => path);
      final backup = ui.backup as _Fetching;
      var open = true;
      final done = putBackVersion(app, ui,
          BackupVersion(n: 1, hash: '', size: 1, created: DateTime.now()),
          wanted: () => open);
      await backup.asked.future;
      if (closed) {
        open = false;
      } else {
        app.project!.newComposition(name: 'Since');
        await saveProjectFrb(app, ui);
      }
      final kept = File(path).readAsBytesSync();
      final project = app.project;
      backup.answer.complete();
      expect(await done, isFalse);
      expect(File(path).readAsBytesSync(), kept);
      expect(app.project, same(project));
      expect(Directory(File(path).parent.path).listSync(), hasLength(1));
    }
  }, skip: !engineAvailable);

  test('an autosave is sent once, and again after new work or a delete',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final path = '${scratch().path}${Platform.pathSeparator}Project.lum';
    final p = freshProject();
    final project = p.state.project!;
    final account = _Served()
      ..account = const CloudAccount(
          id: 'a', email: 'a@example.com', name: 'A', pro: true);
    addTearDown(account.dispose);
    final profiles = p.uiState.profiles;
    File('${Workspace.storeFile().parent.path}/profiles'
        '/${profiles.current.id}.backup.json')
      ..createSync(recursive: true)
      ..writeAsStringSync(jsonEncode({
        'account': 'a',
        'projects': {
          'gone': {'path': '$path.gone', 'owed': true},
        },
      }));
    await project.save(path: path);
    final backup = BackupState(p.state, account, profiles,
        looking: () => (null, 0));
    addTearDown(backup.dispose);

    backup.stamp('{}', path);
    backup.saved(path);
    while (backup.status != BackupStatus.backedUp) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }

    final saved = DateTime.now();
    void work(int n) {
      project.newComposition(name: 'Since $n');
      File(project.autosave(projectPath: path, keep: 3))
          .setLastModifiedSync(saved.add(Duration(minutes: n)));
    }

    work(1);
    expect(await backup.checkpoint(), isTrue);
    expect(await backup.checkpoint(), isFalse);
    work(2);
    expect(await backup.checkpoint(), isTrue);
    expect(await backup.checkpoint(), isFalse);
    await backup.deleteVersion(
        backup.id!,
        BackupVersion(
            n: 3, hash: account.sent.last, size: 1, created: saved));
    expect(await backup.checkpoint(), isTrue);
    expect(account.sent, hasLength(4));
  }, skip: !engineAvailable);

  test('a save during upload leaves the announced bytes intact', () async {
    final file = File('${scratch().path}${Platform.pathSeparator}Project.lum')
      ..writeAsStringSync('first');
    final (bytes, hash, _) = await backupSnapshot(file.path);
    file.writeAsStringSync('later');
    expect(bytes, utf8.encode('first'));
    expect(sha256.convert(bytes!).toString(), hash);
  });

  test('a project too large to back up is not read to tell how it stands',
      () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final path = '${scratch().path}${Platform.pathSeparator}Project.lum';
    final p = freshProject();
    final account = _Served()
      ..account = const CloudAccount(
          id: 'a', email: 'a@example.com', name: 'A', pro: true);
    addTearDown(account.dispose);
    BackupState open() => BackupState(p.state, account, p.uiState.profiles,
        looking: () => (null, 0));

    final first = open()..stamp('{}', path);
    await p.state.project!.save(path: path);
    first.saved(path);
    for (var i = 0; i < 300 && first.status != BackupStatus.backedUp; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
    expect(first.status, BackupStatus.backedUp);
    first.dispose();

    final file = File(path).openSync(mode: FileMode.append)
      ..truncateSync(backupLargest + 1);
    addTearDown(file.closeSync);
    if (Platform.isWindows) {
      file.lockSync();
    } else {
      Process.runSync('chmod', ['000', path]);
    }
    account.head = {'n': 9, 'hash': '', 'device': 'Laptop'};

    final backup = open();
    addTearDown(backup.dispose);
    for (var i = 0; i < 300 && backup.newer == null; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 10));
    }
    expect(backup.newer?.n, 9);
    expect(await backup.onDisk(), allOf(isNotNull, isNot(backup.held)));
    expect(await backup.versionOnDisk(), isNull);
    expect(backup.status, BackupStatus.tooLarge);
    expect(account.sent, hasLength(1));
  }, skip: !engineAvailable);

  test('a version opened again goes beside the copy already there', () {
    final dir = scratch();
    final sep = Platform.pathSeparator;
    final first = versionCopyPath('${dir.path}${sep}Film.lum', 'Film (then)');
    expect(first, '${dir.path}${sep}Film (then).lum');
    File(first).writeAsStringSync('worked on');
    expect(versionCopyPath('${dir.path}${sep}Film.lum', 'Film (then)'),
        '${dir.path}${sep}Film (then) (2).lum');
  });

  test('a picture that says what it shows is still the same picture',
      () async {
    final pixels = Uint8List.fromList([
      for (var i = 0; i < 32 * 18 * 4; i++) i % 4 == 3 ? 255 : (i * 7) % 256,
    ]);
    final made = Completer<ui.Image>();
    ui.decodeImageFromPixels(
        pixels, 32, 18, ui.PixelFormat.rgba8888, made.complete);
    final plain =
        (await (await made.future).toByteData(format: ui.ImageByteFormat.png))!
            .buffer
            .asUint8List();
    expect(stillCaption(plain), isNull,
        reason: 'a picture made before they said so says nothing');

    // A name longer than a picture carries, whose cut would land inside a
    // character that is two code units and four bytes.
    final name = '${'a' * 238}🎬 and the rest';
    final said = stillCaptioned(plain, name, '00:00:04:00');
    final frame = await (await ui.instantiateImageCodec(said)).getNextFrame();
    expect((await frame.image.toByteData())!.buffer.asUint8List(), pixels);
    expect(stillCaption(said), ('a' * 238, '00:00:04:00'));
    expect(stillCaption(stillCaptioned(plain, 'Títulos 片', '01:02:03:04')),
        ('Títulos 片', '01:02:03:04'));

    // The check on the new chunk is the one zlib works out for the same
    // bytes, which a strict reader holds a PNG to.
    final bytes = ByteData.sublistView(said);
    final length = bytes.getUint32(33);
    final packed = gzip.encode(said.sublist(37, 41 + length));
    expect(
        bytes.getUint32(41 + length),
        ByteData.sublistView(Uint8List.fromList(packed))
            .getUint32(packed.length - 8, Endian.little));
  });

  test('Put back waits for a relink before it writes over the file', () async {
    TestWidgetsFlutterBinding.ensureInitialized();
    final path = '${scratch().path}${Platform.pathSeparator}Project.lum';
    final app = LumitState()..newProject();
    final ui = _FetchingUi(app);
    settleProgressOf(ui);
    addTearDown(ui.dispose);
    addTearDown(() => app.project?.close());
    await saveProjectFrb(app, ui, forcePicker: true, picker: () async => path);
    final backup = ui.backup as _Fetching;

    final slow = SlowFootage();
    final relinking = app.relink(slow, 'N:/shot.mov');
    expect(app.holdsUnsaved, isTrue);
    final done = putBackVersion(app, ui,
        BackupVersion(n: 1, hash: '', size: 1, created: DateTime.now()));
    await Future<void>.delayed(const Duration(milliseconds: 100));
    expect(backup.asked.isCompleted, isFalse);

    slow.done.complete();
    await relinking;
    await backup.asked.future;
    backup.answer.complete();
    await done;
  }, skip: !engineAvailable);
}
