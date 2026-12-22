import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';
import 'marquee.dart';

typedef RowsBoxed = void Function(double top, double bottom, bool additive);

class RowMarquee extends StatefulWidget {
  final ScrollController scroll;
  final RowsBoxed onSelect;
  final Widget child;

  const RowMarquee({
    super.key,
    required this.scroll,
    required this.onSelect,
    required this.child,
  });

  @override
  State<RowMarquee> createState() => _RowMarqueeState();
}

class _RowMarqueeState extends State<RowMarquee>
    with SingleTickerProviderStateMixin {
  static const double _pace = 12;

  final ValueNotifier<Rect?> _box = ValueNotifier<Rect?>(null);
  late final Ticker _edge = createTicker(_creep);
  Offset _from = Offset.zero;
  Offset _at = Offset.zero;
  bool _additive = false;
  bool _open = false;
  Duration _last = Duration.zero;

  double get _offset => widget.scroll.hasClients ? widget.scroll.offset : 0;

  @override
  void initState() {
    super.initState();
    widget.scroll.addListener(_draw);
  }

  @override
  void didUpdateWidget(RowMarquee old) {
    super.didUpdateWidget(old);
    if (old.scroll == widget.scroll) return;
    old.scroll.removeListener(_draw);
    widget.scroll.addListener(_draw);
  }

  @override
  void dispose() {
    widget.scroll.removeListener(_draw);
    _edge.dispose();
    _box.dispose();
    super.dispose();
  }

  void _down(DragDownDetails d) {
    _from = d.localPosition.translate(0, _offset);
    final keys = HardwareKeyboard.instance;
    _additive = keys.isShiftPressed || keys.isControlPressed || keys.isMetaPressed;
  }

  void _move(Offset at) {
    _open = true;
    _at = at;
    _draw();
    final over = _overshoot;
    if (over != 0 && !_edge.isActive) {
      _last = Duration.zero;
      _edge.start();
    } else if (over == 0) {
      _edge.stop();
    }
  }

  double get _overshoot {
    final height = context.size?.height ?? 0;
    return _at.dy < 0
        ? _at.dy
        : _at.dy > height
            ? _at.dy - height
            : 0;
  }

  void _creep(Duration now) {
    final seconds = (now - _last).inMicroseconds / 1e6;
    _last = now;
    if (!widget.scroll.hasClients) return;
    final view = widget.scroll.position;
    final to = (view.pixels + _overshoot * _pace * seconds)
        .clamp(view.minScrollExtent, view.maxScrollExtent);
    if (to != view.pixels) widget.scroll.jumpTo(to);
  }

  void _draw() {
    if (_open) _box.value = Rect.fromPoints(_from.translate(0, -_offset), _at);
  }

  void _close() {
    _edge.stop();
    _open = false;
    _box.value = null;
  }

  void _finish() {
    final box = _box.value?.translate(0, _offset);
    _close();
    if (box != null) widget.onSelect(box.top, box.bottom, _additive);
  }

  @override
  Widget build(BuildContext context) => Stack(
        fit: StackFit.expand,
        children: [
          RawGestureDetector(
            behavior: HitTestBehavior.translucent,
            gestures: {
              _GroundDrag: GestureRecognizerFactoryWithHandlers<_GroundDrag>(
                () => _GroundDrag(supportedDevices: dragDevices),
                (drag) => drag
                  ..gestureSettings = MediaQuery.maybeGestureSettingsOf(context)
                  ..onDown = _down
                  ..onStart = ((d) => _move(d.localPosition))
                  ..onUpdate = ((d) => _move(d.localPosition))
                  ..onEnd = ((_) => _finish())
                  ..onCancel = _close,
              ),
            },
            child: widget.child,
          ),
          MarqueeOverlay(box: _box),
        ],
      );
}

class _GroundDrag extends PanGestureRecognizer {
  _GroundDrag({super.supportedDevices});

  @override
  bool isPointerAllowed(PointerEvent event) =>
      event.pointer != NoRowMarquee._pressed && super.isPointerAllowed(event);
}

class NoRowMarquee extends StatelessWidget {
  static int? _pressed;

  final Widget child;

  const NoRowMarquee({super.key, required this.child});

  @override
  Widget build(BuildContext context) => Listener(
        onPointerDown: (event) => _pressed = event.pointer,
        child: child,
      );
}
