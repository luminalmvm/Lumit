import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import '../widgets/window_drag.dart';

const double pressReach = 4;

class SteadyPress {
  final Map<int, ({Offset at, int buttons, Offset drift, bool moved})> _held =
      {};

  void free(int pointer) {
    final press = _held[pointer];
    if (press == null) return;
    _held[pointer] = (
      at: press.at,
      buttons: press.buttons,
      drift: press.drift,
      moved: true,
    );
  }

  PointerEvent? admit(PointerEvent event) {
    if (event is PointerPanZoomUpdateEvent) {
      return _held.isEmpty ? event : null;
    }
    if (event.kind != PointerDeviceKind.mouse) return event;
    if (event is PointerDownEvent) {
      _held[event.pointer] = (
        at: event.position,
        buttons: event.buttons,
        drift: Offset.zero,
        moved: false,
      );
      return event;
    }
    if (event is PointerCancelEvent) {
      _held.remove(event.pointer);
      return event;
    }
    final press = _held[event.pointer];
    if (press == null) return event;
    if (event is PointerUpEvent) {
      _held.remove(event.pointer);
      return press.moved ? event : event.copyWith(position: press.at);
    }
    if (event is! PointerMoveEvent || press.moved) return event;
    final drift = press.drift + event.delta;
    final moved = event.buttons != press.buttons ||
        (event.position - press.at).distance > pressReach;
    _held[event.pointer] = (
      at: press.at,
      buttons: press.buttons,
      drift: drift,
      moved: moved,
    );
    return moved ? event.copyWith(delta: drift) : null;
  }
}

class LumitBinding extends WidgetsFlutterBinding with DragHitTesting {
  final SteadyPress _press = SteadyPress();

  static void ensureInitialized() {
    if (!kIsWeb && (defaultTargetPlatform == TargetPlatform.macOS ||
        defaultTargetPlatform == TargetPlatform.windows ||
        defaultTargetPlatform == TargetPlatform.linux)) {
      LumitBinding();
    } else {
      WidgetsFlutterBinding.ensureInitialized();
    }
  }

  static void letMove(PointerDownEvent event) {
    if (WidgetsBinding.instance case final LumitBinding binding) {
      binding._press.free(event.pointer);
    }
  }

  @override
  void handlePointerEvent(PointerEvent event) {
    final admitted = defaultTargetPlatform == TargetPlatform.macOS
        ? _press.admit(event) : event;
    if (admitted != null) super.handlePointerEvent(admitted);
  }
}
