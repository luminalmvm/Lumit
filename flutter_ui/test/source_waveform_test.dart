import 'dart:async';
import 'dart:typed_data';
import 'dart:ui';
import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/source_waveform.dart';
import 'package:lumit_flutter/panels/cut_color_strip.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

BridgeAudioPeaks page(int index, bool samples) {
  final width = samples ? 1 : 64;
  const n = 2048;
  final values = Float32List(n * 3);
  for (var i = 0; i < n; i++) {
    final at = (i + index * n) * width;
    if (at <= 12224 && 12224 < at + width) {
      values[i * 3 + 1] = 1;
      values[i * 3 + 2] = samples ? 1 : .125;
    }
  }
  return BridgeAudioPeaks(
      durationSeconds: 300,
      startSeconds: index * n * width / 48000,
      endSeconds: (index + 1) * n * width / 48000,
      bands: 1,
      buckets: n,
      channels: 1,
      values: values);
}

void main() {
  testWidgets(
      'a split, slip, reverse, and a replacement panel reuse indexed source audio',
      (tester) async {
    final store = SourceWaveStore();
    var views = SourceWaveViews(store, tester)..animate = false;
    final reads = <(int, bool)>[];
    Future<BridgeAudioPeaks> read(int i, bool s) async {
      reads.add((i, s));
      return page(i, s);
    }

    void want(String id, double offset, double direction, double spp) {
      views.want(
          id, 'track', 'file', (t) => offset + t * direction, 0, 1, spp, read,
          mapping: (offset, direction));
      views.keep({id});
    }

    want('clip', 0, 1, .004);
    await tester.pump();
    expect(reads, [(0, false)]);
    final recorder = PictureRecorder();
    views.paint(Canvas(recorder), 'clip', const Rect.fromLTWH(0, 0, 250, 100),
        0, 250, .004, 0, 0, const Color(0xffffffff));
    final picture = recorder.endRecording();
    final pixels = await tester.runAsync(() async {
      final im = await picture.toImage(250, 100);
      final bytes = await im.toByteData(format: ImageByteFormat.rawRgba);
      im.dispose();
      return bytes!;
    });
    picture.dispose();
    // A one-sample impulse survives a nearly two-hundred-sample pixel.
    int alpha(int x, int y) => pixels!.getUint8((y * 250 + x) * 4 + 3);
    expect(alpha(63, 32), greaterThan(0));
    expect(alpha(40, 32), 0);
    want('right half', .25, 1, .002);
    want('slipped', .42, 1, .0031);
    want('reversed', 1.8, -1, .0065);
    await tester.pump();
    views.dispose();
    views = SourceWaveViews(store, tester)..animate = false;
    want('clip', 0, 1, .004);
    await tester.pump();
    expect(reads, [(0, false)]);
    expect(views.hasSound('clip'), isTrue);
    views.dispose();
  });

  testWidgets(
      'the same signal rasterizes identically at a distant timeline position',
      (tester) async {
    const width = 256;
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    views.want('clip', 'track', 'file', (t) => t, 0, 1, .004,
        (p, s) async => page(p, s));
    views.keep({'clip'});
    await tester.pump();
    Future<Uint8List?> raster(double origin) => tester.runAsync(() async {
          final r = PictureRecorder();
          final canvas = Canvas(r)..translate(-origin, 0);
          views.paint(
              canvas,
              'clip',
              Rect.fromLTWH(origin, 0, width.toDouble(), 64),
              origin,
              origin + width,
              .004,
              0,
              0,
              const Color(0xffffffff));
          final picture = r.endRecording();
          final img = await picture.toImage(width, 64);
          final pixels = await img.toByteData(format: ImageByteFormat.rawRgba);
          img.dispose();
          picture.dispose();
          return pixels!.buffer.asUint8List();
        });
    final start = await raster(0);
    final end = await raster(64000000);
    expect(start!.any((v) => v != 0), isTrue);
    expect(listEquals(start, end), isTrue);
    views.dispose();
  });

  testWidgets(
      'sample inspection, in-flight sharing, and a relink address distinct data correctly',
      (tester) async {
    final store = SourceWaveStore();
    final a = SourceWaveViews(store, tester),
        b = SourceWaveViews(store, tester);
    final ready = Completer<void>();
    final reads = <(String, int, bool)>[];
    void load(SourceWaveViews v, String file, double spp) {
      v.want('clip', 'row', file, (t) => t, 0, .01, spp, (p, s) async {
        reads.add((file, p, s));
        await ready.future;
        return page(p, s);
      });
      v.keep({'clip'});
    }

    load(a, 'original', 1 / 48000);
    load(b, 'original', 1 / 48000);
    load(b, 'relinked', 1 / 48000);
    a.dispose();
    ready.complete();
    await tester.pump();
    expect(reads.toSet(), {
      ('original', 0, true),
      ('original', 0, false),
      ('relinked', 0, true),
      ('relinked', 0, false)
    });
    expect(reads.length, 4);
    expect(b.hasSound('clip'), isTrue);
    b.dispose();
  });

  test(
      'the ribbon uses the most prevalent color and excludes transparent pixels',
      () {
    final color = dominantFrameColor(Uint8List.fromList([
      250,
      8,
      10,
      255,
      248,
      12,
      14,
      255,
      0,
      0,
      255,
      255,
      0,
      0,
      255,
      0,
      0,
      0,
      255,
      0,
      0,
      0,
      255,
      0,
    ]));
    expect(color.toARGB32(), 0xfff90a0c);
  });
}
