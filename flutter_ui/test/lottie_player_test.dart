import 'dart:async';
import 'dart:convert';
import 'dart:math';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:archive/archive.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lottie/lottie.dart';
import 'package:lumit_flutter/widgets/lottie_player.dart';

Uint8List _file(List<Object> layers, {List<Object> assets = const []}) =>
    utf8.encode(jsonEncode({
      'v': '5.7.0',
      'fr': 30,
      'ip': 0,
      'op': 60,
      'w': 8,
      'h': 8,
      'assets': assets,
      'layers': layers,
    }));

Map<String, Object> _layer(int type, Map<String, Object> more, {Object? turn}) => {
      'ty': type,
      'ip': 0,
      'op': 60,
      'st': 0,
      'ks': {'r': turn ?? {'a': 0, 'k': 0}},
      ...more,
    };

Future<Uint8List> _red() async {
  final recorder = ui.PictureRecorder();
  ui.Canvas(recorder).drawColor(const ui.Color(0xFFFF0000), ui.BlendMode.src);
  final image = await recorder.endRecording().toImage(8, 8);
  final png = await image.toByteData(format: ui.ImageByteFormat.png);
  return png!.buffer.asUint8List();
}

void main() {
  testWidgets('a large file is read without holding the window', (tester) async {
    await tester.runAsync(() async {
      final keys = [
        for (var t = 0; t < 400; t++)
          {
            't': t,
            's': [t],
            'i': {'x': [0.6], 'y': [1]},
            'o': {'x': [0.4], 'y': [0]},
          },
      ];
      final bytes = _file([
        for (var i = 0; i < 300; i++)
          _layer(3, {'ind': i, 'nm': '$i'}, turn: {'a': 1, 'k': keys}),
      ]);
      await readLottie(_file([]), zip: false);

      final clock = Stopwatch()..start();
      LottieComposition.parseJsonBytes(bytes);
      final held = clock.elapsedMilliseconds;

      var last = clock.elapsedMilliseconds;
      var longest = 0;
      void look() {
        final now = clock.elapsedMilliseconds;
        longest = max(longest, now - last);
        last = now;
      }

      final ticks = Timer.periodic(const Duration(milliseconds: 1), (_) => look());
      final read = await readLottie(bytes, zip: false);
      look();
      ticks.cancel();
      expect(read.layers, hasLength(300));
      expect(longest, lessThan(held / 2), reason: 'reading it here took $held ms');
    });
  });

  testWidgets('a dotLottie is drawn with the pictures in it', (tester) async {
    await tester.runAsync(() async {
      final picture = await _red();
      final json = _file([
        _layer(2, {'refId': 'image_1'}),
      ], assets: [
        {'id': 'image_1', 'w': 8, 'h': 8, 'u': '/i/', 'p': 'image_1.png', 'e': 0},
      ]);
      final zip = Archive()
        ..addFile(ArchiveFile.string('manifest.json', '{"version": "2"}'))
        ..addFile(ArchiveFile.bytes('a/scene.json', json))
        ..addFile(ArchiveFile.bytes('i/image_1.png', picture));
      final png = await lottieFramePng(ZipEncoder().encodeBytes(zip), zip: true, progress: 0);
      final frame = await (await ui.instantiateImageCodec(png!)).getNextFrame();
      final drawn = await frame.image.toByteData();
      expect(drawn!.getUint32(4 * (8 * 4 + 4)), 0xFF0000FF);
    });
  });
}
