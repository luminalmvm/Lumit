import 'package:flutter/widgets.dart';

import 'controls.dart';

class AccentSwatches extends StatelessWidget {
  final List<Color> colours;
  final int? chosen, ringed;
  final ValueChanged<int?> onShow;
  final ValueChanged<int> onPick;
  final String Function(int) keyOf;
  final double size, gap;
  final double? radius;

  const AccentSwatches({
    super.key,
    required this.colours,
    required this.chosen,
    required this.onShow,
    required this.onPick,
    required this.keyOf,
    this.ringed,
    this.size = 14,
    this.gap = 4,
    this.radius,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final corner = BorderRadius.circular(radius ?? t.m.markRadius);
    return MouseRegion(
      onExit: (_) => onShow(null),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          for (final (i, colour) in colours.indexed)
            MouseRegion(
              cursor: SystemMouseCursors.click,
              onEnter: (_) => onShow(i),
              child: GestureDetector(
                key: ValueKey<String>(keyOf(i)),
                behavior: HitTestBehavior.opaque,
                onTap: () => onPick(i),
                child: Padding(
                  padding: EdgeInsetsDirectional.only(
                    start: i > 0 ? gap / 2 : 0,
                    end: i < colours.length - 1 ? gap / 2 : 0,
                  ),
                  child: HoverMark(
                    swells: true,
                    builder: (context, lit) => Container(
                      width: size,
                      height: size,
                      decoration: BoxDecoration(
                        color: colour,
                        borderRadius: corner,
                        border: i == chosen
                            ? Border.all(color: t.textPrimary, width: 1.5)
                            : null,
                      ),
                      foregroundDecoration: i == ringed
                          ? t.m.focusRing(radius: radius ?? t.m.markRadius)
                          : BoxDecoration(
                              borderRadius: corner,
                              border: Border.all(
                                  color: t.textPrimary
                                      .withValues(alpha: 0.7 * lit)),
                            ),
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}
