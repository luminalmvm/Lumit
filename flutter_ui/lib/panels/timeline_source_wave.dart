import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable, kIsWeb;
import 'package:flutter/widgets.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/project_item.dart';
import 'graph_maths.dart';
import '../state/group_clock.dart';
import '../theme/theme.dart' show WaveformColours;
import 'source_waveform.dart';
import 'timeline_assets.dart';
import 'timeline_extras_frb.dart' show TimelineAxis;
import 'waveform_frb.dart';
import 'waveform_reveal.dart';

class TimelineSourceWaves {
  TimelineSourceWaves(Object owner, TickerProvider vsync, this.refresh)
      : assets = TimelineAssets.of(owner),
        views = SourceWaveViews(SourceWaveStore.of(owner), vsync) {
    assets.addListener(refresh);
  }

  final SourceWaveViews views;
  final TimelineAssets assets;
  final VoidCallback refresh;

  void motion(BuildContext context, {required bool playing}) {
    views.animate = !playing && waveRevealEnabled(context);
    views.paused = playing;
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
    required bool multiwave,
    required (double, double) bounds,
    Object? mapping,
    Iterable<double> turns = const [],
  }) {
    final asset = assets.get(source, revision);
    if (asset == null) {
      views.forget(id);
      return;
    }
    final key = (asset.version, streams.join(','), multiwave);
    views.want(
      id,
      row,
      key,
      time,
      start,
      end,
      step,
      (page, samples, background) async {
        final response = await asset.source.waveformPage(
            page: page,
            samples: samples,
            multiwave: multiwave,
            streams: streams,
            background: background);
        asset.accept(response.$1);
        return response;
      },
      bands: multiwave ? 3 : 1,
      open: (first, last) async {
        final (status, index) = await asset.source
            .openWaveformSource(first: first, last: last, streams: streams, multiwave: multiwave);
        if (!asset.accept(status) || index == null) return null;
        return (
          first: index.first,
          last: index.last,
          query: (samples) => index.source.columns(samples: samples),
        );
      },
      restore: (page, pages, background) async {
        final (status, count, bytes) = await asset.source.cachedWaveformRun(
            page: page, pages: pages, streams: streams, multiwave: multiwave, background: background);
        asset.accept(status);
        return (count, bytes);
      },
      mapping: mapping,
      turns: turns,
      warm: bounds,
    );
  }

  static bool canDrawClip(BridgeClip clip) =>
      !kIsWeb &&
      !clip.sourceIsComp &&
      clip.solid == null &&
      !clip.sourceIsAdjustment;

  void clip(
    String id,
    String row,
    LayerReference layer,
    BridgeClip clip,
    double start,
    double end,
    double step, {
    required int revision,
    required bool multiwave,
  }) {
    if (step <= 0 || end <= start) return;
    final clock = assets.clocks.visible(clip, start, end, (end - start) / step);
    if (clock == null) {
      views.forget(id);
      return;
    }
    final source = FootageReference(
        internalproject: layer.internalprojectId, internalid: clip.source);
    footage(
      id,
      row,
      source,
      clip.waveformStreams ?? const [],
      clock.time,
      start,
      end,
      step,
      revision: revision,
      multiwave: multiwave,
      bounds: clock.sourceBounds,
      mapping: clip.retimed ? clock.identity : rationalSeconds(clip.sourceIn),
      turns: clock.turns,
    );
  }

  static FootageReference? directLayer(BridgeLayerEntry entry) {
    final layer = entry.info;
    if (kIsWeb || layer.retime != null || layer.clips.isNotEmpty ||
        clockOf(entry.layer) != null) {
      return null;
    }
    return switch (layer.source) {
      ItemReference_Footage(:final field0) => field0,
      _ => null,
    };
  }

  void dispose() {
    assets.removeListener(refresh);
    views.dispose();
  }
}

class SourceWavePainter extends CustomPainter {
  SourceWavePainter({
    required this.views,
    required this.id,
    required String row,
    required this.scroll,
    required this.contentLeft,
    this.axis,
    required this.start,
    required this.end,
    required this.step,
    required this.colour,
    required this.colours,
    required this.style,
    required this.gainDb,
    this.splitFrom,
    this.shift = 0,
    this.height,
    this.full,
    this.columns,
    this.reveal,
    this.pinned = false,
  }) : super(
            repaint: Listenable.merge(
                [views.animationFor(row), scroll, columns, reveal]));

  final SourceWaveViews views;
  final String id;
  final ScrollController? scroll;
  final TimelineAxis? axis;
  final (String, double)? splitFrom;
  final double contentLeft, start, end, step, gainDb, shift;
  final double? height;
  final Color colour;
  final WaveformColours colours;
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
    final left = laidOut
        ? (axis?.viewLeft(position.pixels, position.viewportDimension) ??
                position.pixels) -
            contentLeft
        : 0.0;
    final right = pinned
        ? left + size.width
        : laidOut
            ? left + position.viewportDimension
            : size.width;
    final h = height ?? size.height;
    views.paint(
      canvas,
      id,
      Rect.fromLTWH(start, size.height - h, end - start, h),
      math.max(start, left),
      math.min(end, right),
      step,
      shift,
      gainDb,
      colour,
      style: style,
      colours: colours,
      full: full,
      splitFrom: splitFrom,
      columnsOf: columns?.value,
      destinationLeft: pinned ? left : 0,
      reveal: reveal?.value ?? 1,
    );
  }

  @override
  bool hitTest(Offset position) => false;

  @override
  bool shouldRepaint(SourceWavePainter old) =>
      (
        views,
        id,
        splitFrom,
        scroll,
        axis,
        contentLeft,
        start,
        end,
        step,
        gainDb,
        shift,
        height,
        colour,
        colours,
        style,
        full,
        columns,
        reveal,
        pinned
      ) !=
      (
        old.views,
        old.id,
        old.splitFrom,
        old.scroll,
        old.axis,
        old.contentLeft,
        old.start,
        old.end,
        old.step,
        old.gainDb,
        old.shift,
        old.height,
        old.colour,
        old.colours,
        old.style,
        old.full,
        old.columns,
        old.reveal,
        old.pinned
      );
}
