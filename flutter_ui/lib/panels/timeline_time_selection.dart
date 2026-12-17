import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../state/ui_state.dart';
import '../widgets/controls.dart' show ThemeScope;
import '../widgets/marquee.dart' show marqueeWashAlpha, retractSelection;
import 'timeline_extras_frb.dart';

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
    final t = ThemeScope.of(context).theme;
    final spec = ThemeScope.of(context).motion.makeWay;
    return Positioned.fill(child: IgnorePointer(child: AnimatedBuilder(
      animation: Listenable.merge([preview, ui.cutTimeSelection]),
      builder: (context, _) {
        final selection = ui.activeCutTimeSelection;
        final start = preview.value?.start ?? selection?.start;
        final end = preview.value?.end ?? selection?.end;
        return AnimatedSwitcher(
          duration: Duration.zero,
          transitionBuilder: retractSelection,
          switchOutCurve: FlippedCurve(spec.exit.curve),
          reverseDuration: spec.exit.duration,
          child: start == null || end == null || start >= end
              ? null : Positioned(
          left: axis.xOf(start),
          width: axis.xOf(end) - axis.xOf(start),
          top: 0,
          bottom: 0,
          child: IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: t.m.inkAt(marqueeWashAlpha),
                border: Border.symmetric(vertical: BorderSide(color: t.m.ink, width: t.m.edge)),
              ),
            ),
          ),
        ));
      },
    )));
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
          final a = axis.xOf(start);
          final b = axis.xOf(end);
          final inside = ((b - a) / 2).clamp(0.0, 6.0);
          return Stack(children: [
            Positioned(
              left: a, width: b - a, bottom: 0, height: 2,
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
                    onPointerDown: (event) => onDown(event, left),
                    onPointerMove: onMove,
                    onPointerUp: onUp,
                    onPointerCancel: (_) => onCancel(),
                    child: Align(
                      alignment: Alignment.bottomLeft,
                      child: Padding(
                        padding: EdgeInsets.only(left: left ? 4 : (inside - 2).clamp(0.0, 4.0)),
                        child: Container(
                          width: 4, height: 9,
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
        },
      ),
    );
  }
}
