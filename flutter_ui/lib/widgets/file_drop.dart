import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

bool dropLandsOn(BuildContext context, Offset at) =>
    dropTargetsAt(at)?.contains(context.findRenderObject()) ?? true;

Set<Object?>? dropTargetsAt(Offset at) {
  final window = WidgetsBinding.instance.platformDispatcher.implicitView;
  if (window == null) return null;
  final hit = HitTestResult();
  WidgetsBinding.instance.hitTestInView(hit, at, window.viewId);
  return {for (final entry in hit.path) entry.target};
}
