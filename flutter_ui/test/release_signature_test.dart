// What a signed release manifest has to hold up to.
//
// The updater's strongest claim is that a release was made by whoever holds the
// signing key, and a claim like that is only worth what its refusals are worth.
// So most of this file is about the ways a manifest can be wrong: signed by
// somebody else, signed and then edited, well-formed and about a different
// file, or simply absent.
//
// The key pair is generated in the test rather than checked in, and passed to
// `verifyManifestWithKey`, the same call the updater makes with the pinned
// key.

import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart' show sha256;
import 'package:cryptography/cryptography.dart' hide Hash;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/state/install_site.dart';
import 'package:lumit_flutter/state/release_signature.dart';
import 'package:lumit_flutter/state/updates.dart';

final String aDigest = 'a' * 64;

List<int> manifestFor({
  String version = '0.3.4',
  String name = 'Lumit-0.3.4-setup.exe',
  int size = 4096,
  String? sha256,
}) =>
    utf8.encode(jsonEncode({
      'version': version,
      'assets': [
        {'name': name, 'size': size, 'sha256': sha256 ?? aDigest},
      ],
    }));

void main() {
  late SimpleKeyPair pair;
  late String publicKeyBase64;

  setUp(() async {
    pair = await Ed25519().newKeyPair();
    final public = await pair.extractPublicKey();
    publicKeyBase64 = base64.encode(public.bytes);
  });

  Future<String> sign(List<int> bytes) async {
    final signature = await Ed25519().sign(bytes, keyPair: pair);
    return base64.encode(signature.bytes);
  }

  test('a manifest edited after it was signed is refused', () async {
    final original = manifestFor(sha256: aDigest);
    final signature = await sign(original);

    final tampered = manifestFor(sha256: 'b' * 64);
    final (manifest, trust) =
        await verifyManifestWithKey(tampered, signature, publicKeyBase64);
    expect(trust, ReleaseTrust.badSignature);
    expect(manifest, isNull);
  });

  test('a signature that is not a signature is refused, never thrown', () async {
    final bytes = manifestFor();
    for (final rubbish in <String>[
      '',
      'not base64 at all !!',
      base64.encode(List<int>.filled(63, 0)),
      base64.encode(List<int>.filled(65, 0)),
      base64.encode(List<int>.filled(64, 0)),
    ]) {
      final (_, trust) =
          await verifyManifestWithKey(bytes, rubbish, publicKeyBase64);
      expect(trust, ReleaseTrust.badSignature, reason: 'for "$rubbish"');
    }
  });

  test('a signed manifest that is not a manifest is refused', () async {
    // Signed by the right key — so this is the case where the *publisher* got
    // it wrong, not an attacker. Still refused: a shape that is nearly right is
    // exactly the shape that gets believed by accident.
    for (final body in <Object>[
      'not json at all',
      jsonEncode({'assets': []}),
      jsonEncode({'version': '', 'assets': []}),
      jsonEncode({'version': '1', 'assets': []}),
      jsonEncode({'version': '1'}),
      jsonEncode({
        'version': '1',
        'assets': [
          {'name': 'a', 'size': 1, 'sha256': 'short'}
        ]
      }),
      jsonEncode({
        'version': '1',
        'assets': [
          {'name': 'a', 'size': 1, 'sha256': 'z' * 64}
        ]
      }),
      jsonEncode({
        'version': '1',
        'assets': [
          {'name': 'a', 'size': 0, 'sha256': 'a' * 64}
        ]
      }),
      jsonEncode({
        'version': '1',
        'assets': [
          {'name': '', 'size': 1, 'sha256': 'a' * 64}
        ]
      }),
      jsonEncode({
        'version': '1',
        'assets': [
          {'name': 'a', 'size': '1', 'sha256': 'a' * 64}
        ]
      }),
    ]) {
      final bytes = utf8.encode(body as String);
      final (manifest, trust) =
          await verifyManifestWithKey(bytes, await sign(bytes), publicKeyBase64);
      expect(trust, ReleaseTrust.malformed, reason: 'for $body');
      expect(manifest, isNull);
    }
  });

  test('a manifest larger than the cap is refused without being parsed',
      () async {
    final huge = utf8.encode(jsonEncode({
      'version': '1',
      'assets': [
        {'name': 'x' * (releaseManifestMaxBytes + 1), 'size': 1, 'sha256': 'a' * 64}
      ]
    }));
    expect(huge.length, greaterThan(releaseManifestMaxBytes));
    final (_, trust) =
        await verifyManifestWithKey(huge, await sign(huge), publicKeyBase64);
    expect(trust, ReleaseTrust.malformed);
  });

  test('a manifest somebody else signed is refused', () async {
    final bytes = manifestFor();
    final impostor = await Ed25519().newKeyPair();
    final signature = await Ed25519().sign(bytes, keyPair: impostor);

    final (manifest, trust) = await verifyManifestWithKey(
      bytes,
      base64.encode(signature.bytes),
      publicKeyBase64,
    );
    expect(trust, ReleaseTrust.badSignature);
    expect(manifest, isNull);
  });

  // A pin that is not a key refuses every update, and only users find out.
  test('every pinned key is a 32-byte public key', () {
    expect(updateSigningKeys, isNotEmpty);
    for (final key in updateSigningKeys) {
      expect(base64.decode(key), hasLength(32), reason: key);
    }
  });

  group('fetching what the check needs', () {
    const setup = 'lumit-0.2.0-windows-x64-setup.exe';
    final body = utf8.encode('an installer');
    late Directory scratch;
    late HttpServer server;
    late UpdateService service;
    late Map<String, List<int>> files;
    var quiet = '';
    var slow = false;
    var launched = 0;
    final asked = <String>[];

    setUp(() async {
      scratch = Directory.systemTemp.createTempSync('lumit-signed');
      quiet = '';
      slow = false;
      launched = 0;
      asked.clear();
      final manifest = manifestFor(
          version: '0.2.0',
          name: setup,
          size: body.length,
          sha256: '${sha256.convert(body)}');
      files = {
        releaseManifestName: manifest,
        releaseManifestSignatureName: utf8.encode(await sign(manifest)),
      };
      server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((request) async {
        final name = request.uri.pathSegments.last;
        asked.add(name);
        final bytes = files[name]!;
        final response = request.response..contentLength = bytes.length;
        response.bufferOutput = false;
        final parts = slow ? 8 : 2;
        final size = (bytes.length / parts).ceil();
        for (var at = 0; at < bytes.length; at += size) {
          response.add(bytes.skip(at).take(size).toList());
          await response.flush();
          if (name == quiet) return;
          if (slow) await Future<void>.delayed(const Duration(milliseconds: 100));
        }
        await response.close();
      });
      Map<String, dynamic> asset(String name) => {
            'name': name,
            'size': name == setup ? body.length : 0,
            'browser_download_url': 'http://localhost:${server.port}/$name',
          };
      service = UpdateService(
        currentVersion: () => '0.1.0',
        platform: 'windows',
        site: InstallSite(
            kind: InstallKind.unknown,
            root: scratch,
            launcher: File('${scratch.path}/lumit')),
        fetch: (_) async => {
          'tag_name': 'v0.2.0',
          'draft': false,
          'prerelease': false,
          'assets': [asset(setup), for (final name in files.keys) asset(name)],
        },
        download: (url, into, {required onProgress, required cancelled}) async =>
            into.writeAsBytesSync(body),
        launch: (_, __) async => launched++,
        quit: () => launched++,
        downloadFolder: () => scratch,
        signingKeys: [publicKeyBase64],
        stalled: const Duration(milliseconds: 500),
      );
      await service.check();
    });
    tearDown(() async {
      await server.close(force: true);
      scratch.deleteSync(recursive: true);
    });

    for (final name in [releaseManifestName, releaseManifestSignatureName]) {
      test('an update is refused when $name stops arriving', () async {
        quiet = name;
        await service.downloadUpdate().timeout(const Duration(seconds: 10));
        expect(asked.last, name);
        expect(service.stage, UpdateStage.failed);
        expect(service.failure, l10n.updateNotSigned);
        expect(service.downloadedInstaller, isNull);
        expect(scratch.listSync(), isEmpty);
        await service.install();
        expect(launched, 0);
      });
    }

    test('one that arrives slowly is still read whole', () async {
      slow = true;
      await service.downloadUpdate();
      expect(service.failure, isNull);
      expect(service.stage, UpdateStage.ready);
    });
  });
}
