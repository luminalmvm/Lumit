import 'dart:async';

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show PointMode;
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/cut_waveforms.dart';
import 'package:lumit_flutter/panels/waveform_frb.dart';
import 'package:lumit_flutter/panels/waveform_view.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/theme/theme.dart';

/// Peaks shaped as the bridge returns them: `bands × buckets` triples.
BridgeAudioPeaks peaks({
  required double start,
  required double end,
  required int bands,
  required List<double> values,
}) =>
    BridgeAudioPeaks(
      durationSeconds: 10,
      startSeconds: start,
      endSeconds: end,
      bands: bands,
      buckets: values.length ~/ (3 * bands),
      values: Float32List.fromList(values.map((v) => v.toDouble()).toList()),
      channels: 1,
    );

List<double> loud(int buckets) =>
    [for (var i = 0; i < buckets; i++) ...[-1.0, 1.0, 0.5]];

void main() {
  group('what a lane asks for', () {
    test('a zoomed-in view asks for a shorter window, not more buckets',
        (() {
      final wide = WaveformRequest.forView(
          startSeconds: 0, endSeconds: 10, pixels: 800)!;
      final close = WaveformRequest.forView(
          startSeconds: 4, endSeconds: 5, pixels: 800)!;
      expect(close.endSeconds - close.startSeconds,
          lessThan(wide.endSeconds - wide.startSeconds));
      // Roughly a bucket per pixel either way — the detail comes from the
      // window shrinking, which is exactly what the old fixed-bucket lane
      // could not do.
      expect(wide.buckets, greaterThanOrEqualTo(800));
      expect(close.buckets, greaterThanOrEqualTo(800));
      final wideDensity = wide.buckets / (wide.endSeconds - wide.startSeconds);
      final closeDensity =
          close.buckets / (close.endSeconds - close.startSeconds);
      expect(closeDensity, greaterThan(wideDensity * 5));
    }));

    test('Cut pans reuse fixed source intervals and the final tile ends at the trim', () {
      final a = CutWaveView(3.2, 11.2, 0.01, 12);
      final b = CutWaveView(3.3, 11.3, 0.01, 12);
      expect(a.tiles.toSet().intersection(b.tiles.toSet()), isNotEmpty);
      final short = CutWaveView(0, 0.05, 0.01, 0.05);
      final (start, end, columns) = short.window(short.tiles.single);
      expect((start, end), (0.0, 0.05));
      expect(columns, lessThan(12));
    });

    test('the bucket count never exceeds what the engine will give', () {
      final r = WaveformRequest.forView(
          startSeconds: 0, endSeconds: 1, pixels: 100000)!;
      expect(r.buckets, lessThanOrEqualTo(maxPeakBuckets));
    });

    test('fit zoom on a five-hour VOD yields between short source windows', () {
      const duration = 18900.0;
      final view = CutWaveView(0, duration, duration / 1200, duration);
      double end = 0;
      for (final key in view.tiles) {
        final (a, b, columns) = view.window(key);
        expect(a, closeTo(end, .000001));
        expect(b - a, lessThan(90));
        expect(columns, greaterThan(0));
        end = b;
      }
      expect(end, duration);
      expect(view.tiles.length, lessThan(260));
    });

    test('a two-hour clip at fit zoom is decoded in small contiguous sections', () {
      final view = CutWaveView(0, 7200, 7200 / 1200, 7200);
      var end = 0.0;
      var totalColumns = 0;
      for (final key in view.tiles) {
        final (a, b, columns) = view.window(key);
        expect(a, closeTo(end, .000001));
        expect(b - a, lessThan(180));
        totalColumns += columns;
        end = b;
      }
      expect(end, 7200);
      expect(totalColumns, greaterThanOrEqualTo(1200));
      expect(view.tiles.length, lessThan(100));
    });
  });

  testWidgets('only current source tiles survive a trim or relink', (tester) async {
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    final old = Completer<BridgeAudioPeaks>();
    final revised = Completer<BridgeAudioPeaks>();
    final view = CutWaveView(0, 1, 0.01, 1);
    cache.want('audio', 'original', view, (start, end, buckets) => old.future);
    cache.keep({'audio'});
    cache.want('audio', 'edited', view, (start, end, buckets) => revised.future);
    cache.keep({'audio'});
    final wave = peaks(start: 0, end: 1, bands: 1, values: loud(32));
    old.complete(wave);
    await tester.pump();
    expect(cache.hasSound('audio'), isFalse);
    revised.complete(wave);
    await tester.pump();
    expect(cache.hasSound('audio'), isTrue);
  });

  testWidgets('zooming and panning keep existing geometry visible during reads', (tester) async {
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    final wide = CutWaveView(0, 1, 0.01, 1);
    cache.want('audio', 'source', wide, (a, b, n) async =>
        peaks(start: a, end: b, bands: 1, values: loud(n)));
    cache.keep({'audio'});
    await tester.pump();
    final pending = Completer<BridgeAudioPeaks>();
    final close = CutWaveView(0.4, 0.5, 0.001, 1);
    cache.want('audio', 'source', close, (start, end, buckets) => pending.future);
    cache.keep({'audio'});
    final canvas = _RecordingCanvas();
    cache.paint(canvas, 'audio', const Rect.fromLTWH(0, 0, 1000, 30),
        400, 500, 0.001, 0, 0, const Color(0xffffffff));
    expect(canvas.paths, greaterThan(0));
    cache.want('audio', 'source', wide, (start, end, buckets) async => fail('overview was already built'));
    cache.keep({'audio'});
    pending.complete(peaks(start: 0, end: 1, bands: 1, values: loud(32)));
    await tester.pump();
  });

  testWidgets('a finished five-hour overview stays ready through zoom and detail reads', (tester) async {
    const duration = 18900.0;
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    final counts = <int>[];
    var rowPaints = 0, otherPaints = 0;
    cache.animationFor('audio').addListener(() => rowPaints++);
    cache.animationFor('other').addListener(() => otherPaints++);
    Future<void> visit(double span, {bool moving = false}) async {
      var reads = 0;
      cache.want('audio', 'source', CutWaveView(0, span, span / 1400, duration),
          (a, b, n) async {
        reads++;
        return peaks(start: a, end: b, bands: 1, values: loud(n));
      }, navigating: moving);
      cache.keep({'audio'});
      await tester.pump();
      counts.add(reads);
    }

    await visit(duration);
    expect(counts.last, greaterThan(200));
    rowPaints = 0;
    await visit(duration / 2, moving: true);
    expect(counts.last, 0);
    final canvas = _RecordingCanvas();
    cache.paint(canvas, 'audio', const Rect.fromLTWH(0, 0, 2800, 40),
        0, 1400, duration / 2800, 0, 0, const Color(0xffffffff));
    expect(canvas.paths, greaterThan(0));
    await visit(duration / 2);
    expect(counts.last, greaterThan(0));
    expect(rowPaints, 1);
    await visit(duration / 4);
    await visit(duration / 8);
    rowPaints = 0;
    await visit(duration);
    expect(counts.last, 0);
    await visit(duration / 2);
    expect(counts.last, 0);
    expect(rowPaints, 0);
    expect(otherPaints, 0);
  });

  // A loud pair and a quiet pair alternate every four samples.
  // Combining two neighbouring columns must preserve the pulse.
  const detailDuration = 16 / 48000;
  BridgeAudioPeaks pulses(double a, double b, int n) {
    final pcm = [for (var i = 0; i < 16; i++) [1.0, -1.0, .01, -.01][i % 4]];
    final values = <double>[];
    for (var i = 0; i < n; i++) {
      final block = pcm.sublist((16 * i / n).floor(), (16 * (i + 1) / n).ceil());
      final rms = math.sqrt(block.fold(0.0, (p, v) => p + v * v) / block.length);
      values.addAll([block.reduce(math.min), block.reduce(math.max), rms]);
    }
    return peaks(start: a, end: b, bands: 1, values: values);
  }

  testWidgets('detail changes continuously through an octave in either zoom direction', (tester) async {
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    var reads = 0;
    Future<double> height(double samplesPerPixel) async {
      final scale = samplesPerPixel / 48000, width = detailDuration / scale;
      cache.want('clip', 'source', CutWaveView(0, detailDuration, scale, detailDuration),
          (a, b, n) async { reads++; return pulses(a, b, n); });
      cache.keep({'clip'});
      await tester.pump();
      final canvas = _RecordingCanvas();
      cache.paint(canvas, 'clip', Rect.fromLTWH(0, 0, width, 40), 0, width,
          scale, 0, 0, const Color(0xffffffff));
      final outline = canvas.solidPaths.first;
      expect(outline.contains(const Offset(.06, -.96)), isTrue);
      var inside = 0;
      for (var i = 0; i < 1000; i++) {
        if (outline.contains(Offset(.19, -(i + .5) / 1000))) inside++;
      }
      return inside / 1000;
    }
    const steps = [2.0, 2.4, 2.8, 3.3, 3.99, 4.0, 4.01];
    final forward = [for (final s in steps) await height(s)];
    expect(forward.first, closeTo(.316, .002));
    for (var i = 1; i <= 4; i++) {
      expect(forward[i] - forward[i - 1], greaterThan(.05));
    }
    expect(forward[4], closeTo(forward[5], .002));
    expect(forward.last, closeTo(1, .002));
    expect([for (final s in steps.reversed) await height(s)], forward.reversed.toList());
    expect(reads, 2);
  });

  testWidgets('the sample line thins into the peak envelope through its first zoom octave', (tester) async {
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    Future<double> lineAlpha(double spp) async {
      final scale = spp / 48000, width = detailDuration / scale;
      cache.want('clip', 'source', CutWaveView(0, detailDuration, scale, detailDuration),
          (a, b, n) async => pulses(a, b, n));
      cache.keep({'clip'});
      await tester.pump();
      final canvas = _RecordingCanvas();
      cache.paint(canvas, 'clip', Rect.fromLTWH(0, 0, width, 40), 0, width,
          scale, 0, 0, const Color(0xffffffff));
      return canvas.lineAlpha;
    }
    expect(await lineAlpha(.95), 1);
    expect(await lineAlpha(math.sqrt2), closeTo(.5, .01));
    expect(await lineAlpha(1.99), lessThan(.001));
    expect(await lineAlpha(2.01), 0);
    expect(await lineAlpha(math.sqrt2), closeTo(.5, .01));
  });

  testWidgets('a held zoom refines in place without dimming a shared peak', (tester) async {
    final cache = CutWaveforms(vsync: tester)..animate = false;
    addTearDown(cache.dispose);
    CutWaveView view(int samples) => CutWaveView(0, detailDuration, samples / 48000, detailDuration);
    cache.want('clip', 'source', view(4), (a,b,n) async => pulses(a,b,n));
    cache.keep({'clip'});
    await tester.pump();
    cache.animate = true;
    final detail = Completer<BridgeAudioPeaks>();
    var reads = 0;
    cache.want('clip', 'source', view(2), (a,b,n) { reads++; return detail.future; }, navigating: true);
    cache.keep({'clip'});
    await tester.pump(const Duration(milliseconds: 35));
    expect(reads, 0);
    await tester.pump(const Duration(milliseconds: 30));
    expect(reads, 1);
    detail.complete(pulses(0, detailDuration, 8));
    await tester.pump();
    await tester.pump();

    Future<(int, int)> pixels() async {
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder)..scale(16.0, 1.0);
      cache.paint(canvas, 'clip', const Rect.fromLTWH(0, 0, 8, 40),
          0, 8, 2 / 48000, 0, 0, const Color(0xffffffff));
      final picture = recorder.endRecording();
      return (await tester.runAsync(() async {
        final image = await picture.toImage(128, 40);
        final bytes = (await image.toByteData(format: ui.ImageByteFormat.rawRgba))!;
        int alpha(int x) => bytes.getUint8(4 * (10 * 128 + x) + 3);
        final result = (alpha(8), alpha(24));
        image.dispose();
        picture.dispose();
        return result;
      }))!;
    }
    final frames = [await pixels()];
    cache.playing = true;
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 30));
      frames.add(await pixels());
    }
    expect(frames.first.$2, greaterThan(240));
    expect(frames[2].$2, inInclusiveRange(70, 185));
    expect(frames.last.$2, 0);
    expect(frames.every((f) => f.$1 >= 250), isTrue);
    for (var i = 1; i < frames.length; i++) {
      expect(frames[i].$2, lessThanOrEqualTo(frames[i - 1].$2));
    }
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets('idle Cut analysis covers the whole long clip once and pauses during playback', (tester) async {
    const duration = 18900.0;
    final cache = CutWaveforms()..playing = true;
    addTearDown(cache.dispose);
    final windows = <(double, double)>[];
    Future<BridgeAudioPeaks> read(double a, double b, int n) async {
      windows.add((a, b));
      return peaks(start: a, end: b, bands: 1, values: loud(n));
    }
    final close = CutWaveView(9000, 9001, .001, duration);
    cache.want('clip', 'source', close, read, warmOverview: true);
    cache.keep({'clip'});
    await tester.pump();
    expect(windows.every((w) => w.$1 > 8990 && w.$2 < 9010), isTrue);
    windows.clear();
    cache.playing = false;
    await tester.pump();
    expect(windows.first.$1, 0);
    expect(windows.last.$2, duration);
    for (var i = 1; i < windows.length; i++) {
      expect(windows[i].$1, closeTo(windows[i - 1].$2, .000001));
    }
    windows.clear();
    final fit = CutWaveView(0, duration, duration / 1400, duration);
    cache.want('clip', 'source', fit, read, warmOverview: true);
    cache.keep({'clip'});
    await tester.pump();
    expect(windows, isEmpty);
  });

  testWidgets('a busy lane skips superseded scroll positions', (tester) async {
    final reads = WaveformReads();
    final pending = Completer<int>();
    final started = <int>[];
    void want(int index) {
      reads.request('clip', () {
        started.add(index);
        return index == 0 ? pending.future : Future.value(index);
      }, (_) {}, onError: () => fail('read failed'));
    }
    for (var i = 0; i < 50; i++) {
      want(i);
    }
    expect(started, [0]);
    pending.complete(0);
    await tester.pump();
    expect(started, [0, 49]);
  });

  testWidgets('the Cut build follows decoded tiles in order and rises at the edge', (tester) async {
    final cache = CutWaveforms(vsync: tester);
    addTearDown(cache.dispose);
    final view = CutWaveView(0, .512, .001, .512);
    final reads = <Completer<BridgeAudioPeaks>>[];
    cache.want('audio', 'source', view, (start, end, buckets) {
      final read = Completer<BridgeAudioPeaks>();
      reads.add(read);
      return read.future;
    });
    cache.keep({'audio'});
    final wave = peaks(start: 0, end: 1, bands: 1, values: loud(256));
    _RecordingCanvas paint() {
      final canvas = _RecordingCanvas();
      cache.paint(canvas, 'audio', const Rect.fromLTWH(0, 0, 512, 40),
          0, 512, .001, 0, 0, const Color(0xffffffff));
      return canvas;
    }

    reads[1].complete(wave);
    await tester.pump(Duration.zero);
    await tester.pump();
    expect(paint().paths, 0);
    reads[0].complete(wave);
    await tester.pump(Duration.zero);
    await tester.pump();
    for (var frame = 0; frame < 3; frame++) {
      await tester.pump(const Duration(milliseconds: 30));
    }
    final edge = paint().growingPaths.first;
    expect(edge.contains(const Offset(20, 26)), isTrue);
    expect(edge.contains(const Offset(142, 26)), isFalse);
    expect(edge.contains(const Offset(142, 34)), isTrue);
    expect(edge.contains(const Offset(168, 34)), isFalse);

    await tester.pumpAndSettle(const Duration(milliseconds: 16));
    expect(paint().paths, 4);
    expect(tester.hasRunningAnimations, isFalse);
    reads[2].complete(wave);
    await tester.pump(Duration.zero);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 15));
    expect(paint().growingPaths, hasLength(2));
    cache.animate = false;
    expect(paint().paths, 6);
    expect(paint().growingPaths, isEmpty);
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets('a new column rises at the same rate on a short clip and a five-hour fit', (tester) async {
    Future<List<double>> heights(double span, double pixels) async {
      final cache = CutWaveforms(vsync: tester);
      final view = CutWaveView(0, span, span / pixels, span);
      final waiting = Completer<BridgeAudioPeaks>();
      cache.want('audio', 'source', view, (a, b, n) async =>
          a == 0 ? peaks(start: a, end: b, bands: 1, values: loud(n)) : waiting.future);
      cache.keep({'audio'});
      await tester.pump(Duration.zero);
      await tester.pump();
      final result = <double>[];
      for (var i = 0; i < 4; i++) {
        await tester.pump(const Duration(milliseconds: 32));
        final canvas = _RecordingCanvas();
        cache.paint(canvas, 'audio', Rect.fromLTWH(0, 0, pixels, 40),
            0, pixels, span / pixels, 0, 0, const Color(0xffffffff));
        result.add(canvas.growingPaths.first.getBounds().top);
      }
      cache.dispose();
      waiting.complete(peaks(start: 0, end: span, bands: 1, values: loud(8)));
      await tester.pump();
      return result;
    }
    final short = await heights(.06, 60);
    final long = await heights(18900, 1400);
    for (var i = 0; i < short.length; i++) {
      expect(short[i], closeTo(long[i], .01));
      if (i > 0) expect(short[i], lessThan(short[i - 1] - 2));
    }
  });

  testWidgets('an overview already covers a distant pan while its detail is pending', (tester) async {
    final cache = CutWaveforms();
    addTearDown(cache.dispose);
    final first = CutWaveView(0, .4, .001, 25);
    Future<BridgeAudioPeaks> read(double a, double b, int n) async =>
        peaks(start: a, end: b, bands: 1, values: loud(n));
    cache.want('audio', 'source', first, read, warmOverview: true);
    cache.keep({'audio'});
    await tester.pump();
    final far = CutWaveView(19, 19.4, .001, 25);
    final detail = Completer<BridgeAudioPeaks>();
    cache.want('audio', 'source', far, (a, b, n) => detail.future, warmOverview: true);
    cache.keep({'audio'});
    final canvas = _RecordingCanvas();
    cache.paint(canvas, 'audio', const Rect.fromLTWH(0, 0, 25000, 50),
        19000, 19400, .001, 0, 0, const Color(0xffffffff));
    expect(canvas.paths, greaterThan(0));
    detail.complete(await read(19, 19.4, 256));
    await tester.pump();
  });

  testWidgets('a lane reveals new audio once and yields immediately to zoom or reduced motion', (tester) async {
    final wave = peaks(start: 0, end: 1, bands: 1, values: loud(64));
    const key = ValueKey('wave paint');
    final colours = WaveformColours(rest: const Color(0xffffffff),
        low: const Color(0xffffffff), mid: const Color(0xffffffff), high: const Color(0xffffffff));
    Widget lane(BridgeAudioPeaks? data, {double scale = .01, bool still = false}) =>
        MediaQuery(data: MediaQueryData(disableAnimations: still), child: WaveformView(
          paintKey: key, peaks: data,
          painter: (held, reveal) => WaveformPainter(
            peaks: held, reveal: reveal, originSeconds: 0, secondsPerPixel: scale,
            left: 0, right: 100, colours: colours,
          ),
        ));
    Animation<double>? reveal() => (tester.widget<CustomPaint>(find.byKey(key)).painter!
        as WaveformPainter).reveal;
    await tester.pumpWidget(lane(null));
    await tester.pumpWidget(lane(wave));
    await tester.pump(const Duration(milliseconds: 75));
    expect(reveal()!.value, closeTo(75 * 1.8, .01));
    await tester.pumpWidget(lane(wave, scale: .005));
    expect(reveal()?.isCompleted ?? true, isTrue);
    expect(tester.hasRunningAnimations, isFalse);

    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(lane(wave));
    expect(reveal()?.isCompleted ?? true, isTrue);
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(lane(null, still: true));
    await tester.pumpWidget(lane(wave, still: true));
    expect(reveal()?.isCompleted ?? true, isTrue);
    expect(tester.hasRunningAnimations, isFalse);
  });

  testWidgets('moving the Cut viewport exposes cached audio during a build', (tester) async {
    final cache = CutWaveforms(vsync: tester);
    addTearDown(cache.dispose);
    Future<BridgeAudioPeaks> read(double a, double b, int n) async =>
        peaks(start: a, end: b, bands: 1, values: loud(n));
    cache.want('audio', 'source', CutWaveView(0, .4, .001, 2), read);
    cache.keep({'audio'});
    await tester.pump(Duration.zero);
    await tester.pump();
    expect(tester.hasRunningAnimations, isTrue);
    cache.want('audio', 'source', CutWaveView(.1, .4, .001, 2), read);
    cache.keep({'audio'});
    final canvas = _RecordingCanvas();
    cache.paint(canvas, 'audio', const Rect.fromLTWH(0, 0, 2000, 40),
        100, 400, .001, 0, 0, const Color(0xffffffff));
    expect(canvas.paths, greaterThan(0));
    expect(canvas.growingPaths, isEmpty);
    expect(tester.hasRunningAnimations, isFalse);
  });

  group('what a lane draws', () {
    /// A canvas that records the strokes rather than rasterising them: what a
    /// waveform *is* is a column of lines per bucket, so counting those says
    /// more than counting pixels, and it says it in milliseconds.
    const colours = WaveformColours(
      rest: Color(0xff5d8a96),
      low: Color(0xff4a7f9c),
      mid: Color(0xff6fa48c),
      high: Color(0xffaef3e7),
    );

    /// The envelope is drawn at reduced opacity over the same hue as its core,
    /// so a band is told by its colour, not by its alpha. Compared loosely:
    /// a `Paint` keeps its colour as 32-bit floats, so a channel comes back a
    /// few millionths from the double it went in as.
    bool sameHue(Color a, Color b) =>
        (a.r - b.r).abs() < 1e-4 &&
        (a.g - b.g).abs() < 1e-4 &&
        (a.b - b.b).abs() < 1e-4;

    List<_Stroke> strokes(WaveformPainter painter, Size size) {
      final canvas = _RecordingCanvas();
      painter.paint(canvas, size);
      return canvas.lines;
    }

    test('a single wave draws one lane, centred', () {
      final painter = WaveformPainter(
        peaks: peaks(start: 0, end: 1, bands: 1, values: loud(32)),
        originSeconds: 0,
        secondsPerPixel: 1 / 32,
        left: 0,
        right: 32,
        colours: colours,
      );
      final lines = strokes(painter, const Size(32, 32));
      expect(lines, isNotEmpty);
      expect(lines.every((l) => sameHue(l.colour, colours.rest)), isTrue,
          reason: 'the plain wave draws in the waveform colour, not the accent');
      for (final line in lines) {
        expect(line.a.dy, lessThanOrEqualTo(16));
        expect(line.b.dy, greaterThanOrEqualTo(16));
      }
    });

    test('a Cut tile retains a transient narrower than a screen pixel', () {
      final tile = CutWaveTile(0, 1, peaks(start: 0, end: 1, bands: 1,
          values: [0, 0.8, 0.4, 0, 0, 0, 0, 0, 0, 0, 0, 0]), samples: false);
      expect(tile.channels.single.peaks.contains(const Offset(0.125, -0.5)), isTrue);
      expect(tile.channels.single.peaks.contains(const Offset(0.375, -0.5)), isFalse);
    });

    test('a growing stereo waveform unfolds each channel from its own floor', () {
      final held = BridgeAudioPeaks(
        durationSeconds: 1, startSeconds: 0, endSeconds: 1,
        bands: 1, buckets: 100, channels: 2,
        values: Float32List.fromList([...loud(100), ...loud(100)]),
      );
      List<_Stroke> draw(double? distance) => strokes(WaveformPainter(
        peaks: held, reveal: distance == null ? null : AlwaysStoppedAnimation(distance), originSeconds: 0,
        secondsPerPixel: .01, left: 0, right: 100, colours: colours,
      ), const Size(100, 40));
      final settled = draw(null);
      final growing = draw(70);
      // At x=70 the leading edge has not yet crossed the whole clip.
      for (final top in [0.0, 20.0]) {
        _Stroke at(List<_Stroke> wave, double x) =>
            wave.firstWhere((s) => s.a.dx == x && s.a.dy >= top);
        final left = at(growing, 10.5);
        expect(left.b.dy - left.a.dy, greaterThan(0));
        final full = at(settled, 50.5), rising = at(growing, 50.5);
        expect(rising.a.dy, greaterThan(full.a.dy));
        expect(rising.b.dy, lessThan(full.b.dy));
        expect(rising.b.dy - rising.a.dy, greaterThan(0));
      }
      expect(growing.every((s) => s.a.dx < 70), isTrue);
      final finished = draw(400);
      expect(finished.map((s) => (s.a, s.b)), settled.map((s) => (s.a, s.b)));
    });

    /// The stack is drawn *through* the wave, not beside it: every band shares
    /// one lane, so what you read is one silhouette with its inside showing
    /// rather than three small waveforms boxed into thirds.
    test('a multiwave stack shares one lane', () {
      final painter = WaveformPainter(
        peaks: peaks(
          start: 0,
          end: 1,
          bands: 3,
          values: [...loud(8), ...loud(8), ...loud(8)],
        ),
        originSeconds: 0,
        secondsPerPixel: 1 / 24,
        left: 0,
        right: 24,
        colours: colours,
      );
      final lines = strokes(painter, const Size(24, 30));
      expect(lines, isNotEmpty);
      for (final c in [colours.low, colours.mid, colours.high]) {
        final band = lines.where((l) => sameHue(l.colour, c));
        expect(band, isNotEmpty);
        final top = band.map((l) => math.min(l.a.dy, l.b.dy)).reduce(math.min);
        final bottom =
            band.map((l) => math.max(l.a.dy, l.b.dy)).reduce(math.max);
        expect(bottom - top, greaterThan(30 * 0.5),
            reason: 'a band uses the lane, not a third of it');
      }
    });

    test('a wave stops where its bar does', () {
      final painter = WaveformPainter(
        peaks: peaks(start: 0, end: 1, bands: 1, values: loud(32)),
        originSeconds: 0,
        secondsPerPixel: 1 / 32,
        left: 16,
        right: 32,
        colours: colours,
      );
      for (final line in strokes(painter, const Size(32, 16))) {
        expect(line.a.dx, greaterThanOrEqualTo(16));
      }
    });

    /// The lane is the widest thing on the table and the Audio workspace opens
    /// ten of them. A line at a time was a draw call a column a band —
    /// tens of thousands a frame — so a band goes down in one call now, and
    /// the wave it draws is the wave it always drew.
    test('a band is drawn in one call, however many columns it has', () {
      final canvas = _RecordingCanvas();
      WaveformPainter(
        peaks: peaks(
          start: 0,
          end: 1,
          bands: 3,
          values: [...loud(600), ...loud(600), ...loud(600)],
        ),
        originSeconds: 0,
        secondsPerPixel: 1 / 600,
        left: 0,
        right: 600,
        colours: colours,
      ).paint(canvas, const Size(600, 30));
      expect(canvas.lines.length, greaterThan(1500),
          reason: 'every column of every band is still drawn');
      expect(canvas.calls, 3, reason: 'one call a band');
    });

    test('an old overview at deep zoom stays bounded and reuses its drawing', () {
      final canvas = _RecordingCanvas();
      final painter = WaveformPainter(
        peaks: peaks(start: 0, end: 1, bands: 1, values: loud(32)),
        originSeconds: 0, secondsPerPixel: 1e-8, left: 0, right: 1e8, colours: colours,
      );
      painter.paint(canvas, const Size(1e8, 24));
      expect(canvas.lines.length, 64);
      final geometry = canvas.lastPoints;
      painter.paint(canvas, const Size(1e8, 24));
      expect(identical(canvas.lastPoints, geometry), isTrue);
    });

    test('no peaks, or empty peaks, draw nothing at all', () {
      for (final held in [
        null,
        peaks(start: 0, end: 1, bands: 1, values: const []),
      ]) {
        final painter = WaveformPainter(
          peaks: held,
          originSeconds: 0,
          secondsPerPixel: 1 / 32,
          left: 0,
          right: 32,
          colours: colours,
        );
        expect(strokes(painter, const Size(32, 16)), isEmpty);
      }
    });
  });
}

