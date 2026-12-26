import 'dart:async';

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show PointMode;

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:lumit_flutter/panels/waveform_frb.dart';
import 'package:lumit_flutter/panels/waveform_view.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/theme/theme.dart';

/// Peaks shaped as the bridge returns them: `bands Ã— buckets` triples.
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
      // Roughly a bucket per pixel either way â€” the detail comes from the
      // window shrinking, which is exactly what the old fixed-bucket lane
      // could not do.
      expect(wide.buckets, greaterThanOrEqualTo(800));
      expect(close.buckets, greaterThanOrEqualTo(800));
      final wideDensity = wide.buckets / (wide.endSeconds - wide.startSeconds);
      final closeDensity =
          close.buckets / (close.endSeconds - close.startSeconds);
      expect(closeDensity, greaterThan(wideDensity * 5));
    }));

    test('the bucket count never exceeds what the engine will give', () {
      final r = WaveformRequest.forView(
          startSeconds: 0, endSeconds: 1, pixels: 100000)!;
      expect(r.buckets, lessThanOrEqualTo(maxPeakBuckets));
    });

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
      final centres = <double>[];
      for (final c in [colours.low, colours.mid, colours.high]) {
        final band = lines.where((l) => sameHue(l.colour, c));
        expect(band, isNotEmpty);
        final top = band.map((l) => math.min(l.a.dy, l.b.dy)).reduce(math.min);
        final bottom =
            band.map((l) => math.max(l.a.dy, l.b.dy)).reduce(math.max);
        expect(bottom - top, greaterThan(30 * 0.5),
            reason: 'a band uses the lane, not a third of it');
        centres.add((top + bottom) / 2);
      }
      expect(centres.every((c) => (c - centres.first).abs() < 0.01), isTrue,
          reason: 'centred bands share one centre line');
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
    /// ten of them. A line at a time was a draw call a column a band â€”
    /// tens of thousands a frame â€” so a band goes down in one call now, and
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
