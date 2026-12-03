import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/state/extension_host.dart';

/// Release-mode channel test for the native Windows extension view.
Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  runApp(const ColoredBox(color: Color(0xff001122)));
  final scratch = Directory(Platform.environment['LUMIT_PANEL_TEST_DIR']!);
  final result = File('${scratch.path}/result.txt');
  const channel = MethodChannel('lumit/extension_views');
  final renderer = Completer<String>();
  final echoed = Completer<void>();
  const origin = 'https://panel.lumit.local';
  const key = 'test-panel';
  Future<T?> ask<T>(String name, [Map<String, Object?> args = const {}]) =>
      channel.invokeMethod<T>(
          name, {'view': 1, ...args}).timeout(const Duration(seconds: 20));
  Future<void> place(bool shown, Float64List cuts) => ask<void>('place', {
        'x': 12.0,
        'y': 16.0,
        'width': 160.0,
        'height': 90.0,
        'input': true,
        'scale': 1.0,
        'pixelRatio': 1.0,
        'shown': shown,
        'cuts': cuts,
      });
  channel.setMethodCallHandler((call) async {
    if (call.method != 'message') return;
    final body = extensionUnwrap(call.arguments['text'], key);
    if (body is! Map) return;
    if (body['method'] == 'probe.renderer' && !renderer.isCompleted) {
      renderer.complete(body['params']['name']);
      await ask<void>('run', {
        'script': extensionDeliver(
            {'id': body['id'], 'ok': true, 'result': 'roundtrip'})
      });
    }
    if (body['method'] == 'probe.echo' &&
        body['params']['value'] == 'roundtrip' &&
        !echoed.isCompleted) echoed.complete();
  });
  try {
    await File('${scratch.path}/index.html').writeAsString('''<!doctype html>
      <style>body{background:rgb(17,119,51)}</style><script src="panel.js"></script>''');
    await File('${scratch.path}/panel.js').writeAsString('''
      const gl = document.createElement('canvas').getContext('webgl');
      const ext = gl && gl.getExtension('WEBGL_debug_renderer_info');
      lumit.call('probe.renderer', {name: ext ? gl.getParameter(ext.UNMASKED_RENDERER_WEBGL) : 'unavailable'})
        .then(value => lumit.call('probe.echo', {value}));''');
    await ask<void>('create', {
      'origin': origin,
      'hosts': <String>[],
      'folder': scratch.path,
      'data': '${scratch.path}/browser',
      'bootstrap': extensionBootstrap(origin: origin, key: key),
      'policy': extensionPolicy([]),
      'inspect': false
    });
    await place(true, Float64List(0));
    await ask<void>('load', {'url': '$origin/index.html'});
    final adapter = await renderer.future.timeout(const Duration(seconds: 25));
    if (!adapter.contains('Vulkan'))
      throw StateError('WebGL renderer: $adapter');
    await echoed.future.timeout(const Duration(seconds: 10));
    // CapturePreview can precede the browser's first composed frame.
    bool green = false;
    for (var attempt = 0; attempt < 30 && !green; attempt++) {
      final shot = await ask<Map>('picture');
      if (shot?['png'] case final Uint8List png) {
        final codec = await ui.instantiateImageCodec(png);
        final frame = (await codec.getNextFrame()).image;
        final data = await frame.toByteData(format: ui.ImageByteFormat.rawRgba);
        final i = (frame.width * (frame.height ~/ 2) + frame.width ~/ 2) * 4;
        green = frame.width == 160 &&
            frame.height == 90 &&
            data != null &&
            data.getUint8(i) == 17 &&
            data.getUint8(i + 1) == 119 &&
            data.getUint8(i + 2) == 51;
        frame.dispose();
        codec.dispose();
      }
      if (!green) await Future<void>.delayed(const Duration(milliseconds: 100));
    }
    if (!green) throw StateError('Expected green 160x90 panel');
    await place(true, Float64List.fromList([22, 26, 10, 10]));
    await place(false, Float64List(0));
    await place(true, Float64List(0));
    await ask<void>('dispose');
    await result.writeAsString(jsonEncode(
        {'renderer': adapter, 'pixels': '160x90 green', 'roundtrip': true}));
  } catch (error, stack) {
    await result.writeAsString('FAILED $error\n$stack');
  }
}
