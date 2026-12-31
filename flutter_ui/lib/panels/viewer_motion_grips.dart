import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../widgets/controls.dart' show dragDevices;
import 'viewer_menus.dart';

typedef MotionGripHooks = ({
  bool Function(Offset at) claims,
  void Function(Offset at) start,
  GestureDragUpdateCallback update,
  VoidCallback end,
  VoidCallback cancel,
});

class ViewerMotionGrips extends StatelessWidget {
  final ViewerMenuHost menus;

  const ViewerMotionGrips({super.key, required this.menus});

  @override
  Widget build(BuildContext context) {
    return Positioned.fill(
      child: _GripHit(
        claims: (at) => menus.motionGrip?.claims(at) ?? false,
        child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.opaque,
          dragStartBehavior: DragStartBehavior.down,
          onPanStart: (d) => menus.motionGrip?.start(d.localPosition),
          onPanUpdate: (d) => menus.motionGrip?.update(d),
          onPanEnd: (_) => menus.motionGrip?.end(),
          onPanCancel: () => menus.motionGrip?.cancel(),
        ),
      ),
    );
  }
}

class _GripHit extends SingleChildRenderObjectWidget {
  final bool Function(Offset at) claims;

  const _GripHit({required this.claims, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderGripHit(claims);

  @override
  void updateRenderObject(BuildContext context, _RenderGripHit renderObject) =>
      renderObject.claims = claims;
}

class _RenderGripHit extends RenderProxyBox {
  bool Function(Offset at) claims;

  _RenderGripHit(this.claims);

  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    if (!size.contains(position) || !claims(position)) return false;
    hitTestChildren(result, position: position);
    result.add(BoxHitTestEntry(this, position));
    return false;
  }
}
