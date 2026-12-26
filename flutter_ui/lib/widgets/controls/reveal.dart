import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import 'base.dart';

class EdgeReveal extends SingleChildRenderObjectWidget {
  const EdgeReveal(
      {super.key,
      required this.progress,
      this.edge = Alignment.topCenter,
      required super.child});
  final double progress;
  final Alignment edge;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderEdgeReveal(progress, edge);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) =>
      (renderObject as _RenderEdgeReveal).update(progress, edge);
}

class _RenderEdgeReveal extends RenderProxyBox {
  _RenderEdgeReveal(this.progress, this.edge);
  double progress;
  Alignment edge;

  void update(double value, Alignment from) {
    if (progress == value && edge == from) return;
    progress = value;
    edge = from;
    markNeedsPaint();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (progress >= 1 || progress <= 0 || size.isEmpty) {
      layer = null;
      if (progress >= 1) super.paint(context, offset);
      return;
    }
    final extent = Size(edge.x == 0 ? size.width : size.width * progress,
        edge.y == 0 ? size.height : size.height * progress);
    layer = context.pushClipRect(needsCompositing, offset,
        edge.inscribe(extent, Offset.zero & size), super.paint,
        oldLayer: layer as ClipRectLayer?);
  }
}

Widget revealSwap(Widget child, Animation<double> animation) => AnimatedBuilder(
    animation: animation,
    child: child,
    builder: (_, body) => EdgeReveal(progress: animation.value, child: body!));

Widget glyphSwap(Widget child, Animation<double> animation) =>
    ScaleTransition(scale: animation, child: child);

class StaggeredReveal extends StatelessWidget {
  const StaggeredReveal({super.key, required this.index, required this.child});
  final int index;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    final spec = motion.reveal;
    if (!motion.carries || spec.isStill) return child;
    final delay = index.clamp(0, 5) * 0.15;
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: spec.duration * (1 + delay),
      curve: Interval(delay / (1 + delay), 1, curve: spec.curve),
      builder: (_, shown, body) => EdgeReveal(
          progress: shown,
          child: Transform.translate(
              transformHitTests: false,
              offset: Offset(0, (1 - shown) * motion.revealRise),
              child: body)),
      child: child,
    );
  }
}

class MotionVisibility extends StatelessWidget {
  const MotionVisibility(
      {super.key,
      required this.visible,
      required this.duration,
      required this.child,
      this.curve = Curves.linear,
      this.edge = Alignment.topCenter});
  final bool visible;
  final Duration duration;
  final Curve curve;
  final Widget child;
  final Alignment edge;

  @override
  Widget build(BuildContext context) => TweenAnimationBuilder<double>(
    tween: Tween(end: visible ? 1.0 : 0.0),
    duration: duration,
    curve: curve,
    child: IgnorePointer(
      ignoring: !visible,
      child: ExcludeSemantics(excluding: !visible, child: child),
    ),
    builder: (_, progress, body) =>
        EdgeReveal(progress: progress, edge: edge, child: body!),
  );
}
