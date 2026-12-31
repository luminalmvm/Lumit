import 'package:flutter/widgets.dart';

import '../widgets/edge_fade.dart';

class GraphCutFade extends StatelessWidget {
  final bool left;
  final bool right;
  final bool top;
  final bool bottom;
  final Widget child;

  static const double reach = 24;

  const GraphCutFade({
    super.key,
    required this.left,
    required this.right,
    required this.top,
    required this.bottom,
    required this.child,
  });

  /// Which edges of [viewport] the [boxes] cross, with the view at [pan] and
  /// [zoom]. Canvas units in, screen edges out.
  static ({bool left, bool right, bool top, bool bottom}) cuts(
    Size viewport,
    Iterable<Rect> boxes,
    Offset pan,
    double zoom,
  ) {
    var left = false;
    var right = false;
    var top = false;
    var bottom = false;
    for (final box in boxes) {
      final r = Rect.fromLTRB(
        box.left * zoom + pan.dx,
        box.top * zoom + pan.dy,
        box.right * zoom + pan.dx,
        box.bottom * zoom + pan.dy,
      );
      if (r.bottom < 0 || r.top > viewport.height) continue;
      if (r.left < 0 && r.right > 0) left = true;
      if (r.left < viewport.width && r.right > viewport.width) right = true;
      if (r.right < 0 || r.left > viewport.width) continue;
      if (r.top < 0 && r.bottom > 0) top = true;
      if (r.top < viewport.height && r.bottom > viewport.height) bottom = true;
    }
    return (left: left, right: right, top: top, bottom: bottom);
  }

  @override
  Widget build(BuildContext context) => EdgeFadeMask(
        axis: Axis.vertical,
        before: top,
        after: bottom,
        reach: reach,
        child: EdgeFadeMask(
          axis: Axis.horizontal,
          before: left,
          after: right,
          reach: reach,
          child: child,
        ),
      );
}
