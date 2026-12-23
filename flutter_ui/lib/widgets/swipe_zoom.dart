import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:provider/provider.dart';

import '../shell/steady_press.dart' show pressReach;

double swipeZoomFactor(double dy) => math.pow(1.004, dy).toDouble();

class SwipeZoom extends StatelessWidget {
  final ValueChanged<Offset> onStart;
  final ValueChanged<double> onZoom;
  final Set<BridgeWheelAction> actions;
  final Widget child;

  const SwipeZoom({
    super.key,
    required this.onStart,
    required this.onZoom,
    this.actions = const {BridgeWheelAction.zoomTime},
    required this.child,
  });

  @override
  Widget build(BuildContext context) => RawGestureDetector(
        gestures: {
          _SwipeZoomRecognizer:
              GestureRecognizerFactoryWithHandlers<_SwipeZoomRecognizer>(
            _SwipeZoomRecognizer.new,
            (r) => r
              ..held = (() => actions.any(
                  Provider.of<LumitUiState>(context, listen: false)
                      .keymap
                      .swipeHeld))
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

  bool Function()? held;
  ValueChanged<Offset>? onStart;
  ValueChanged<double>? onZoom;
  bool _begun = false;

  @override
  bool isPointerPanZoomAllowed(PointerPanZoomStartEvent event) =>
      (held?.call() ?? false) && super.isPointerPanZoomAllowed(event);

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
