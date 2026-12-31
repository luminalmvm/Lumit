// The addons service: the catalogue, the download and what the engine is told.
//
// Every seam this thing has with the outside world is injected, so the suite
// never reaches the network and never asks a real engine anything. What it does
// exercise is the sequence the Settings page draws: reading the catalogue,
// walking an install through its stages, refusing a file that is not the one
// that was published, stopping part way, and taking a pack away again.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;

import 'package:crypto/crypto.dart' as crypto;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/state/addons.dart';
import 'package:lumit_flutter/state/download.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

void main() {
  late Directory scratch;

  setUp(() => scratch = Directory.systemTemp.createTempSync('lumit-addons'));
  tearDown(() {
    if (scratch.existsSync()) scratch.deleteSync(recursive: true);
  });

  final body = List<int>.generate(2048, (i) => i % 251);
  final digest = crypto.sha256.convert(body).toString();

  String indexJson({String? sha256, int? size, int runtimeSize = 2048}) => jsonEncode({
        'format': 1,
        'addons': [
          {
            'id': 'runtime',
            'kind': 'runtime',
            'name': 'ONNX Runtime',
            'version': '1.24.4',
            'licence': 'MIT',
            'size': runtimeSize,
            'platforms': {
              'windows-x86_64': {
                'downloads': [
                  {
                    'url': 'https://example.invalid/onnxruntime.zip',
                    'sha256': sha256 ?? digest,
                    'size': size ?? 2048,
                    'unpack': 'zip',
                    'entries': {'runtimes/onnxruntime.dll': 'onnxruntime.dll'},
                  },
                ],
              },
            },
          },
          {
            'id': 'rife',
            'kind': 'model',
            'name': 'RIFE 4.9',
            'version': '1.0',
            'licence': 'MIT',
            'size': 2048,
            'model': {'task': 'synthesis', 'arch': 'rife', 'file': 'rife.onnx'},
            'platforms': {
              'any': {
                'downloads': [
                  {
                    'url': 'https://example.invalid/rife.onnx',
                    'sha256': sha256 ?? digest,
                    'size': size ?? 2048,
                    'unpack': 'file',
                    'dest': 'rife.onnx',
                  },
                ],
              },
            },
          },
          {
            'id': 'linux-only',
            'kind': 'model',
            'name': 'A pack for somebody else',
            'platforms': {
              'linux-x86_64': {
                'downloads': [
                  {
                    'url': 'https://example.invalid/other.onnx',
                    'sha256': digest,
                    'size': 2048,
                    'unpack': 'file',
                    'dest': 'other.onnx',
                  },
                ],
              },
            },
          },
        ],
      });

  AssetDownloader chunked({void Function()? between}) => (
        Uri url,
        File into, {
        required void Function(int received, int total) onProgress,
        required bool Function() cancelled,
      }) async {
        final sink = into.openSync(mode: FileMode.write);
        const pieces = 4;
        final step = body.length ~/ pieces;
        var sent = 0;
        try {
          for (var at = 0; at < body.length; at += step) {
            if (cancelled()) break;
            final piece = body.sublist(at, at + step);
            sink.writeFromSync(piece);
            sent += piece.length;
            onProgress(sent, body.length);
            between?.call();
          }
        } finally {
          sink.closeSync();
        }
      };

  final installs = <({String manifest, List<String> files})>[];
  final removed = <String>[];
  var scan = <Addon>[];

  setUp(() {
    installs.clear();
    removed.clear();
    scan = <Addon>[];
  });

  final program = {
    'format': 2,
    'id': blendAddonId,
    'kind': 'program',
    'name': 'Blender import',
    'version': '5.2.6',
    'licence': 'GPL-3.0',
    'platforms': {
      'windows-x86_64': {
        'runs': 'program/program.exe',
        'installed_bytes': 9000,
        'downloads': [
          {
            'url': 'https://example.invalid/release/program.zip',
            'sha256': digest,
            'size': 2048,
            'unpack': 'folder',
          },
        ],
      },
    },
  };

  AddonService serviceWith({
    TextFetcher? fetch,
    AssetDownloader? download,
    AddonSpace? space,
    RuntimeState runtime = RuntimeState.present,
  }) =>
      AddonService(
        list: () => scan,
        install: (manifest, files) async {
          installs.add((manifest: manifest, files: files));
        },
        remove: (id) {
          removed.add(id);
          scan = [for (final a in scan) if (a.id != id) a];
        },
        runtime: () => RuntimeStatus(state: runtime),
        folder: () => scratch.path,
        space: space,
        fetch: fetch ?? (url) async => indexJson(),
        download: download ?? chunked(),
        platformKey: 'windows-x86_64',
      );

  List<AddonStage> stagesOf(AddonService service) {
    final seen = <AddonStage>[];
    service.addListener(() {
      if (seen.isEmpty || seen.last != service.stage) seen.add(service.stage);
    });
    return seen;
  }

  group('the catalogue', () {
    test('is read into the entries the machine can install', () async {
      final service = serviceWith();
      await service.check();

      expect(service.stage, AddonStage.idle);
      expect(service.failure, isNull);
      expect([for (final e in service.entries) e.id], ['runtime', 'rife']);
      expect(service.runtimeOffered?.name, 'ONNX Runtime');
      expect([for (final e in service.listed) e.id], ['rife'],
          reason: 'the runtime has its own section');
      final rife = service.entries.last;
      expect(rife.kind, AddonKind.model);
      expect(rife.task, 'synthesis');
      expect(rife.sizeBytes, 2048);
    });

    test('a pack is as big as what this machine fetches', () {
      final found = parseCatalogue(indexJson(runtimeSize: 205000000),
          platformKey: 'windows-x86_64')!;
      expect(found.first.sizeBytes, 2048);
    });

    test('something that is not a catalogue is said so, not thrown', () async {
      final service = serviceWith(fetch: (url) async => 'not json at all');
      await service.check();

      expect(service.stage, AddonStage.failed);
      expect(service.failure, AddonFailure.catalogue);
      expect(service.entries, isEmpty);
    });
  });

  group('installing', () {
    test('walks down, checks, hands over, and says it is done', () async {
      final service = serviceWith();
      await service.check();
      final stages = stagesOf(service);

      await service.install('rife');

      expect(stages, [
        AddonStage.downloading,
        AddonStage.verifying,
        AddonStage.installing,
        AddonStage.done,
      ]);
      expect(service.failure, isNull);
      expect(installs, hasLength(1));
      final handed = jsonDecode(installs.single.manifest) as Map<String, dynamic>;
      expect(handed['id'], 'rife');
      expect(handed['model'], isA<Map<String, dynamic>>());
      expect(installs.single.files, hasLength(1));
      expect(File(installs.single.files.single).existsSync(), isFalse,
          reason: 'the temporary file goes once the engine has it');
      expect(service.working, isNull);
    });

    test('a download the disk cannot hold is never started', () async {
      var asked = 0;
      int? free = 2047;
      final service = serviceWith(
        space: () async => free,
        download: (url, into, {required onProgress, required cancelled}) {
          asked++;
          return chunked()(url, into,
              onProgress: onProgress, cancelled: cancelled);
        },
      );
      await service.check();

      await service.install('rife');
      expect(service.failure, AddonFailure.room);
      expect(asked, 0);

      free = 2048;
      await service.install('rife');
      expect(service.failure, isNull);

      free = null;
      await service.install('rife');
      expect(service.failure, isNull, reason: 'the disk would not say');
      expect(asked, 2);
    });

    test('a program needs no runtime, and room for its folder', () async {
      var free = 11047;
      final service = serviceWith(
        runtime: RuntimeState.missing,
        space: () async => free,
        fetch: (url) async => jsonEncode({
          'addons': [],
          'programs': [program],
        }),
      );
      await service.check();
      final offer = service.listed.single;
      expect(offer.kind, AddonKind.program);
      expect(service.runsAlone(offer), isTrue);

      await service.install(blendAddonId);
      expect(service.failure, AddonFailure.room);

      free++;
      await service.install(blendAddonId);
      expect(service.stage, AddonStage.done);
      expect(jsonDecode(installs.single.manifest), program);
    });

    test('an interrupted GPU install keeps the shared runtime usable',
        () async {
      final runtime = (jsonDecode(indexJson())['addons'] as List).first
          as Map<String, dynamic>;
      final block =
          runtime['platforms']['windows-x86_64'] as Map<String, dynamic>;
      final extra = <String, dynamic>{
        'url': 'https://example.invalid/accelerator.dll',
        'sha256': digest,
        'size': body.length,
        'unpack': 'file',
        'dest': 'accelerator.dll',
      };
      block['cuda'] = {
        'downloads': [extra],
        'installed_bytes': body.length
      };
      final base = Addon.fromManifest(runtime)!;
      scan = [base];
      var fail = true;
      final service = AddonService(
        list: () => scan,
        runtime: () =>
            const RuntimeStatus(state: RuntimeState.present, nvidia: true),
        folder: () => scratch.path,
        platformKey: 'windows-x86_64',
        remove: removed.add,
        download: chunked(),
        install: (manifest, files) async {
          expect(files, hasLength(scan.single == base ? 1 : 0));
          if (fail) throw StateError('cancelled');
          scan = [Addon.fromManifest(jsonDecode(manifest))!];
        },
      )..refresh();

      await service.setCuda(true);
      expect(service.failure, AddonFailure.refused);
      expect(service.cudaInstalled, isFalse);
      expect(service.hasRuntime, isTrue);
      fail = false;
      await service.setCuda(true);
      expect(service.cudaInstalled, isTrue);
      await service.setCuda(false);
      expect(service.cudaInstalled, isFalse);
      expect(service.hasRuntime, isTrue);
      expect(removed, isEmpty);
    });

    test('a file that is not the published one installs nothing', () async {
      final service = serviceWith(
          fetch: (url) async => indexJson(sha256: '0' * 64));
      await service.check();

      await service.install('rife');

      expect(service.stage, AddonStage.failed);
      expect(service.failure, AddonFailure.checksum);
      expect(installs, isEmpty);
      expect(
          Directory('${scratch.path}${Platform.pathSeparator}.downloads')
              .listSync(recursive: true)
              .whereType<File>(),
          isEmpty,
          reason: 'nothing is left behind');
    });

    test('what arrived before the network went is kept, and never trusted',
        () async {
      final had = <int>[];
      final service = serviceWith(download: (url, into,
          {required onProgress, required cancelled}) async {
        had.add(downloadStarted(into) ? into.lengthSync() : 0);
        File('${into.path}.etag').writeAsStringSync('"one"');
        if (had.length == 1) {
          into.writeAsBytesSync(List.filled(9, 1));
          throw const SocketException('gone');
        }
        into.writeAsBytesSync(body.sublist(had.last),
            mode: had.last == 0 ? FileMode.write : FileMode.append);
      });
      await service.check();
      await service.install('rife');
      expect(service.failure, AddonFailure.network);

      service.refresh();
      await service.install('rife');
      expect(had, [0, 9, 0]);
      expect(service.stage, AddonStage.done);
      expect(installs, hasLength(1));
    });

    test('cancel during verification stops before installing', () async {
      final service = serviceWith();
      await service.check();
      service.addListener(() {
        if (service.stage == AddonStage.verifying) service.cancel();
      });
      await service.install('rife');
      expect(service.stage, AddonStage.idle);
      expect(installs, isEmpty);
    });

    test('cancel stops between chunks and takes the part file with it',
        () async {
      late AddonService service;
      service = serviceWith(download: chunked(between: () => service.cancel()));
      await service.check();

      await service.install('rife');

      expect(service.stage, AddonStage.idle,
          reason: 'a cancelled download is not a failure');
      expect(service.failure, isNull);
      expect(service.working, isNull);
      expect(installs, isEmpty);
      expect(
          Directory('${scratch.path}${Platform.pathSeparator}.downloads')
              .listSync(recursive: true)
              .whereType<File>(),
          isEmpty);
    });
  });

  group('the kept list', () {
    test('is drawn at once, and nothing is installed from it', () async {
      final first = serviceWith()..open();
      await first.check();
      expect(first.fresh, isTrue);

      final asked = Completer<String>();
      final service = serviceWith(fetch: (_) => asked.future)..open();
      expect([for (final e in service.listed) e.id], ['rife']);
      expect(service.fresh, isFalse);

      final done = service.queue('rife');
      await pumpEventQueue();
      expect(service.isWaiting('rife'), isTrue);
      expect(installs, isEmpty);

      asked.complete(indexJson());
      await done;
      expect(installs, hasLength(1));
    });

    test('stays when there is no network, and says how old it is', () async {
      await serviceWith().check();

      final service = serviceWith(fetch: (_) async => throw 'offline')..open();
      await service.check();
      expect([for (final e in service.listed) e.id], ['rife']);
      expect(service.listFailure, AddonFailure.network);
      expect(service.listedOn, isNotNull);

      await service.queue('rife');
      expect(service.failureOf('rife'), AddonFailure.network);
      expect(installs, isEmpty);
    });

    test('is fetched again before an install on a later visit', () async {
      var asked = 0;
      final service = serviceWith(fetch: (_) async {
        asked++;
        return indexJson();
      });
      await service.check();
      service.recall();
      await service.queue('rife');
      expect(asked, 2);
      expect(installs, hasLength(1));
    });

    test('an install stopped while it is on its way never starts', () async {
      final asked = Completer<String>();
      final service = serviceWith(fetch: (_) => asked.future);
      final done = service.install('rife');
      service.cancel();
      asked.complete(indexJson());
      await done;
      expect(service.stage, AddonStage.idle);
      expect(installs, isEmpty);
    });
  });

  group('more than one at a time', () {
    test('they are fetched in turn, and one still waiting can be stopped',
        () async {
      late AddonService service;
      service = serviceWith(
        download: chunked(between: () {
          service.queue(blendAddonId);
          expect(service.isWaiting(blendAddonId), isTrue);
          service.stop(blendAddonId);
          expect(service.isWaiting(blendAddonId), isFalse);
          expect(service.canRemove('rife'), isFalse);
          expect(service.canRemove('elsewhere'), isTrue);
        }),
      );
      await service.check();
      await service.queue('rife');
      expect(service.stage, AddonStage.done);
      expect(installs, hasLength(1));
    });

    test('one that fails says so on its own row, and the next still comes',
        () async {
      final service = serviceWith(
        fetch: (_) async => jsonEncode({
          ...jsonDecode(indexJson()) as Map<String, dynamic>,
          'programs': [program],
        }),
        download: (url, into, {required onProgress, required cancelled}) =>
            url.path.contains('rife')
                ? throw 'the line went'
                : chunked()(url, into,
                    onProgress: onProgress, cancelled: cancelled),
      );
      await service.check();
      final first = service.queue('rife');
      final second = service.queue(blendAddonId);
      await Future.wait([first, second]);

      expect(service.failureOf('rife'), AddonFailure.network);
      expect(service.failureOf(blendAddonId), isNull);
      expect(jsonDecode(installs.single.manifest), program);
    });

    test('one waiting for the list outlasts another begun meanwhile', () async {
      final asked = Completer<String>();
      final service = serviceWith(fetch: (_) => asked.future);
      final runtime = service.install('runtime');
      final queued = service.queue('rife');
      asked.complete(indexJson());
      await Future.wait([runtime, queued]);
      expect(installs, hasLength(2));
      expect(service.failureOf('rife'), isNull);
    });

    test('a failure goes once the addon is installed another way', () async {
      var down = true;
      final service = serviceWith(
        download: (url, into, {required onProgress, required cancelled}) => down
            ? throw 'the line went'
            : chunked()(url, into,
                onProgress: onProgress, cancelled: cancelled),
      );
      await service.queue('rife');
      expect(service.failureOf('rife'), AddonFailure.network);
      down = false;
      await service.install('rife');
      expect(service.failureOf('rife'), isNull);
    });

    test('one the engine throws on does not hold up the rest', () async {
      var bad = false;
      final service = AddonService(
        list: () => bad ? throw 'gone' : scan,
        install: (manifest, files) async => bad = !bad,
        remove: removed.add,
        runtime: () => const RuntimeStatus(state: RuntimeState.present),
        folder: () => scratch.path,
        fetch: (_) async => indexJson(),
        download: chunked(),
        platformKey: 'windows-x86_64',
      );
      await service.check();
      await service.queue('rife');
      expect(service.failureOf('rife'), AddonFailure.refused);
      await service.queue('rife');
      expect(service.failureOf('rife'), isNull);
      expect(service.stage, AddonStage.done);
    });

    test('a first model counts the runtime it brings with it', () async {
      final seen = <(int, int)>[];
      var state = RuntimeState.missing;
      late AddonService service;
      service = AddonService(
        list: () => scan,
        remove: removed.add,
        runtime: () => RuntimeStatus(state: state),
        folder: () => scratch.path,
        fetch: (_) async => indexJson(),
        platformKey: 'windows-x86_64',
        download:
            chunked(between: () => seen.add((service.fetched, service.toFetch))),
        install: (manifest, files) async {
          state = RuntimeState.present;
          scan = [...scan, Addon.fromManifest(jsonDecode(manifest))!];
        },
      );
      await service.check();
      await service.queue('rife');

      expect([for (final a in scan) a.id], ['runtime', 'rife']);
      expect(seen, [for (var i = 1; i <= 8; i++) (i * 512, 4096)]);
    });
  });

  group('what is installed', () {
    test('remove tells the engine and reads the folder again', () {
      scan = const [
        Addon(id: 'rife', kind: AddonKind.model, name: 'RIFE 4.9'),
        Addon(id: 'runtime', kind: AddonKind.runtime, name: 'ONNX Runtime'),
      ];
      final service = serviceWith()..refresh();
      expect(service.packs, hasLength(1));
      expect(service.runtimeInstalled?.id, 'runtime');

      service.remove('rife');

      expect(removed, ['rife']);
      expect(service.packs, isEmpty, reason: 'the row goes with the re-read');
      expect(service.folder, scratch.path);
    });

    test('a removal the engine refuses says so', () {
      final service = AddonService(
        list: () => const [Addon(id: 'rife', kind: AddonKind.model, name: 'RIFE')],
        install: (manifest, files) async {},
        remove: (_) => throw 'in use',
        runtime: () => const RuntimeStatus(state: RuntimeState.present),
        folder: () => scratch.path,
        fetch: (_) async => indexJson(),
        platformKey: 'windows-x86_64',
      )..refresh();
      service.remove('rife');
      expect(service.failure, AddonFailure.removeRefused);
      expect(service.packs, hasLength(1));
    });
  });

  group('a pack from disk', () {
    test('is handed over as the files beside its description', () async {
      final folder = Directory('${scratch.path}${Platform.pathSeparator}pack')
        ..createSync();
      final sep = Platform.pathSeparator;
      File('${folder.path}${sep}rife.onnx').writeAsBytesSync(body);
      final manifest = File('${folder.path}${sep}addon.json')
        ..writeAsStringSync(jsonEncode({
          'format': 1,
          'id': 'rife',
          'kind': 'model',
          'name': 'RIFE 4.9',
          'model': {'task': 'synthesis', 'arch': 'rife', 'file': 'rife.onnx'},
          'platforms': {
            'any': {
              'downloads': [
                {
                  'url': 'https://example.invalid/rife.onnx',
                  'sha256': digest,
                  'size': 2048,
                  'unpack': 'file',
                  'dest': 'rife.onnx',
                },
              ],
            },
          },
        }));

      final service = serviceWith();
      await service.installFromFile(manifest.path);

      expect(service.stage, AddonStage.done);
      expect(installs, hasLength(1));
      expect(installs.single.files.single, '${folder.path}${sep}rife.onnx');
      final handed = jsonDecode(installs.single.manifest) as Map<String, dynamic>;
      final downloads =
          downloadsFor(handed, 'windows-x86_64')!;
      expect(downloads.single['dest'], 'rife.onnx');
      expect(downloads.single['sha256'], digest,
          reason: 'the digest is the file that is actually there');
      expect(downloads.single['size'], 2048);
    });

    test('is a program only when it is the published file', () async {
      final sep = Platform.pathSeparator;
      final manifest = File('${scratch.path}${sep}addon.json')
        ..writeAsStringSync(jsonEncode(program));
      final archive = File('${scratch.path}${sep}program.zip')
        ..writeAsBytesSync([...body.skip(1), 1]);

      final service = serviceWith(runtime: RuntimeState.missing);
      await service.installFromFile(manifest.path);
      expect(service.failure, AddonFailure.checksum);
      expect(installs, isEmpty);

      final nameless = File('${scratch.path}${sep}nameless.json')
        ..writeAsStringSync(jsonEncode(program)
            .replaceAll(RegExp('"url":"[^"]*"'), '"url":5'));
      await service.installFromFile(nameless.path);
      expect(service.failure, AddonFailure.manifest);
      expect(installs, isEmpty);

      archive.writeAsBytesSync(body);
      await service.installFromFile(manifest.path);
      expect(service.stage, AddonStage.done);
      expect(jsonDecode(installs.single.manifest), program);
      expect(installs.single.files, [archive.path]);
    });
  });
}
