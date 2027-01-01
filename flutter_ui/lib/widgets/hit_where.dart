import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

class HitWhere extends SingleChildRenderObjectWidget {
  final bool Function(Offset local) test;

  const HitWhere({super.key, required this.test, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderHitWhere(test);

  @override
  void updateRenderObject(BuildContext context, RenderObject renderObject) =>
      (renderObject as _RenderHitWhere).test = test;
}

class _RenderHitWhere extends RenderProxyBox {
  bool Function(Offset local) test;

  _RenderHitWhere(this.test);

  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) =>
      test(position) && super.hitTest(result, position: position);
}
