import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';
import 'drag_escape.dart';
import 'marquee.dart';

typedef RowsBoxed = void Function(double top, double bottom, Set<Object> rows);

class RowMarquee extends StatefulWidget {
  final ScrollController scroll;
  final ValueChanged<bool> onStart;
  final RowsBoxed onSelect;
  final VoidCallback? onEnd;
  final VoidCallback onCancel;
  final Widget child;

  const RowMarquee({
    super.key,
    required this.scroll,
    required this.onStart,
    required this.onSelect,
    this.onEnd,
    required this.onCancel,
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
  final DragEscape _escape = DragEscape();
  bool _settling = false;
  final Map<Object, BuildContext> _rows = {};
  final Map<Object, (double, double)> _spans = {};
  Duration _last = Duration.zero;

  double get _offset => widget.scroll.hasClients ? widget.scroll.offset : 0;

  @override
  void initState() {
    super.initState();
    widget.scroll.addListener(_scrolled);
  }

  @override
  void didUpdateWidget(RowMarquee old) {
    super.didUpdateWidget(old);
    if (old.scroll == widget.scroll) return;
    old.scroll.removeListener(_scrolled);
    widget.scroll.addListener(_scrolled);
  }

  @override
  void dispose() {
    widget.scroll.removeListener(_scrolled);
    _escape.dispose();
    _edge.dispose();
    _box.dispose();
    super.dispose();
  }

  void _down(DragDownDetails d) {
    _from = d.localPosition.translate(0, _offset);
    final keys = HardwareKeyboard.instance;
    _additive = keys.isShiftPressed || keys.isControlPressed || keys.isMetaPressed;
  }

  void _start(Offset at) {
    _open = true;
    _spans.clear();
    widget.onStart(_additive);
    _escape.begin(() {
      _shut();
      widget.onCancel();
    });
    _move(at);
  }

  void _move(Offset at) {
    if (!_open) return;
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

  void _scrolled() {
    if (!_open) return;
    _box.value = Rect.fromPoints(_from.translate(0, -_offset), _at);
    if (_settling) return;
    _settling = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _settling = false;
      if (mounted) _draw();
    });
  }

  void _draw() {
    if (!_open) return;
    final box = Rect.fromPoints(_from.translate(0, -_offset), _at);
    _box.value = box;
    if (!_settling) _measure();
    final (top, bottom) = (box.top + _offset, box.bottom + _offset);
    widget.onSelect(top, bottom, {
      for (final MapEntry(key: id, value: (from, to)) in _spans.entries)
        if (from < bottom && to > top) id,
    });
  }

  void _measure() {
    final home = context.findRenderObject();
    for (final MapEntry(key: id, value: row) in _rows.entries) {
      final box = row.findRenderObject();
      if (box is! RenderBox || !box.attached || !box.hasSize) continue;
      final top = box.localToGlobal(Offset.zero, ancestor: home).dy + _offset;
      _spans[id] = (top, top + box.size.height);
    }
  }

  void _shut() {
    _edge.stop();
    _open = false;
    _box.value = null;
  }

  void _close() {
    _shut();
    if (_escape.end() && mounted) widget.onEnd?.call();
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
                  ..onStart = ((d) => _start(d.localPosition))
                  ..onUpdate = ((d) => _move(d.localPosition))
                  ..onEnd = ((_) => _close())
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
  static int? _ground;

  final Widget child;

  const NoRowMarquee({super.key, required this.child});

  @override
  Widget build(BuildContext context) => Listener(
        onPointerDown: (event) {
          if (event.pointer != _ground) _pressed = event.pointer;
        },
        child: child,
      );
}

class RowGround extends StatelessWidget {
  final Widget child;

  const RowGround({super.key, required this.child});

  @override
  Widget build(BuildContext context) => Listener(
        behavior: HitTestBehavior.translucent,
        onPointerDown: (event) => NoRowMarquee._ground = event.pointer,
        child: child,
      );
}

List<Widget> noMarqueeRows(List<Widget> rows) => [
      for (final row in rows)
        NoRowMarquee(
          key: row.key == null ? null : ValueKey((NoRowMarquee, row.key)),
          child: row,
        ),
    ];

class MarqueeRow extends StatefulWidget {
  final Object id;
  final Widget child;

  const MarqueeRow({super.key, required this.id, required this.child});

  @override
  State<MarqueeRow> createState() => _MarqueeRowState();
}

class _MarqueeRowState extends State<MarqueeRow> {
  late final _RowMarqueeState? _home =
      context.findAncestorStateOfType<_RowMarqueeState>();

  @override
  void initState() {
    super.initState();
    _home?._rows[widget.id] = context;
  }

  @override
  void didUpdateWidget(MarqueeRow old) {
    super.didUpdateWidget(old);
    if (old.id == widget.id) return;
    _leave(old.id);
    _home?._rows[widget.id] = context;
  }

  @override
  void dispose() {
    _leave(widget.id);
    super.dispose();
  }

  void _leave(Object id) {
    if (_home?._rows[id] == context) _home?._rows.remove(id);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
