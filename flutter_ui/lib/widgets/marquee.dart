import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';
import 'drag_escape.dart';

bool get marqueeAdds {
  final keys = HardwareKeyboard.instance;
  return keys.isShiftPressed || keys.isControlPressed || keys.isMetaPressed;
}

class MarqueeDrag<T> {
  final box = ValueNotifier<Rect?>(null);
  final _escape = DragEscape();
  Offset? _origin;
  Set<T> _original = {};
  Set<T> _last = {};
  bool _adding = false;
  ValueChanged<Set<T>>? _apply;
  VoidCallback? _restore;

  bool get active => _origin != null;
  bool get moved => box.value != null;
  bool get adding => _adding;

  void begin(Offset from, Iterable<T> selected, ValueChanged<Set<T>> apply,
      {bool? additive, VoidCallback? restore}) {
    _origin = from;
    _original = selected.toSet();
    _last = _original;
    _adding = additive ?? marqueeAdds;
    _apply = apply;
    _restore = restore;
    _escape.begin(cancel);
  }

  void update(Offset at, Iterable<T> Function(Rect) hits) {
    final origin = _origin;
    if (origin == null) return;
    final rect = Rect.fromPoints(origin, at);
    if (rect == box.value) return;
    box.value = rect;
    final next = <T>{if (_adding) ..._original, ...hits(rect)};
    if (setEquals(next, _last)) return;
    _last = next;
    _apply?.call(next);
  }

  void cancel() {
    if (!active) return;
    final restore = _restore;
    if (restore != null) {
      restore();
    } else if (!setEquals(_last, _original)) {
      _apply?.call(_original);
    }
    end();
  }

  void end() {
    _escape.end();
    _origin = null;
    _apply = null;
    _restore = null;
    _original = {};
    _last = {};
    box.value = null;
  }

  void dispose() {
    _escape.dispose();
    box.dispose();
  }
}

const double marqueeWashAlpha = 0.12;

/// The box's painted face, on its own.
///
/// [MarqueeSelect] draws it, and so does any surface that cannot use that
/// widget — the Node graph reads its pointers through one raw `Listener` so
/// that a socket can be grabbed without a gesture detector per socket, and a
/// `GestureDetector` laid over that would take the grabs. It sweeps its box in
/// its own handlers and puts this face on it, so there is still one description
/// of what a selection box looks like.
class MarqueeBox extends StatelessWidget {
  const MarqueeBox({super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return IgnorePointer(
      child: Container(
        decoration: BoxDecoration(
          color: Color.lerp(t.selectionFill, t.m.ink, 0.35)!
              .withValues(alpha: marqueeWashAlpha * 2),
          border:
              Border.all(color: t.m.barRing(selected: true), width: t.m.edge),
          borderRadius: BorderRadius.circular(t.m.rSm),
        ),
      ),
    );
  }
}

class MarqueeOverlay extends StatelessWidget {
  final ValueListenable<Rect?> box;

  final Offset offset;
  final Key? boxKey;
  const MarqueeOverlay(
      {super.key, required this.box, this.offset = Offset.zero, this.boxKey});

  @override
  Widget build(BuildContext context) => Positioned.fill(
        child: ValueListenableBuilder<Rect?>(
          valueListenable: box,
          builder: (context, rect, _) =>
              MarqueeFace(rect?.shift(offset), boxKey: boxKey),
        ),
      );
}

Widget retractSelection(Widget child, Animation<double> animation) {
  final box = child as Positioned;
  return AnimatedBuilder(
    animation: animation,
    child: box.child,
    builder: (_, face) {
      final shown = animation.value.clamp(0.0, 1.0);
      return Positioned(
        key: box.key,
        left: box.left,
        top: box.top,
        bottom: box.bottom,
        width: box.width! * shown,
        height: box.height,
        child: face!,
      );
    },
  );
}

class MarqueeFace extends StatelessWidget {
  final Rect? rect;
  final Key? boxKey;
  const MarqueeFace(this.rect, {super.key, this.boxKey});

  @override
  Widget build(BuildContext context) {
    final spec = ThemeScope.of(context).motion.hoverOut;
    return IgnorePointer(
      child: AnimatedSwitcher(
        duration: Duration.zero,
        reverseDuration: spec.duration,
        switchOutCurve: FlippedCurve(spec.curve),
        transitionBuilder: retractSelection,
        child: rect == null ? null : Positioned.fromRect(
            key: boxKey, rect: rect!, child: const MarqueeBox()),
      ),
    );
  }
}

class MarqueeSelect<T> extends StatefulWidget {
  final Iterable<T> Function() selected;
  final Iterable<T> Function(Rect) hits;
  final ValueChanged<Set<T>> onSelect;
  final VoidCallback onClear;

