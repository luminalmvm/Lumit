part of 'viewer_panel_frb.dart';

class SourceTimeline extends StatefulWidget {
  const SourceTimeline({
    super.key,
    required this.view,
    required this.frames,
    required this.facts,
    required this.onSeek,
    required this.detached,
    this.markers = const [],
    this.audioPath,
    this.bottomInset = 0,
    this.onMenu,
  });

  final ViewerSurface view;
  final int frames;
  final BridgeMediaInfo facts;
  final ValueChanged<int> onSeek;
  final List<int> markers;
  final String? audioPath;
  final double bottomInset;
  final void Function(Offset at, int? near)? onMenu;
  final bool detached;

  @override
  State<SourceTimeline> createState() => _SourceTimelineState();
}

class _SourceTimelineState extends State<SourceTimeline> {
  final snap = PlayheadSnap();
  RegionDrag? drag;
  FrameRegion? preview;
  int? pointer;
  double origin = 0;
  bool moved = false;
  bool overEdge = false;
  int get count => widget.frames < 1 ? 1 : widget.frames;

  FrameRegion? get region {
    final view = widget.view;
    if (view.sourceIn == null && view.sourceOut == null) return null;
    return (start: view.sourceIn ?? 0, end: (view.sourceOut ?? count - 1) + 1);
  }

  void seek(TimelineAxis axis, double x) {
    final frame = axis.frameAtExact(x).floor().clamp(0, count - 1);
    widget.onSeek(frame);
    final path = widget.audioPath;
    if (moved && path != null && !context.read<LumitUiState>().playing.value) {
      final facts = widget.facts;
      scrubSource(
          path: path,
          frame: frame,
          rate: BridgeSequenceRate(fpsNum: facts.fpsNum, fpsDen: facts.fpsDen));
    }
  }

  void down(TimelineAxis axis, PointerDownEvent e) {
    if (pointer != null ||
        (e.buttons != kPrimaryMouseButton &&
            e.buttons != kSecondaryMouseButton)) {
      return;
    }
    pointer = e.pointer;
    origin = e.localPosition.dx;
    moved = false;
    final secondary = e.buttons == kSecondaryMouseButton;
    final edge = secondary ||
            HardwareKeyboard.instance.isControlPressed ||
            HardwareKeyboard.instance.isMetaPressed
        ? null
        : RegionDrag.edgeAt(axis, origin, region);
    if (secondary || edge != null) {
      drag = RegionDrag(axis, origin, left: edge, region: region);
      snap.begin(axis.frameAtExact(origin + drag!.offset));
    } else {
      seek(axis, origin);
    }
  }

  void move(TimelineAxis axis, PointerMoveEvent e) {
    if (e.pointer != pointer) return;
    final x = e.localPosition.dx;
    if (!moved && (origin - x).abs() <= 3) return;
    if (!moved && drag == null) playheadDragged(true);
    moved = true;
    final current = drag;
    if (current == null) {
      seek(axis, x);
      return;
    }
    final raw = axis.frameAtExact(x + current.offset);
    final caught = snap.update(
        frame: raw,
        perFrame: axis.perFrame,
        lastFrame: count,
        includePlayhead: true,
        enabled: !HardwareKeyboard.instance.isShiftPressed,
        targets: [
          SnapTarget(widget.view.sourceFrame.toDouble(), SnapKind.playhead),
          for (final m in widget.markers)
            SnapTarget(m.toDouble(), SnapKind.marker),
        ]);
    final span = current.span((caught?.frame ?? raw).round(), count);
    if (span != preview) setState(() => preview = span);
  }

  void finish({required bool commit}) {
    if (pointer == null) return;
    if (moved && drag == null) {
      playheadDragged(false);
      if (widget.audioPath case final path?) scrubSource(path: path);
    }
    final span = preview;
    final created = drag != null && drag!.left == null;
    pointer = null;
    drag = null;
    if (span != null) {
      setState(() => preview = null);
      if (commit && span.end > span.start) {
        context
            .read<LumitUiState>()
            .setSourceRegion(widget.view, start: span.start, end: span.end);
        if (created) widget.onSeek(span.start);
      }
    }
  }

