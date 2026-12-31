import 'dart:async';
import 'dart:typed_data';
import 'dart:ui';
import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/source_waveform.dart';
import 'package:lumit_flutter/panels/cut_color_strip.dart';
import 'package:lumit_flutter/panels/mix_waveform.dart';
import 'package:lumit_flutter/panels/waveform_frb.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import 'package:lumit_flutter/src/rust/api/footage/analysis.dart';
import 'package:lumit_flutter/theme/theme.dart' show LumitTheme;

SourceWavePage page(int index, bool samples) {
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
  return (
    BridgeAnalysisStatus.ready,
    BridgeAudioPeaks(
        durationSeconds: 300,
        startSeconds: index * n * width / 48000,
        endSeconds: (index + 1) * n * width / 48000,
        bands: 1,
        buckets: n,
        channels: 1,
        values: values),
    true
  );
}

void main() {
  testWidgets('a pending source read cannot turn the whole soundtrack silent',(tester)async{
    final waves=SourceWaveViews(SourceWaveStore(),tester)..animate=false;
    var reads=0;
    waves.want('clip','row','source',(time)=>time,0,1,.005,(p,s,_) async {
      if(++reads==1)return(BridgeAnalysisStatus.pending,null,false);
      return page(p,s);
    });
    waves.keep({'clip'});
    await tester.pump();
    expect(waves.hasSound('clip'),isFalse);
    await tester.pump(const Duration(milliseconds:200));
    expect(waves.hasSound('clip'),isTrue);
    expect(reads,2);
    waves.dispose();
  });

  testWidgets('the mix rejects late reads and reveals once per composition',
      (tester) async {
    final mix = MixWaveform(tester);
    final reads = <(WaveformRequest, Completer<BridgeAudioPeaks>)>[];
    void show(String stamp, double start, double end) => mix.refresh(
          stamp: stamp,
          start: start,
          end: end,
          pixels: 600,
          duration: 120,
          animate: true,
          read: (request) {
            final landed = Completer<BridgeAudioPeaks>();
            reads.add((request, landed));
            return landed.future;
          },
          onUnavailable: () => fail('the test has a prepared mix'),
        );
    void land(int i, double peak) {
      final (request, read) = reads[i];
      final values = Float32List(request.buckets * 3);
      for (var b = 0; b < request.buckets; b++) {
        values[b * 3] = -peak;
        values[b * 3 + 1] = peak;
        values[b * 3 + 2] = peak;
      }
      read.complete(BridgeAudioPeaks(
        durationSeconds: 120,
        startSeconds: request.startSeconds,
        endSeconds: request.endSeconds,
        bands: 1,
        buckets: request.buckets,
        channels: 1,
        values: values,
      ));
    }

    double peakAt(double a, double b) => mix.columns.value!(
        Float64List.fromList([a * waveSampleRate, b * waveSampleRate]))[1];

    show('mix a', 0, 120);
    land(0, .25);
    await tester.pump();
    expect(mix.reveal.value, lessThan(1));
    await tester.pump(const Duration(seconds: 1));
    show('mix a', 40, 48);
    expect(peakAt(44, 44.01), .25);
    land(1, .75);
    await tester.pump();
    expect(peakAt(44, 44.01), .75);
    show('mix a', 0, 120);
    expect(peakAt(80, 80.1), .25);
    expect(reads.length, 2);

    show('mix a', 80, 84);
    show('mix b', 80, 84);
    expect(mix.columns.value, isNull);
    land(2, 1);
    await tester.pump();
    expect(mix.columns.value, isNull);
    land(3, .5);
    await tester.pump();
    expect(peakAt(81, 81.1), .5);
    expect(mix.reveal.value, 1);

    mix.clear();
    expect(mix.columns.value, isNull);
    show('mix c', 0, 120);
    land(4, .75);
    await tester.pump();
    expect(mix.reveal.value, 1);

    mix.reset();
    expect(mix.columns.value, isNull);
    show('another composition', 0, 120);
    land(5, .25);
    await tester.pump();
    expect(mix.reveal.value, lessThan(1));
    await tester.pump(const Duration(seconds: 1));
    mix.dispose();
  });

  testWidgets(
      'a split, slip, reverse, and a replacement panel reuse indexed source audio',
      (tester) async {
    final store = SourceWaveStore();
    var views = SourceWaveViews(store, tester)..animate = false;
    final reads = <(int, bool)>[];
    Future<SourceWavePage> read(int i, bool s, bool background) async {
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
        (p, s, _) async => page(p, s));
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
      v.want('clip', 'row', file, (t) => t, 0, .01, spp, (p, s, _) async {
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

  testWidgets(
      'restored waveform pages bypass the build reveal and only gaps decode',
      (tester) async {
    final waves = SourceWaveViews(SourceWaveStore(), tester);
    final builds = <int>[], restores = <int>[];
    Future<(int, Uint8List)> restore(
        int first, int count, bool background) async {
      restores.add(first);
      if (first != 0) return (0, Uint8List(0));
      final payload = Uint8List(8 + 2048 * 6 + 65 * 24);
      final header = ByteData.sublistView(payload);
      header.setUint32(0, 1, Endian.little);
      header.setFloat32(4, 1, Endian.little);
      final data = Int16List.sublistView(payload, 8, 8 + 2048 * 6);
      for (var i = 0; i < 2048; i++) {
        data[i * 3] = -32767;
        data[i * 3 + 1] = 32767;
      }
      final groups = Float64List.sublistView(payload, 8 + 2048 * 6);
      for (var i = 0; i < 65; i++) {
        groups[i * 3] = -1;
        groups[i * 3 + 1] = 1;
      }
      return (1, payload);
    }

    waves.want('clip', 'track', 'source', (s) => s, 0, 5, .02, (p, s, _) async {
      builds.add(p);
      return page(p, s);
    }, restore: restore);
    waves.keep({'clip'});
    await tester.pump();
    expect(builds, [1]);
    expect(restores, [0]);
    final recorder = PictureRecorder();
    waves.paint(Canvas(recorder), 'clip', const Rect.fromLTWH(0, 0, 250, 64), 0,
        250, .02, 0, 0, const Color(0xffffffff));
    final picture = recorder.endRecording();
    final alpha = await tester.runAsync(() async {
      final image = await picture.toImage(250, 64);
      final pixels = await image.toByteData(format: ImageByteFormat.rawRgba);
      image.dispose();
      return pixels!.getUint8((8 * 250 + 12) * 4 + 3);
    });
    expect(alpha, greaterThan(0));
    picture.dispose();
    waves.dispose();
  });

  testWidgets(
      'the first paint at each zoom queries its own source sample boundaries',
      (tester) async {
    const width = 64;
    final waves = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    final opens = <Completer<SourceWaveQuery?>>[];
    final requests = <Float64List>[];
    void want(double start, double span, {String source = 'file'}) {
      waves.want('clip', 'track', source, (t) => t, start, start + span,
          span / width, (p, s, _) => throw StateError('unnecessary page read'),
          warm: (0, 1024), open: (first, last) {
        final next = Completer<SourceWaveQuery?>();
        opens.add(next);
        return next.future.then((query) => query == null
            ? null
            : (first: first, last: last, query: query));
      });
      waves.keep({'clip'});
    }

    Float32List signal(Float64List samples) {
      requests.add(samples);
      final values = Float32List((samples.length - 1) * 3);
      for (var x = 0; x < samples.length - 1; x++) {
        final peak = samples[x] < 801 * 48000 && samples[x + 1] > 800 * 48000
            ? 1.0
            : .0001;
        values[x * 3] = -peak;
        values[x * 3 + 1] = peak;
      }
      return values;
    }

    Future<Uint8List> paint(double start, double span) async {
      final step = span / width, left = start / step;
      final rec = PictureRecorder();
      final canvas = Canvas(rec)..translate(-left, 0);
      waves.paint(canvas, 'clip', Rect.fromLTWH(0, 0, 1024 / step, 64), left,
          left + width, step, 0, 0, const Color(0xffffffff));
      final pic = rec.endRecording();
      final data = await tester.runAsync(() async {
        final image = await pic.toImage(width, 64);
        final bytes = await image.toByteData(format: ImageByteFormat.rawRgba);
        image.dispose();
        return bytes!.buffer.asUint8List();
      });
      pic.dispose();
      return data!;
    }

    int alpha(Uint8List rgba, int x, int y) => rgba[(y * width + x) * 4 + 3];
    want(0, 1024);
    opens.single.complete(signal);
    await tester.pump();
    final full = await paint(0, 1024);
    for (final (start, span) in [
      (640.0, 256.0),
      (799.0, 4.0),
      (799.25, 3.75)
    ]) {
      final first = await paint(start, span);
      expect(requests.last.first, closeTo(start * 48000, .001));
      expect(requests.last.last, closeTo((start + span) * 48000, .001));
      final x = ((800.4 - start) * width / span).floor();
      expect(alpha(first, x, 8), greaterThan(0));
      expect(alpha(first, 2, 8), 0);
      want(start, span);
      expect(listEquals(await paint(start, span), first), isTrue);
    }
    want(0, 1024);
    expect(listEquals(await paint(0, 1024), full), isTrue);
    expect(opens.length, 1);
    want(320, 256, source: 'replacement');
    expect(waves.hasSound('clip'), isFalse);
    expect((await paint(320, 256)).every((v) => v == 0), isTrue);
    want(0, 1024);
    opens.last.complete(null);
    await tester.pump();
    expect(listEquals(await paint(0, 1024), full), isTrue);
    waves.dispose();
  });

  testWidgets('neighbouring waveforms survive an incomplete shared window',
      (tester) async {
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    final reads = <(int, int)>[];
    final painted = <(int, int)>[];
    for (final (id, at) in [('one', 0.0), ('two', 3.0)]) {
      views.want(id, 'track', 'file', (t) => t + at, 0, 1, .01,
          (_, __, ___) => throw StateError('unexpected page request'),
          open: (first, last) async {
        reads.add((first, last));
        if (first != last) return null;
        return (
          first: first,
          last: last,
          query: (Float64List edges) {
            painted.add((first, edges.first.round()));
            return Float32List((edges.length - 1) * 3);
          }
        );
      });
    }
    views.keep({'one', 'two'});
    await tester.pump();
    expect(reads, [(0, 1), (0, 0), (1, 1)]);
    final recorder = PictureRecorder();
    final canvas = Canvas(recorder);
    for (final id in ['one', 'two']) {
      views.paint(canvas, id, const Rect.fromLTWH(0, 0, 100, 64),
          0, 100, .01, 0, 0, LumitTheme.opaqueWhite);
    }
    recorder.endRecording().dispose();
    expect(painted, [(0, 0), (1, 144000)]);
    views.dispose();
  });

  testWidgets('a waveform that came with a neighbour is drawn at once',
      (tester) async {
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    final opens = <int, Completer<SourceWaveIndex?>>{};
    void want(String id, double at) => views.want(id, id, 'file', (t) => t + at,
        0, 1, .01, (_, __, ___) => throw StateError('unexpected page request'),
        open: (first, last) => (opens[first] = Completer()).future);
    want('near', 0);
    want('far', 30);
    views.keep({'near', 'far'});
    await tester.pump();
    var redraws = 0;
    views.animationFor('far').addListener(() => redraws++);
    opens[0]!.complete((
      first: 0,
      last: 20,
      query: (Float64List edges) => Float32List((edges.length - 1) * 3)
    ));
    await tester.pump();
    want('far', 30);
    views.keep({'near', 'far'});
    opens[10]!.complete(null);
    await tester.pump();
    expect(views.hasSound('far'), isTrue);
    expect(redraws, 1);
    views.dispose();
  });

  testWidgets('a quiet lead-in stays visible at the clip edge', (tester) async {
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    addTearDown(views.dispose);
    for (final scale in [39.0, 95.0, 225.0, 975.0]) {
      final recorder = PictureRecorder();
      final box = Rect.fromLTWH(0, 0, scale, 50);
      views.paint(Canvas(recorder), 'clip', box, 0, scale, 1 / scale, 0, 0,
          const Color(0xffffffff), columnsOf: (edges) {
        final data = Float32List((edges.length - 1) * 3);
        for (var i = 0; i + 1 < edges.length; i++) {
          if (edges[i + 1] <= 1344) continue;
          data[i * 3] = -.9;
          data[i * 3 + 1] = .9;
          data[i * 3 + 2] = .75;
        }
        return data;
      });
      final picture = recorder.endRecording();
      final first = await tester.runAsync(() async {
        final image = await picture.toImage(scale.toInt(), 50);
        final data = await image.toByteData(format: ImageByteFormat.rawRgba);
        image.dispose();
        final row = scale.toInt() * 10;
        return List.generate(scale.toInt(), (i) => data!.getUint8((row + i) * 4 + 3))
            .indexWhere((alpha) => alpha >= 128);
      });
      picture.dispose();
      expect(first, (scale * .028).floor());
    }
  });

  testWidgets('sample zoom resolves a single peak after restoring a waveform',
      (tester) async {
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    final ready = Completer<void>();
    const width = 128;
    const step = 1 / 48000;
    const start = 12160 * step;
    views.want('clip', 'track', 'file', (t) => t, start, start + width * step,
        step, (p, samples, _) async {
      if (samples) await ready.future;
      return page(p, samples);
    }, open: (first, last) async => (first: first, last: last, query: (Float64List edges) {
          final signal = Float32List((edges.length - 1) * 3);
          for (var x = 0; x < edges.length - 1; x++) {
            if (edges[x] >= 12224) signal[x * 3 + 1] = 1;
          }
          return signal;
        }));
    views.keep({'clip'});
    await tester.pump();
    Future<int> alpha(int x) async {
      final r = PictureRecorder();
      views.paint(Canvas(r), 'clip', const Rect.fromLTWH(0, 0, 128, 64), 0,
          128, step, start, 0, const Color(0xffffffff));
      final pic = r.endRecording();
      final data = await tester.runAsync(() async {
        final image = await pic.toImage(width, 64);
        final bytes = await image.toByteData(format: ImageByteFormat.rawRgba);
        image.dispose();
        return bytes!.getUint8((width * 16 + x) * 4 + 3);
      });
      pic.dispose();
      return data!;
    }

    expect(await alpha(97), greaterThan(0));
    ready.complete();
    await tester.pump();
    expect(await alpha(64), greaterThan(0));
    expect(await alpha(97), 0);
    views.dispose();
  });

  testWidgets('late peaks fill both passes of a reverse without visible seams',
      (tester) async {
    final views = SourceWaveViews(SourceWaveStore(), tester)..animate = false;
    final gap = Completer<void>();
    const width = 768;
    const step = 1 / 60;
    views.want('clip', 'track', 'file', (t) => t < 6.4 ? t : 12.8 - t, 0,
        width * step, step, (p, samples, _) async {
      if (p == 1) await gap.future;
      final data = page(p, samples);
      final values = data.$2!.values;
      for (var i = 0; i < values.length; i += 3) {
        values[i + 1] = values[i + 2] = 1;
      }
      return data;
    }, turns: [6.4]);
    views.keep({'clip'});
    await tester.pump();

    Future<Uint8List> draw() async {
      final r = PictureRecorder();
      final canvas = Canvas(r)..translate(.25, 0);
      views.paint(canvas, 'clip', const Rect.fromLTWH(0, 0, 768, 64), 0,
          768, step, 0, 0, const Color(0xffffffff));
      final pic = r.endRecording();
      final data = await tester.runAsync(() async {
        final image = await pic.toImage(width, 64);
        final bytes = await image.toByteData(format: ImageByteFormat.rawRgba);
        image.dispose();
        return bytes!.buffer.asUint8List();
      });
      pic.dispose();
      return data!;
    }

    int alpha(Uint8List rgba, int x) => rgba[(width * 16 + x) * 4 + 3];
    final before = await draw();
    expect(alpha(before, 110), 255);
    expect(alpha(before, 380), 255);
    expect(alpha(before, 256), 0);
    expect(alpha(before, 512), 0);
    gap.complete();
    await tester.pump();
    final filled = await draw();
    for (var x = 2; x < width - 2; x++) {
      expect(alpha(filled, x), 255, reason: 'column $x');
    }
    views.dispose();
  });

  testWidgets('filling the last interior gap enables exact source queries',
      (tester) async {
    final store = SourceWaveStore();
    final prime = SourceWaveViews(store, tester);
    for (final start in [0.0, 5.6]) {
      prime.want('id', 'row', 'file', (t) => t, start, start + .1, .01,
          (p, samples, _) async => page(p, samples));
      prime.keep({'id'});
      await tester.pump();
    }
    prime.dispose();
    final views = SourceWaveViews(store, tester);
    final built = <int>[];
    var opens = 0, queries = 0;
    views.want(
        'id',
        'row',
        'file',
        (t) => t,
        0,
        8,
        8 / 256,
        (p, samples, _) async {
          built.add(p);
          return page(p, samples);
        },
        warm: (0, 8),
        open: (first, last) async {
          opens++;
          if (built.isEmpty) return null;
          return (first: first, last: last, query: (Float64List edges) {
            queries++;
            return Float32List((edges.length - 1) * 3);
          });
        });
    views.keep({'id'});
    await tester.pump();
    final r = PictureRecorder();
    views.paint(Canvas(r), 'id', const Rect.fromLTWH(0, 0, 256, 64), 0, 256,
        8 / 256, 0, 0, const Color(0xffffffff));
    r.endRecording().dispose();
    expect(built, [1]);
    expect(opens, 2);
    expect(queries, 1);
    views.dispose();
  });

  test('a restored reverse strip keeps its chronological source colors',
      () async {
    final store = CutColorStore();
    final asset = store.source('reverse', 1, 132, (page, count, _) async {
      expect((page, count), (2, -3));
      return (
        Uint32List.fromList(List.generate(132, (i) => 0xff000000 + i)),
        false
      );
    });
    expect((await store.fill(asset, 2, -3)).pages, 3);
    expect(asset.color(131, 132)?.toARGB32(), 0xff000083);
    expect(asset.color(0, 1)?.toARGB32(), 0xff000000);
  });

  test('one source color array serves frame inspection and wide intervals',
      () async {
    final store = CutColorStore();
    int reads = 0;
    Future<(Uint32List, bool)> read(
        int page, int pages, bool background) async {
      reads++;
      return (
        Uint32List.fromList([
          for (var i = 0; i < 64; i++)
            page == 0 && i == 31 ? 0xffffffff : 0xff000000
        ]),
        true
      );
    }

    final colors = store.source('source', 1, 128, read);
    await Future.wait([store.fill(colors, 0), store.fill(colors, 0)]);
    expect(colors.color(64, 128), isNull);
    expect(colors.color(85, 85), isNull);
    await store.fill(colors, 1);
    expect(colors.color(31, 32)?.toARGB32(), 0xffffffff);
    expect(colors.color(0, 64)?.toARGB32(), 0xff040404);
    expect(colors.color(64, 0)?.toARGB32(), 0xff040404);
    expect(colors.color(30.9, 31.1)?.r, closeTo(.5, .001));
    final reopened = store.source('source', 1, 128, read);
    await store.fill(reopened, 0);
    expect(identical(colors, reopened), isTrue);
    expect(reads, 2);
  });

  test('persisted color runs can join two sparse portions of a source',
      () async {
    final store = CutColorStore();
    final colors = store.source(
        'vod',
        1,
        64 * 6,
        (page, pages, _) async =>
            (Uint32List.fromList(List.filled(64 * pages, 0xff223344)), false));
    await store.fill(colors, 0);
    await store.fill(colors, 4, 2);
    expect(colors.color(65, 245), isNull);
    expect((await store.fill(colors, 1, 3)), (pages: 3, built: false));
    expect(colors.color(0, 384)?.toARGB32(), 0xff223344);
    expect(colors.color(245, 65)?.toARGB32(), 0xff223344);
  });
}
