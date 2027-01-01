import 'package:flutter/rendering.dart';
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
  Widget build(BuildContext context) => EdgeFadeMask(
        axis: widget.axis,
        reach: widget.reach,
        before: _before,
        after: _after,
        child: NotificationListener<Notification>(
            onNotification: _read, child: widget.child),
      );
}

class EdgeFadeMask extends StatelessWidget {
  final Widget child;
  final Axis axis;
  final double reach;
  final bool before;
  final bool after;

  const EdgeFadeMask({
    super.key,
    required this.axis,
    required this.reach,
    required this.before,
    required this.after,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    // Only the alpha of the mask counts, so any opaque theme colour will do.
    final ink = ThemeScope.of(context).theme.textPrimary;
    final clear = ink.withValues(alpha: 0);
    final sideways = axis == Axis.horizontal;
    return _EdgeMask(
      shader: !before && !after
          ? null
          : (bounds) {
              final length = sideways ? bounds.width : bounds.height;
              final edge = (reach / length).clamp(0.0, 0.5);
              return LinearGradient(
                begin: sideways ? Alignment.centerLeft : Alignment.topCenter,
                end: sideways ? Alignment.centerRight : Alignment.bottomCenter,
                colors: [before ? clear : ink, ink, ink, after ? clear : ink],
                stops: [0, edge, 1 - edge, 1],
              ).createShader(bounds);
            },
      child: child,
    );
  }
}

class _EdgeMask extends SingleChildRenderObjectWidget {
  const _EdgeMask({required this.shader, required super.child});
  final ShaderCallback? shader;

  @override
  _RenderEdgeMask createRenderObject(BuildContext context) =>
      _RenderEdgeMask()..shader = shader;

  @override
  void updateRenderObject(BuildContext context, _RenderEdgeMask renderObject) {
    renderObject.shader = shader;
  }
}

class _RenderEdgeMask extends RenderProxyBox {
  ShaderCallback? _shader;
  set shader(ShaderCallback? value) {
    if (_shader == value) return;
    if ((_shader == null) != (value == null)) markNeedsCompositingBitsUpdate();
    _shader = value;
    markNeedsPaint();
  }

  @override
  bool get alwaysNeedsCompositing => _shader != null;

  @override
  void paint(PaintingContext context, Offset offset) {
    final shader = _shader;
    if (shader == null) {
      layer = null;
      super.paint(context, offset);
      return;
    }
    final mask = (layer ??= ShaderMaskLayer()) as ShaderMaskLayer;
    mask
      ..shader = shader(Offset.zero & size)
      ..maskRect = offset & size
      ..blendMode = BlendMode.dstIn;
    context.pushLayer(mask, super.paint, offset);
  }
}
