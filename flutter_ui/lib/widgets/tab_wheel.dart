import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../main.dart' show LumitUiState;

const double _travelPerTab = 50;

int steppedTab(int front, int count, int by, {required bool loop}) =>
    loop ? (front + by) % count : (front + by).clamp(0, count - 1);

class TabWheel extends StatefulWidget {
  final int count;
  final int Function() front;
  final ValueChanged<int> onFront;
  final Widget child;

  const TabWheel({
    super.key,
    required this.count,
    required this.front,
    required this.onFront,
    required this.child,
  });

  @override
  State<TabWheel> createState() => _TabWheelState();
}

class _TabWheelState extends State<TabWheel> {
  double _travel = 0;

  void _wheel(PointerSignalEvent event) {
    if (event is! PointerScrollEvent ||
        widget.count < 2 ||
        event.scrollDelta.dy == 0 ||
        event.scrollDelta.dx != 0 ||
        HardwareKeyboard.instance.isShiftPressed) {
      return;
    }
    GestureBinding.instance.pointerSignalResolver.register(event, (_) {
      final dy = event.scrollDelta.dy;
      _travel = _travel * dy < 0 ? dy : _travel + dy;
      if (_travel.abs() < _travelPerTab) return;
      _travel = 0;
      final loop = Provider.of<LumitUiState?>(context, listen: false)
              ?.workspace
              .interface
              .wheelLoopsTabs ??
          false;
      final front = widget.front();
      final next =
          steppedTab(front, widget.count, dy > 0 ? 1 : -1, loop: loop);
      if (next != front) widget.onFront(next);
    });
  }

  @override
  Widget build(BuildContext context) => Listener(
        behavior: HitTestBehavior.translucent,
        onPointerSignal: _wheel,
        child: widget.child,
      );
}
