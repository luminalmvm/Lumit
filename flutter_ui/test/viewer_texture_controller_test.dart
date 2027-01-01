// The Viewer's zero-copy texture controller against a fake runner.
//
// The failure being guarded is the silent one: a runner that registers the
// texture, accepts every frameReady, and never actually draws it. The
// controller detects that by counting the draws the runner reports back — so a
// runner whose frameReady answers null (as the Linux one did before it grew
// its own branch) can never be told apart from one that is drawing.
//
// **What it does about it changed.** It used to latch the texture path off,
// which only made sense while there was a read-back transport to fall back
// to; there is not, and the owner's ruling is that there will not be. So the
// detector's whole job is now to make the failure *loud* — a line in the
// diagnostics file — while the path keeps announcing, because switching off the
// only transport there is can only turn a recoverable Viewer into a dead one.
// These tests pin that: never-drawn must not disable the path, and a rising
// count must leave everything alone.

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/viewer_texture_controller.dart';

MethodChannel fakeRunner(Object? Function(int call) drawn) {
  var calls = 0;
  final channel = const MethodChannel(ViewerTextureController.channelName);
  TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
      .setMockMethodCallHandler(channel, (call) async {
    switch (call.method) {
      case 'register':
        return 7;
      case 'frameReady':
        calls++;
        return drawn(calls);
      default:
        return null;
    }
  });
  return channel;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('a texture registered as its view closes is handed back', () async {
    const channel = MethodChannel(ViewerTextureController.channelName);
    final released = <Object?>[];
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'register') return 7;
      if (call.method == 'unregister') {
        released.add((call.arguments as Map)['textureId']);
      }
      return null;
    });
    final controller = ViewerTextureController(channel: channel);
    final registering = controller.ensureRegistered(1, 640, 360);
    await controller.dispose();
    expect(await registering, isNull);
    expect(released, [7]);
  });

  test('one texture gone before it is opened leaves the next to be shown', () async {
    var registers = 0;
    const channel = MethodChannel(ViewerTextureController.channelName);
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      if (call.method != 'register') return null;
      if (++registers == 1) throw PlatformException(code: 'gone');
      return 7;
    });
    final controller = ViewerTextureController(channel: channel);

    expect(await controller.ensureRegistered(1, 640, 360), isNull);
    expect(await controller.ensureRegistered(2, 640, 360), 7);
    expect(controller.available, isTrue);
  });

  test('a runner that never reports a draw is flagged, not switched off',
      () async {
    final controller = ViewerTextureController(
        channel: fakeRunner((_) => null), grace: Duration.zero);
    expect(await controller.ensureRegistered(0, 640, 360, fd: 3), 7);
    expect(controller.available, isTrue);

    for (var i = 0; i < 20; i++) {
      await controller.frameReady();
    }

    expect(controller.debugAnnounced, 20,
        reason: 'the path keeps announcing; there is nothing else to move to');
    expect(controller.debugDrawn, 0);
    expect(controller.presentedFrames, 0);
    expect(controller.neverDrawn, isTrue);
    expect(controller.available, isTrue,
        reason: 'the only transport is not switched off for being '
            'broken — the failure is recorded and then fixed at its cause');
    // The record itself goes to the shared diagnostics file, so this test
    // appends one line to it. That is what the file is for, and giving the
    // controller a seam to write somewhere else would be a seam for one test.
  });

  test('a Viewer that is hidden or only just open is not flagged', () async {
    final hidden = ViewerTextureController(
        channel: fakeRunner((_) => null), grace: Duration.zero);
    await hidden.ensureRegistered(0, 640, 360, fd: 3);
    for (var i = 0; i < 20; i++) {
      await hidden.frameReady(shown: () => false);
    }
    expect(hidden.neverDrawn, isFalse);
    for (var i = 0; i < 12; i++) {
      await hidden.frameReady(shown: () => true);
    }
    expect(hidden.neverDrawn, isTrue);

    final opening =
        ViewerTextureController(channel: fakeRunner((_) => null));
    await opening.ensureRegistered(0, 640, 360, fd: 3);
    for (var i = 0; i < 20; i++) {
      await opening.frameReady();
    }
    expect(opening.neverDrawn, isFalse);
  });

  /// Frames arrive faster than a platform round trip, so a resize used to start
  /// one registration per frame that landed while the first was still out —
  /// every one but the last leaked, and the Viewer flickered between them.
  test('registrations for the same texture are not started twice', () async {
    var registers = 0;
    final channel = const MethodChannel(ViewerTextureController.channelName);
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'register') registers++;
      return call.method == 'register' ? 7 : null;
    });
    final controller = ViewerTextureController(channel: channel);

    final ids = await Future.wait([
      controller.ensureRegistered(0, 640, 360, fd: 3),
      controller.ensureRegistered(0, 640, 360, fd: 3),
      controller.ensureRegistered(0, 640, 360, fd: 3),
    ]);

    expect(ids, [7, 7, 7]);
    expect(registers, 1, reason: 'one texture, one registration');
  });
}
