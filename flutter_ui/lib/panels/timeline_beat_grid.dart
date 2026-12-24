import 'dart:ui' show Canvas, Color, Offset, Paint, Path, Rect, Size;

import 'package:flutter/widgets.dart' show ScrollPosition;

import '../src/rust/api/beats.dart';

const double beatLineMinGap = 8;
const double beatLineFullGap = 16;

enum BeatLevel { bar, beat, half, quarter }

class BeatGridLines {
  static const double _fastestBpm = 1000;
  static const double _farthestSeconds = 1e9;

  final double bpm;
  final double phaseSeconds;
  final int beatsPerBar;
  final double fps;
  final int first;
  final int length;

  const BeatGridLines._({
    this.bpm = 0,
    this.phaseSeconds = 0,
    this.beatsPerBar = 1,
    this.fps = 0,
    this.first = 0,
    this.length = 0,
  });

  static const none = BeatGridLines._();

  factory BeatGridLines.of(
    BridgeBeatGrid? grid, {
    required double fps,
    required int frames,
  }) {
    if (grid == null ||
        !grid.byHand ||
        !(grid.bpm > 0 && grid.bpm <= _fastestBpm) ||
        grid.beatsPerBar <= 0 ||
        !(grid.phaseSeconds.abs() < _farthestSeconds) ||
        fps <= 0 ||
        frames <= 0) {
      return none;
    }
    double frameOf(int quarter) =>
        _frame(grid.phaseSeconds, grid.bpm, fps, quarter);
    int quarterNear(double seconds) =>
        ((seconds - grid.phaseSeconds) * grid.bpm / 15).floor();
    var first = quarterNear(0) - 1;
    while (frameOf(first) < 0) {
      first++;
    }
    var last = quarterNear(frames / fps) + 1;
    while (frameOf(last) >= frames) {
      last--;
    }
    return BeatGridLines._(
      bpm: grid.bpm,
      phaseSeconds: grid.phaseSeconds,
      beatsPerBar: grid.beatsPerBar,
      fps: fps,
      first: first,
      length: last < first ? 0 : last - first + 1,
    );
  }

  static double _frame(double phase, double bpm, double fps, int quarter) =>
      ((phase + quarter / 4 * 60 / bpm) * fps).roundToDouble();

  double frameAt(int index) => _frame(phaseSeconds, bpm, fps, first + index);

  BeatLevel levelAt(int index) {
    final quarter = first + index;
    if (quarter % (4 * beatsPerBar) == 0) return BeatLevel.bar;
    if (quarter % 4 == 0) return BeatLevel.beat;
    return quarter.isEven ? BeatLevel.half : BeatLevel.quarter;
  }

  int _quartersIn(BeatLevel level) => switch (level) {
        BeatLevel.bar => 4 * beatsPerBar,
        BeatLevel.beat => 4,
        BeatLevel.half => 2,
        BeatLevel.quarter => 1,
      };

  double gapAt(BeatLevel level, double perFrame) =>
      _quartersIn(level) * 15 / bpm * fps * perFrame;

  double minPerFrame(BeatLevel level) {
    final gap = switch (level) {
      BeatLevel.bar || BeatLevel.beat => beatLineMinGap,
      BeatLevel.half || BeatLevel.quarter => beatLineFullGap,
    };
    return gap / gapAt(level, 1);
  }

  (int, int) indicesIn(double from, double to) {
    int index(double frame) =>
        ((frame.clamp(0, 1e12) / fps - phaseSeconds) * bpm / 15).floor() -
        first;
    return (
      (index(from) - 1).clamp(0, length),
      (index(to) + 3).clamp(0, length),
    );
  }

  Iterable<({double frame, BeatLevel level})> shownAt(
    double perFrame, {
    double from = 0,
    double to = double.infinity,
  }) sync* {
    if (length == 0) return;
    final finest = BeatLevel.values
        .lastWhere((l) => perFrame >= minPerFrame(l), orElse: () => BeatLevel.bar);
    if (perFrame < minPerFrame(finest)) return;
    final step = _quartersIn(finest);
    final (start, end) = indicesIn(from, to);
    for (var i = start + (-first - start) % step; i < end; i += step) {
      yield (frame: frameAt(i), level: levelAt(i));
    }
  }

  Iterable<double> get beatFrames sync* {
    for (var i = -first % 4; i < length; i += 4) {
      yield frameAt(i);
    }
  }

  @override
  bool operator ==(Object other) =>
      other is BeatGridLines &&
      other.bpm == bpm &&
      other.phaseSeconds == phaseSeconds &&
      other.beatsPerBar == beatsPerBar &&
      other.fps == fps &&
      other.first == first &&
      other.length == length;

  @override
  int get hashCode =>
      Object.hash(bpm, phaseSeconds, beatsPerBar, fps, first, length);
}

typedef BeatWindow = ({double from, double to});

const BeatWindow wholeBeatWindow = (from: 0, to: double.infinity);

BeatWindow beatWindowOf(ScrollPosition? position) {
  if (position == null ||
      !position.hasPixels ||
      !position.hasViewportDimension ||
      position.viewportDimension <= 0) {
    return wholeBeatWindow;
  }
  final page = position.viewportDimension;
  final at = (position.pixels / page).floor();
  return (from: (at - 1) * page, to: (at + 3) * page);
}

void paintBeatTicks(
  Canvas canvas,
  Size size, {
  required BeatGridLines lines,
  required double perFrame,
  required double Function(num frame) xOf,
  required Color fill,
  required double pointHeight,
  required double from,
  required double to,
}) {
  final base = size.height;
  final beats = Path();
  final parts = Path();
  for (final line in lines.shownAt(perFrame, from: from, to: to)) {
    final x = xOf(line.frame);
    if (line.level == BeatLevel.bar || line.level == BeatLevel.beat) {
      beats.addPolygon([
        Offset(x - 3, base),
        Offset(x + 3, base),
        Offset(x, base - pointHeight),
      ], true);
    } else {
      final height = line.level == BeatLevel.half ? 3.0 : 2.0;
      parts.addRect(Rect.fromLTWH(x - 0.5, base - height, 1, height));
    }
  }
  canvas
    ..drawPath(beats, Paint()..color = fill)
    ..drawPath(parts, Paint()..color = fill.withValues(alpha: 0.6));
}