  @override
  void dispose() {
    preview = null;
    finish(commit: false);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final facts = widget.facts;
    final fps = facts.fpsDen > 0 ? facts.fpsNum / facts.fpsDen : 0.0;
    final path = widget.audioPath;
    final ruler = t.density.ruler;
    return SizedBox(
        height: path == null ? ruler : null,
        child: LayoutBuilder(builder: (context, box) {
          final axis = TimelineAxis(
              frames: count,
              width: box.maxWidth,
              inset: TimelineAxis.padFor(t));
          final rulerTop = math.max(0.0, box.maxHeight - ruler);
          final span = preview ?? region;
          final at = axis.xOf(widget.view.sourceFrame);
          int? markerAt(double x) {
            final index =
                widget.markers.indexWhere((f) => (axis.xOf(f) - x).abs() <= 4);
            return index < 0 ? null : index;
          }

          final menu = widget.onMenu;
          return MouseRegion(
              cursor: overEdge || drag?.left != null
                  ? SystemMouseCursors.resizeLeftRight
                  : MouseCursor.defer,
              onHover: (e) {
                final hit =
                    RegionDrag.edgeAt(axis, e.localPosition.dx, span) != null;
                if (hit != overEdge) setState(() => overEdge = hit);
              },
              onExit: (_) {
                if (overEdge) setState(() => overEdge = false);
              },
              child: GestureDetector(
                onSecondaryTapUp: menu == null
                    ? null
                    : (e) {
                        if (!moved) {
                          menu(e.globalPosition, markerAt(e.localPosition.dx));
                        }
                      },
                child: Listener(
                  key: ValueKey(path == null
                      ? 'footage-source-strip'
                      : 'source-waveform'),
                  behavior: HitTestBehavior.opaque,
                  onPointerDown: (e) => down(axis, e),
                  onPointerMove: (e) => move(axis, e),
                  onPointerUp: (e) {
                    if (e.pointer == pointer) finish(commit: true);
                  },
                  onPointerCancel: (e) {
                    if (e.pointer == pointer) finish(commit: false);
                  },
                  child: Container(
                    decoration: path == null
                        ? viewerStripDecoration(t, widget.detached)
                        : null,
                    clipBehavior: path == null && widget.detached
                        ? Clip.antiAlias
                        : Clip.none,
                    child: Stack(fit: StackFit.expand, children: [
                      Positioned(
                          left: 0,
                          right: 0,
                          top: rulerTop,
                          height: ruler,
                          child: RepaintBoundary(
                              child: CustomPaint(
                                  painter: TimelineTicksPainter(
                                      axis: axis,
                                      fps: fps,
                                      start:
                                          fps <= 0 ? 0 : facts.startFrame / fps,
                                      inset: t.m.timeline.headRound
                                          ? PlayheadMarker.halfWidthOf(t) + 2
                                          : 4,
                                      tick: t.m.lineStrong,
                                      label: t.mono.copyWith(
                                          fontSize: 9, color: t.textMuted))))),
                      if (path != null &&
                          rulerTop > 12 &&
                          facts.duration.den > 0)
                        Positioned(
                            left: axis.inset,
                            right: axis.inset,
                            top: 6,
                            bottom: ruler +
                                (rulerTop > widget.bottomInset + 24
                                    ? widget.bottomInset + 6
                                    : 6),
                            child: MediaWaveform(
                                key: ValueKey(path),
                                path: path,
                                seconds:
                                    facts.duration.num / facts.duration.den)),
                      for (final m in widget.markers)
                        Positioned(
                            left: axis.xOf(m) - 1,
                            top: rulerTop,
                            height: ruler / 2,
                            width: 2,
                            child: ColoredBox(color: t.marker)),
                      RegionShade(axis: axis, region: span),
                      Positioned(
                          left: at - PlayheadMarker.halfWidthOf(t),
                          top: 0,
                          bottom: 0,
                          child: const PlayheadMarker()),
                      if (span != null && span.start < span.end)
                        Positioned(
                            left: 0,
                            right: 0,
                            height: 12,
                            bottom: 0,
                            child: IgnorePointer(
                                child:
                                    RegionHandles(axis: axis, region: span))),
                    ]),
                  ),
                ),
              ));
        }));
  }
}
