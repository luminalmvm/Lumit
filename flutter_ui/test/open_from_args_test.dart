
import 'dart:io' hide Platform;

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/main.dart'
    show
        filesFromArgs,
        listenForOpenRequests,
        projectPathFromArgs,
        takeOpenRequests;
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

void main() {
  late Directory tmp;
  late String real;

  setUp(() {
    tmp = Directory.systemTemp.createTempSync('lumit_args');
    real = '${tmp.path}${Platform.pathSeparator}shot.lum';
    File(real).writeAsStringSync('');
  });

  tearDown(() => tmp.deleteSync(recursive: true));

  test('flags and stray tokens around it are ignored', () {
    expect(projectPathFromArgs(['--verbose', real, 'other']), real);
    // A Linux desktop hands the same document over as a file: address.
    expect(projectPathFromArgs([Uri.file(real).toString()]), real);
  });

  test('every file asked for is taken, not only the first', () {
    final other = '${tmp.path}${Platform.pathSeparator}other.lum';
    File(other).writeAsStringSync('');
    expect(filesFromArgs([real, '--verbose', other], '.lum'), [real, other]);
  });

  test('a link is opened alone', () {
    for (final link in ['lumit://join/early', 'LUMIT:x']) {
      expect(filesFromArgs([link, real], '.lum'), isEmpty);
      expect(projectPathFromArgs([real, link]), isNull);
    }
  });

  // macOS names the document in an event instead, and so with an invite
  // link. The runner keeps each until it is taken (`OpenRequests` in
  // AppDelegate.swift, which this stands in for) and says when one has come.
  testWidgets('what macOS asks to open is taken at start-up, and as it comes',
      (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    const channel = MethodChannel('lumit/open');
    final messenger = tester.binding.defaultBinaryMessenger;
    var waiting = [real];
    messenger.setMockMethodCallHandler(channel, (call) async {
      expect(call.method, 'take');
      final taken = waiting;
      waiting = [];
      return taken;
    });
    try {
      expect(projectPathFromArgs(await takeOpenRequests()), real);
      expect(await takeOpenRequests(), isEmpty, reason: 'taken once');

      waiting = ['lumit://join/early'];
      final asked = <List<String>>[];
      listenForOpenRequests(asked.add);
      await tester.pump();
      expect(asked, [
        ['lumit://join/early']
      ]);
      waiting = ['lumit://join/late'];
      await messenger.handlePlatformMessage(
          channel.name,
          channel.codec.encodeMethodCall(const MethodCall('open')),
          (_) {});
      await tester.pump();
      expect(asked.last, ['lumit://join/late']);
    } finally {
      channel.setMethodCallHandler(null);
      messenger.setMockMethodCallHandler(channel, null);
      debugDefaultTargetPlatformOverride = null;
    }
  });

  testWidgets('a Resolve link asks for a project on macOS and nowhere else',
      (tester) async {
    const channel = MethodChannel('lumit/open');
    const link = r'lumit://resolve?open=Shot&path=%5C%5Chost.invalid%5Cs%5Ca.lum'
        '&x=.lfx';
    final messenger = tester.binding.defaultBinaryMessenger;
    messenger.setMockMethodCallHandler(channel, (_) async => [link]);
    try {
      for (final platform in TargetPlatform.values) {
        debugDefaultTargetPlatformOverride = platform;
        expect(
            await takeOpenRequests(),
            platform == TargetPlatform.macOS
                ? [
                    '--resolve-open=Shot',
                    r'--resolve-path=\\host.invalid\s\a.lum',
                    '--resolve-x=.lfx',
                  ]
                : [link]);
      }
    } finally {
      messenger.setMockMethodCallHandler(channel, null);
      debugDefaultTargetPlatformOverride = null;
    }
  });
}
