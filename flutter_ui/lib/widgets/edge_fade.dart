import 'package:flutter/widgets.dart';

import 'controls/base.dart';

class EdgeFade extends StatefulWidget {
  final Widget child;

  final Axis axis;

  final double reach;

  final bool before;

  const EdgeFade({
    super.key,
    this.axis = Axis.horizontal,
    this.reach = 24,
    this.before = true,
    required this.child,
  });

  @override
  State<EdgeFade> createState() => _EdgeFadeState();
}

class _EdgeFadeState extends State<EdgeFade> {
  final _strip = GlobalKey();
  bool _before = false;
  bool _after = false;

  bool _read(Notification said) {
    final nested = said is ViewportNotificationMixin && said.depth > 0;
    if (nested) return false;
    final metrics = switch (said) {
      ScrollMetricsNotification(:final metrics) => metrics,
      ScrollUpdateNotification(:final metrics) => metrics,
      _ => null,
    };
    if (metrics == null || metrics.axis != widget.axis) return false;
    final before = widget.before && metrics.extentBefore > 0.5;
    final after = metrics.extentAfter > 0.5;
    if (before != _before || after != _after) {
      setState(() {
        _before = before;
        _after = after;
      });
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    // Only the alpha of the mask counts, so any opaque theme colour will do.
    final ink = ThemeScope.of(context).theme.textPrimary;
    final clear = ink.withValues(alpha: 0);
    final sideways = widget.axis == Axis.horizontal;
    final strip = NotificationListener<Notification>(
        key: _strip, onNotification: _read, child: widget.child);
    // Masked only while an end fades, so glass inside still frosts what is
    // behind it. The key keeps the scroll view and its place across the swap.
    if (!_before && !_after) return strip;
    return ShaderMask(
      blendMode: BlendMode.dstIn,
      shaderCallback: (bounds) {
        final length = sideways ? bounds.width : bounds.height;
        final edge = (widget.reach / length).clamp(0.0, 0.5);
        return LinearGradient(
          begin: sideways ? Alignment.centerLeft : Alignment.topCenter,
          end: sideways ? Alignment.centerRight : Alignment.bottomCenter,
          colors: [_before ? clear : ink, ink, ink, _after ? clear : ink],
          stops: [0, edge, 1 - edge, 1],
        ).createShader(bounds);
      },
      child: strip,
    );
  }
}