  /// When set, a click reports *where* it landed instead of calling
  /// [onClear] — for owners whose background click means more than "clear"
  /// (the graph editor's Ctrl+click plants a key on the curve there).
  final void Function(Offset local)? onTapAt;

  /// When set, the box is written here instead of being drawn, for a
  /// [MarqueeOverlay] higher up the owner's stack. This widget has to sit
  /// behind the bars to leave them their gestures, and a box drawn from back
  /// here was drawn behind them too, and behind the row lines.
  final ValueNotifier<Rect?>? box;

  /// When set and it answers true for where a drag went down, the drag is the
  /// owner's: it hears the travel through [onClaimedMove] and the release
  /// through [onClaimedEnd], and no box is drawn.
  final bool Function(Offset local)? claim;
  final ValueChanged<Offset>? onClaimedMove;
  final ValueChanged<Offset>? onClaimedPosition;
  final VoidCallback? onClaimedEnd;
  final VoidCallback? onClaimedCancel;

  const MarqueeSelect({
    super.key,
    required this.selected,
    required this.hits,
    required this.onSelect,
    required this.onClear,
    this.onTapAt,
    this.box,
    this.claim,
    this.onClaimedMove,
    this.onClaimedPosition,
    this.onClaimedEnd,
    this.onClaimedCancel,
  });

  @override
  State<MarqueeSelect<T>> createState() => _MarqueeSelectState<T>();
}

class _MarqueeSelectState<T> extends State<MarqueeSelect<T>> {
  final _drag = MarqueeDrag<T>();
  Offset? _from;
  bool _additive = false;
  bool _claimed = false;
  int? _pointer;

  @override
  void initState() {
    super.initState();
    _drag.box.addListener(_publish);
  }

  void _publish() => widget.box?.value = _drag.box.value;

  @override
  void dispose() {
    _drag.dispose();
    super.dispose();
  }

  void _endClaim({bool cancelled = false}) {
    _claimed = false;
    final finish = cancelled
        ? widget.onClaimedCancel ?? widget.onClaimedEnd
        : widget.onClaimedEnd;
    finish?.call();
  }

  @override
  Widget build(BuildContext context) {
    return Stack(
      children: [
        Positioned.fill(
          child: Listener(
            onPointerDown: (event) => _pointer ??= event.pointer,
            onPointerUp: (event) {
              if (event.pointer == _pointer) _pointer = null;
            },
            onPointerCancel: (event) {
              if (event.pointer != _pointer) return;
              _pointer = null;
              _drag.cancel();
              if (_claimed && widget.onClaimedCancel != null) {
                _endClaim(cancelled: true);
              }
            },
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              // **Everything but the trackpad drags a box** — see [dragDevices]
              // for why the trackpad's two-finger pan is left to the scrollable
              // underneath.
              supportedDevices: dragDevices,
              onTap: widget.onTapAt == null ? widget.onClear : null,
              onTapUp: widget.onTapAt == null
                  ? null
                  : (d) => widget.onTapAt!(d.localPosition),
              // Down, not start: a pan's start position is where the slop was
              // exceeded, which would eat the box's first corner and whatever
              // sat nearest it.
              onPanDown: (d) {
                _from = d.localPosition;
                _additive = marqueeAdds;
              },
              // Claimed at the start rather than the down, so a click that
              // never moves is still a click.
              onPanStart: (d) {
                final from = _from;
                _claimed = from != null && (widget.claim?.call(from) ?? false);
                if (_claimed) {
                  widget.onClaimedPosition?.call(d.localPosition);
                  _from = null;
                  return;
                }
                if (from != null) {
                  _drag.begin(
                      from, widget.selected(), (ids) => widget.onSelect(ids),
                      additive: _additive);
                  _drag.update(d.localPosition, widget.hits);
                }
              },
              onPanUpdate: (d) {
                if (_claimed) {
                  widget.onClaimedMove?.call(d.delta);
                  widget.onClaimedPosition?.call(d.localPosition);
                } else {
                  _drag.update(d.localPosition, widget.hits);
                }
              },
              onPanEnd: (_) => _claimed ? _endClaim() : _drag.end(),
              onPanCancel: () =>
                  _claimed ? _endClaim(cancelled: true) : _drag.cancel(),
            ),
          ),
        ),
        if (widget.box == null) MarqueeOverlay(box: _drag.box),
      ],
    );
  }
}
