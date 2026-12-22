import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import '../shell/steady_press.dart' show pressReach;
import '../state/os_keys.dart' show altActuallyHeld;

double swipeZoomFactor(double dy) => math.pow(1.004, dy).toDouble();

class SwipeZoom extends StatelessWidget {
  final ValueChanged<Offset> onStart;
  final ValueChanged<double> onZoom;
  final Widget child;

  const SwipeZoom({
    super.key,
    required this.onStart,
    required this.onZoom,
    required this.child,
  });

  @override
  Widget build(BuildContext context) => RawGestureDetector(
        gestures: {
          _SwipeZoomRecognizer:
              GestureRecognizerFactoryWithHandlers<_SwipeZoomRecognizer>(
            _SwipeZoomRecognizer.new,
            (r) => r
              ..onStart = onStart
              ..onZoom = onZoom,
          ),
        },
        child: child,
      );
}

class _SwipeZoomRecognizer extends OneSequenceGestureRecognizer {
  _SwipeZoomRecognizer()
      : super(supportedDevices: const {PointerDeviceKind.trackpad});

  ValueChanged<Offset>? onStart;
  ValueChanged<double>? onZoom;
  bool _begun = false;

  @override
  bool isPointerPanZoomAllowed(PointerPanZoomStartEvent event) =>
      altActuallyHeld() && super.isPointerPanZoomAllowed(event);

  @override
  void addAllowedPointerPanZoom(PointerPanZoomStartEvent event) {
    super.addAllowedPointerPanZoom(event);
    _begun = false;
    startTrackingPointer(event.pointer, event.transform);
    resolve(GestureDisposition.accepted);
  }

  @override
  void handleEvent(PointerEvent event) {
    if (event is PointerPanZoomUpdateEvent) {
      if (!_begun && event.pan.distance > pressReach) {
        _begun = true;
        onStart?.call(event.localPosition);
      }
      if (_begun) onZoom?.call(event.panDelta.dy);
    }
    stopTrackingIfPointerNoLongerDown(event);
  }

  @override
  void didStopTrackingLastPointer(int pointer) {}

  @override
  String get debugDescription => 'swipe zoom';
}
