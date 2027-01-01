import 'package:flutter/widgets.dart';

class ViewportItems extends SliverChildBuilderDelegate {
  const ViewportItems(super.builder, int count) : super(childCount: count);

  @override
  bool shouldRebuild(ViewportItems oldDelegate) =>
      builder != oldDelegate.builder || childCount != oldDelegate.childCount;
}
