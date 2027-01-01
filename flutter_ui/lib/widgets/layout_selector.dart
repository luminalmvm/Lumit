import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

class LayoutSelector<T> extends AbstractLayoutBuilder<T> {
  const LayoutSelector(
      {super.key, required this.select, required this.builder});

  final T Function(BoxConstraints) select;
  @override
  final Widget Function(BuildContext, T) builder;

  @override
  RenderAbstractLayoutBuilderMixin<T, RenderBox> createRenderObject(
          BuildContext context) =>
      _SelectedLayout<T>(select);

  @override
  void updateRenderObject(
          BuildContext context,
          covariant RenderAbstractLayoutBuilderMixin<T, RenderBox>
              renderObject) =>
      (renderObject as _SelectedLayout<T>).select = select;
}

class _SelectedLayout<T> extends RenderProxyBox
    with
        RenderObjectWithLayoutCallbackMixin,
        RenderAbstractLayoutBuilderMixin<T, RenderBox> {
  _SelectedLayout(this.select);

  T Function(BoxConstraints) select;

  @override
  T get layoutInfo => select(constraints);

  @override
  void performLayout() {
    runLayoutCallback();
    super.performLayout();
  }
}
