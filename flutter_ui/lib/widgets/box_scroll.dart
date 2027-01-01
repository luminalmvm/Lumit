import 'package:flutter/gestures.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';
import 'edge_fade.dart';

const Duration _oneTurn = Duration(milliseconds: 250);

class BoxScroll extends StatefulWidget {
  final ScrollController controller;
  final bool fadesTop;
  final Widget child;

  const BoxScroll({
    super.key,
    required this.controller,
    this.fadesTop = true,
    required this.child,
  });

  @override
  State<BoxScroll> createState() => _BoxScrollState();
}

class _BoxScrollState extends State<BoxScroll> {
  Duration _turned = Duration.zero;
  (bool, bool) _atEnd = (false, false);

  bool _drag(ScrollNotification said) {
    final page = Scrollable.maybeOf(context)?.position;
    bool leaves(double by) => by < 0 ? _atEnd.$1 : by > 0 && _atEnd.$2;
    switch (said) {
      case ScrollStartNotification(dragDetails: _?, :final metrics):
        _atEnd = (metrics.extentBefore <= 0, metrics.extentAfter <= 0);
      case OverscrollNotification(dragDetails: _?, :final overscroll)
          when leaves(overscroll):
        page?.pointerScroll(overscroll);
      case ScrollEndNotification(dragDetails: final end?)
          when page is ScrollPositionWithSingleContext:
        final speed = -(end.primaryVelocity ?? 0);
        if (leaves(speed)) page.goBallistic(speed);
      default:
    }
    return true;
  }

  void _wheel(PointerSignalEvent event) {
    if (event is! PointerScrollEvent || !widget.controller.hasClients) return;
    final position = widget.controller.position;
    final moves = event.scrollDelta.dy < 0
        ? position.extentBefore > 0
        : position.extentAfter > 0;
    final same = event.timeStamp - _turned < _oneTurn;
    if (moves || same) _turned = event.timeStamp;
    if (!moves && same) {
      GestureBinding.instance.pointerSignalResolver.register(event, (_) {});
    }
  }

  @override
  Widget build(BuildContext context) =>
      NotificationListener<ScrollMetricsNotification>(
        onNotification: (_) => true,
        child: NotificationListener<ScrollNotification>(
          onNotification: _drag,
          child: EdgeFade(
            axis: Axis.vertical,
            before: widget.fadesTop,
            child: Listener(
              onPointerSignal: _wheel,
              child: ScrollConfiguration(
                behavior: const HouseScrollBehavior(),
                child: widget.child,
              ),
            ),
          ),
        ),
      );
}
