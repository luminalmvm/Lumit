import 'package:flutter/widgets.dart';

mixin Outlived<T extends StatefulWidget> on State<T> {
  @override
  void setState(VoidCallback fn) {
    if (mounted) return super.setState(fn);
    fn();
  }
}
