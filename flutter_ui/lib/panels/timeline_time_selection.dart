import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../state/ui_state.dart';
import '../widgets/controls.dart' show ThemeScope;
import '../widgets/marquee.dart' show marqueeWashAlpha;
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
    return AnimatedBuilder(
      animation: Listenable.merge([preview, ui.cutTimeSelection]),
      builder: (context, _) {
        final selection = ui.activeCutTimeSelection;
        final start = preview.value?.start ?? selection?.start;
        final end = preview.value?.end ?? selection?.end;
        if (start == null || end == null || start >= end) {
          return const SizedBox.shrink();
        }
        return Positioned(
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
        );
      },
    );
  }
}
