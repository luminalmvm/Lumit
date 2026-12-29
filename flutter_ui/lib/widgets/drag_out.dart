import 'package:flutter/widgets.dart';

final DragOut dragOut = DragOut._();

class DragOut extends ValueNotifier<bool> {
  static const double _reach = 24;
  static const double _band = 16;

  DragOut._() : super(false);

  Offset _travel = Offset.zero;

  void start() {
    _travel = Offset.zero;
    value = false;
  }

  void move(DragUpdateDetails details, {double left = double.negativeInfinity}) {
    _travel += details.delta;
    value = _travel.dx <= -_reach &&
        _travel.dy.abs() <= _band &&
        details.globalPosition.dx >= left;
  }

  bool end() {
    final out = value;
    start();
    return out;
  }
}
