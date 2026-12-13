import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable, kIsWeb;
import 'package:flutter/widgets.dart';

import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/project_item.dart';
import 'graph_maths.dart';
import 'source_waveform.dart';
import 'waveform_frb.dart';
import 'waveform_reveal.dart';

class TimelineSourceWaves {
  TimelineSourceWaves(Object owner, TickerProvider vsync)
      : views = SourceWaveViews(SourceWaveStore.of(owner), vsync);

  final SourceWaveViews views;
  final _paths = <FootageReference, String>{};
  int? _revision;

  void motion(BuildContext context, {required bool playing}) {
    views.animate = !playing && waveRevealEnabled(context);
    views.paused = playing;
  }

  void _mediaChanged(int revision) {
    if (_revision == revision) return;
    _paths.clear();
    _revision = revision;
  }

  void footage(
    String id,
    String row,
    FootageReference source,
    List<int> streams,
    double Function(double) time,
    double start,
    double end,
    double step, {
    required int revision,
    required (double, double) bounds,
    Object? mapping,
    Iterable<double> turns = const [],
  }) {
    _mediaChanged(revision);
    final key = (source, _paths.putIfAbsent(source, source.filePath), streams.join(','));
    views.want(
      id,
      row,
      key,
      time,
      start,
      end,
      step,
      (page, samples) => source.waveformPage(page: page, samples: samples, streams: streams),
      open: (first, last) async {
        final index = await source.openWaveformSource(first: first, last: last, streams: streams);
        return index == null ? null : (samples) => index.columns(samples: samples);
      },
      restore: (page, pages, background) => source.cachedWaveformRun(
          page: page, pages: pages, streams: streams, background: background),
      mapping: mapping,
      turns: turns,
      warm: bounds,
    );
  }

  static bool canDrawClip(BridgeClip clip) =>
      !kIsWeb && !clip.sourceIsComp && !clip.sourceIsSolid && !clip.sourceIsAdjustment;

  void clip(
    String id,
    String row,
    LayerReference layer,
    BridgeClip clip,
    double start,
    double end,
    double step, {
    required int revision,
  }) {
    final source = FootageReference(internalproject: layer.internalprojectId, internalid: clip.source);
    final srcIn = rationalSeconds(clip.sourceIn);
    final srcOut = rationalSeconds(clip.sourceOut);
    double sourceTime(double t) => clip.retimed
        ? evaluateScalar(clip.retime, t).clamp(math.min(srcIn, srcOut), math.max(srcIn, srcOut))
        : srcIn + t;
    footage(id, row, source, clip.waveformStreams ?? const [], sourceTime, start, end, step,
      revision: revision,
      bounds: (srcIn, srcOut),
      mapping: clip.retimed ? clip.retime : srcIn,
      turns: clip.retimed ? keysOf(clip.retime).map((key) => rationalSeconds(key.time)) : const [],
    );
  }

  static FootageReference? directLayer(BridgeLayerInfo layer) {
    if (kIsWeb || layer.retime != null || layer.clips.isNotEmpty) return null;
    return switch (layer.source) {
      ItemReference_Footage(:final field0) => field0,
      _ => null,
    };
  }

  void dispose() => views.dispose();
}

class SourceWavePainter extends CustomPainter {
  SourceWavePainter({
    required this.views,
    required this.id,
    required String row,
    required this.scroll,
    required this.contentLeft,
    required this.start,
    required this.end,
    required this.step,
    required this.colour,
    required this.style,
    required this.gainDb,
    this.shift = 0,
    this.height,
    this.full,
    this.columns,
    this.reveal,
    this.pinned = false,
  }) : super(repaint: Listenable.merge([views.animationFor(row), scroll, columns, reveal]));

  final SourceWaveViews views;
  final String id;
  final ScrollController? scroll;
  final double contentLeft, start, end, step, gainDb, shift;
  final double? height;
  final Color colour;
  final Color? full;
  final WaveformStyle style;
  final ValueListenable<SourceWaveQuery?>? columns;
  final Animation<double>? reveal;
  final bool pinned;

  @override
  void paint(Canvas canvas, Size size) {
    if (step <= 0) return;
    final position = scroll?.positions.firstOrNull;
    final laidOut = position != null && position.hasContentDimensions;
    final left = laidOut ? position.pixels - contentLeft : 0.0;
    final right = pinned ? left + size.width :
        laidOut ? left + position.viewportDimension : size.width;
    final h = height ?? size.height;
    views.paint(
      canvas, id, Rect.fromLTWH(start, size.height - h, end - start, h),
      math.max(start, left), math.min(end, right), step, shift, gainDb, colour,
      style: style, full: full, columnsOf: columns?.value,
      destinationLeft: pinned ? left : 0,
      reveal: reveal?.value ?? 1,
    );
  }

  @override
  bool hitTest(Offset position) => false;

  @override
  bool shouldRepaint(SourceWavePainter old) =>
      (views, id, scroll, contentLeft, start, end, step, gainDb, shift, height, colour, style, full, columns, reveal, pinned) !=
      (old.views, old.id, old.scroll, old.contentLeft, old.start, old.end, old.step,
        old.gainDb, old.shift, old.height, old.colour, old.style, old.full, old.columns, old.reveal, old.pinned);
}