class _Stroke {
  final Offset a;
  final Offset b;
  final Color colour;
  const _Stroke(this.a, this.b, this.colour);
}

class _RecordingCanvas implements Canvas {
  final List<_Stroke> lines = [];
  final List<Path> growingPaths = [];
  final List<Path> solidPaths = [];

  @override
  Rect getLocalClipBounds() => Rect.largest;

  Float32List? lastPoints;
  int calls = 0;
  int paths = 0;
  double lineAlpha = 0;

  @override
  void drawPath(Path path, Paint paint) {
    paths++;
    if (paint.style == PaintingStyle.stroke) lineAlpha = paint.color.a;
    (paint.shader != null ? growingPaths : solidPaths).add(path);
  }

  @override
  void drawLine(Offset p1, Offset p2, Paint paint) {
    calls++;
    lines.add(_Stroke(p1, p2, paint.color));
  }

  /// The painter batches a band's columns into one call; a pair of points is
  /// the line it used to draw one at a time, so the recorded list reads the
  /// same either way.
  @override
  void drawRawPoints(PointMode pointMode, Float32List points, Paint paint) {
    calls++;
    lastPoints = points;
    for (var i = 0; i + 3 < points.length; i += 4) {
      lines.add(_Stroke(Offset(points[i], points[i + 1]),
          Offset(points[i + 2], points[i + 3]), paint.color));
    }
  }

  @override
  dynamic noSuchMethod(Invocation invocation) => null;
}
