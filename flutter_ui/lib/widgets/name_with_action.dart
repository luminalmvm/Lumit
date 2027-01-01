import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

enum NamePart { name, action }

class NameWithAction
    extends SlottedMultiChildRenderObjectWidget<NamePart, RenderBox> {
  final Widget name;
  final Widget action;
  final bool shown;

  const NameWithAction(
      {super.key,
      required this.name,
      required this.action,
      required this.shown});

  @override
  Iterable<NamePart> get slots => NamePart.values;

  @override
  Widget childForSlot(NamePart slot) =>
      switch (slot) { NamePart.name => name, NamePart.action => action };

  @override
  RenderNameWithAction createRenderObject(BuildContext context) =>
      RenderNameWithAction(shown, Directionality.of(context));

  @override
  void updateRenderObject(
          BuildContext context, RenderNameWithAction renderObject) =>
      renderObject
        ..shown = shown
        ..direction = Directionality.of(context);
}

class RenderNameWithAction extends RenderBox
    with SlottedContainerRenderObjectMixin<NamePart, RenderBox> {
  RenderNameWithAction(this._shown, this._direction);

  bool _shown;
  set shown(bool value) {
    if (value == _shown) return;
    _shown = value;
    if (_covers) markNeedsPaint();
  }

  TextDirection _direction;
  set direction(TextDirection value) {
    if (value == _direction) return;
    _direction = value;
    markNeedsLayout();
  }

  bool _covers = false;
  final LayerHandle<ClipRectLayer> _clip = LayerHandle<ClipRectLayer>();

  RenderBox get _name => childForSlot(NamePart.name)!;
  RenderBox get _action => childForSlot(NamePart.action)!;

  Offset _at(RenderBox child) => (child.parentData! as BoxParentData).offset;

  Size _sized(BoxConstraints constraints, Size name, Size action) =>
      constraints.constrain(Size(name.width + action.width,
          name.height > action.height ? name.height : action.height));

  @override
  void performLayout() {
    final room = constraints.loosen();
    _name.layout(room, parentUsesSize: true);
    _action.layout(room, parentUsesSize: true);
    final name = _name.size, action = _action.size;
    size = _sized(constraints, name, action);
    final end = size.width - action.width;
    _covers = name.width > end;
    final start = _covers ? end : name.width;
    final ltr = _direction == TextDirection.ltr;
    (_name.parentData! as BoxParentData).offset = Offset(
        ltr ? 0 : size.width - name.width, (size.height - name.height) / 2);
    (_action.parentData! as BoxParentData).offset = Offset(
        ltr ? start : end - start, (size.height - action.height) / 2);
  }

  @override
  Size computeDryLayout(BoxConstraints constraints) {
    final room = constraints.loosen();
    return _sized(
        constraints, _name.getDryLayout(room), _action.getDryLayout(room));
  }

  @override
  double computeMinIntrinsicWidth(double height) =>
      _name.getMinIntrinsicWidth(height) + _action.getMinIntrinsicWidth(height);

  @override
  double computeMaxIntrinsicWidth(double height) =>
      _name.getMaxIntrinsicWidth(height) + _action.getMaxIntrinsicWidth(height);

  @override
  double computeMinIntrinsicHeight(double width) => computeMaxIntrinsicHeight(width);

  @override
  double computeMaxIntrinsicHeight(double width) {
    final name = _name.getMaxIntrinsicHeight(width);
    final action = _action.getMaxIntrinsicHeight(width);
    return name > action ? name : action;
  }

  @override
  double? computeDistanceToActualBaseline(TextBaseline baseline) {
    final line = _name.getDistanceToActualBaseline(baseline);
    return line == null ? null : line + _at(_name).dy;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    void name(PaintingContext context, Offset offset) =>
        context.paintChild(_name, offset + _at(_name));
    if (_shown && _covers) {
      final width = _action.size.width;
      _clip.layer = context.pushClipRect(
          needsCompositing,
          offset,
          Offset(_direction == TextDirection.ltr ? 0 : width, 0) &
              Size(size.width - width, size.height),
          name,
          oldLayer: _clip.layer);
    } else {
      _clip.layer = null;
      name(context, offset);
    }
    context.paintChild(_action, offset + _at(_action));
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) {
    for (final child in [if (_shown || !_covers) _action, _name]) {
      if (result.addWithPaintOffset(
          offset: _at(child),
          position: position,
          hitTest: (result, at) => child.hitTest(result, position: at))) {
        return true;
      }
    }
    return false;
  }

  @override
  void dispose() {
    _clip.layer = null;
    super.dispose();
  }
}
