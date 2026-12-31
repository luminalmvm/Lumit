import 'package:flutter/rendering.dart' show RenderOffstage;
import 'package:flutter/widgets.dart';

bool panelOnStage(BuildContext context) {
  RenderObject? node = context.findRenderObject();
  if (node == null || !node.attached) return false;
  while (node != null) {
    if (node is RenderOffstage && node.offstage) return false;
    final parent = node.parent;
    node = parent is RenderObject ? parent : null;
  }
  return true;
}
