import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../state/ui_state.dart';
import '../widgets/controls.dart' show ThemeScope;
import '../widgets/marquee.dart' show marqueeWashAlpha;
import 'timeline_extras_frb.dart';

typedef FrameRegion = ({int start, int end});

class RegionDrag {
  final int anchor;
  final bool? left;
  final double offset;

  RegionDrag(TimelineAxis axis, double x, {this.left, FrameRegion? region})
      : anchor = left == null || region == null
            ? axis.frameAt(x).clamp(0, axis.frames)
            : left
                ? region.end
                : region.start,
        offset = left == null || region == null
            ? 0
            : axis.xOf(left ? region.start : region.end) - x;

  static bool? edgeAt(TimelineAxis axis, double x, FrameRegion? region) {
    if (region == null) return null;
    final a = (x - axis.xOf(region.start)).abs();
    final b = (x - axis.xOf(region.end)).abs();
    return math.min(a, b) <= 5 ? a <= b : null;
  }

  FrameRegion span(int frame, int frames) {
    final a = anchor.clamp(0, frames);
    var b = frame.clamp(0, frames);
    if (left == true) b = math.min(b, a - 1).clamp(0, frames);
    if (left == false) b = math.max(b, a + 1).clamp(0, frames);
    return (start: math.min(a, b), end: math.max(a, b));
  }
}

class RegionShade extends StatelessWidget {
  const RegionShade({super.key, required this.axis, required this.region});
  final TimelineAxis axis;
  final FrameRegion? region;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final spec = ThemeScope.of(context).motion.makeWay;
    final span = region;
    return IgnorePointer(
        child: AnimatedSwitcher(
            duration: Duration.zero,
            switchOutCurve: FlippedCurve(spec.exit.curve),
            reverseDuration: spec.exit.duration,
            child: span == null || span.start >= span.end
                ? null
                : Stack(children: [
                    Positioned(
                      left: axis.xOf(span.start),
                      width: axis.xOf(span.end) - axis.xOf(span.start),
                      top: 0,
                      bottom: 0,
                      child: DecoratedBox(
                          decoration: BoxDecoration(
                        color: t.m.inkAt(marqueeWashAlpha),
                        border: Border.symmetric(
                            vertical:
                                BorderSide(color: t.m.ink, width: t.m.edge)),
                      )),
                    )
                  ])));
  }
}

class TimelineTimeSelection extends StatelessWidget {
  const TimelineTimeSelection({
    super.key,
    required this.axis,
    required this.ui,
    required this.preview,
  });

  final TimelineAxis axis;
  final LumitUiState ui;
  final ValueListenable<({int start, int end})?> preview;

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
        child: AnimatedBuilder(
            animation: Listenable.merge([preview, ui.cutTimeSelection]),
            builder: (context, _) {
              final selected = ui.activeCutTimeSelection;
              return RegionShade(
                  axis: axis,
                  region: preview.value ??
                      (selected == null
                          ? null
                          : (start: selected.start, end: selected.end)));
            }));
  }
}

class TimelineRangeHandles extends StatelessWidget {
  const TimelineRangeHandles({
    super.key,
    required this.axis,
    required this.ui,
    required this.preview,
    required this.onDown,
    required this.onMove,
    required this.onUp,
    required this.onCancel,
  });

  final TimelineAxis axis;
  final LumitUiState ui;
  final ValueListenable<({int start, int end})?> preview;
  final void Function(PointerDownEvent, bool) onDown;
  final PointerMoveEventListener onMove;
  final PointerUpEventListener onUp;
  final VoidCallback onCancel;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Positioned(
      top: t.density.ruler - 12,
      left: 0,
      right: 0,
      height: 12,
      child: AnimatedBuilder(
        animation: Listenable.merge([preview, ui.cutTimeSelection]),
        builder: (context, _) {
          final selection = ui.activeCutTimeSelection;
          final start = preview.value?.start ?? selection?.start;
          final end = preview.value?.end ?? selection?.end;
          if (start == null || end == null || start >= end) {
            return const SizedBox.shrink();
          }
          return RegionHandles(
              axis: axis,
              region: (start: start, end: end),
              onDown: onDown,
              onMove: onMove,
              onUp: onUp,
              onCancel: onCancel);
        },
      ),
    );
  }
}

class RegionHandles extends StatelessWidget {
  const RegionHandles(
      {super.key,
      required this.axis,
      required this.region,
      this.onDown,
      this.onMove,
      this.onUp,
      this.onCancel});
  final TimelineAxis axis;
  final FrameRegion region;
  final void Function(PointerDownEvent, bool)? onDown;
  final PointerMoveEventListener? onMove;
  final PointerUpEventListener? onUp;
  final VoidCallback? onCancel;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final a = axis.xOf(region.start);
    final b = axis.xOf(region.end);
    final inside = ((b - a) / 2).clamp(0.0, 6.0);
    return Stack(children: [
      Positioned(
        left: a,
        width: b - a,
        bottom: 0,
        height: 2,
        child: IgnorePointer(child: ColoredBox(color: t.m.inkAt(0.5))),
      ),
      for (final left in [true, false])
        Positioned(
          key: ValueKey(left ? 'ctl-region-start' : 'ctl-region-end'),
          left: left ? a - 6 : b - inside,
          width: 6 + inside,
          top: 0,
          bottom: 0,
          child: MouseRegion(
            cursor: SystemMouseCursors.resizeLeftRight,
            child: Listener(
              behavior: HitTestBehavior.opaque,
              onPointerDown: (event) => onDown?.call(event, left),
              onPointerMove: onMove,
              onPointerUp: onUp,
              onPointerCancel: (_) => onCancel?.call(),
              child: Align(
                alignment: Alignment.bottomLeft,
                child: Padding(
                  padding: EdgeInsets.only(
                      left: left ? 4 : (inside - 2).clamp(0.0, 4.0)),
                  child: Container(
                    width: 4,
                    height: 9,
                    decoration: BoxDecoration(
                      color: t.m.ink,
                      borderRadius: BorderRadius.circular(2),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
    ]);
  }
}
