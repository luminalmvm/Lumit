import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

class AltClick extends StatelessWidget {
  final VoidCallback? onAltClick;
  final Widget child;

  const AltClick({super.key, required this.onAltClick, required this.child});

  @override
  Widget build(BuildContext context) {
    final run = onAltClick;
    if (run == null) return child;
    return RawGestureDetector(
      gestures: {
        _AltPress: GestureRecognizerFactoryWithHandlers<_AltPress>(
            _AltPress.new, (press) => press.run = run),
      },
      child: child,
    );
  }
}

class _AltPress extends EagerGestureRecognizer {
  VoidCallback? run;

  @override
  bool isPointerAllowed(PointerDownEvent event) =>
      event.buttons == kPrimaryButton &&
      HardwareKeyboard.instance.isAltPressed &&
      super.isPointerAllowed(event);

  @override
  void addAllowedPointer(PointerDownEvent event) {
    super.addAllowedPointer(event);
    run?.call();
  }
}
