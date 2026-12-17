// Drag-a-box selection, shared by the Timeline's lanes and the graph editor.
//
// In plain terms: put this as a `Positioned.fill` layer in a Stack, behind the
// things that take their own gestures (bars, key handles). Dragging on empty
// space draws the box; on release [onSelect] gets the box's rectangle in local
// coordinates and the owner decides what fell inside it. A plain click calls
// [onClear] — a selection box around nothing means "select nothing" everywhere.

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'controls.dart';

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
          border: Border.all(color: t.m.barRing(selected: true), width: t.m.edge),
          borderRadius: BorderRadius.circular(t.m.rSm),
        ),
      ),
    );
  }
}

class MarqueeOverlay extends StatelessWidget {
  final ValueListenable<Rect?> box;

  final Offset offset;
  const MarqueeOverlay({super.key, required this.box, this.offset = Offset.zero});

  @override
  Widget build(BuildContext context) => Positioned.fill(
    child: ValueListenableBuilder<Rect?>(
      valueListenable: box,
      builder: (context, rect, _) => _MarqueeFace(rect?.shift(offset)),
    ),
  );
}

class _MarqueeFace extends StatelessWidget {
  final Rect? rect;
  const _MarqueeFace(this.rect);

  @override
  Widget build(BuildContext context) {
    final fade = ThemeScope.of(context).motion.hoverOut;
    return IgnorePointer(
      child: AnimatedSwitcher(
        duration: Duration.zero,
        reverseDuration: fade.duration,
        switchOutCurve: FlippedCurve(fade.curve),
        child: rect == null ? null : Stack(
          fit: StackFit.expand,
          children: [Positioned.fromRect(rect: rect!, child: const MarqueeBox())],
        ),
      ),
    );
  }
}

class MarqueeSelect extends StatefulWidget {
  /// The finished box, in this widget's own coordinates, and whether the drag
  /// was **additive** — `Shift` or `Ctrl` held when it started.
  ///
  /// Read at the drag's *start* rather than at its release, because that is
  /// when the gesture was decided: letting go of Shift half way through a box
  /// should not turn an adding drag into a replacing one, and neither should
  /// pressing it.
  final void Function(Rect rect, bool additive) onSelect;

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
  State<MarqueeSelect> createState() => _MarqueeSelectState();
}

class _MarqueeSelectState extends State<MarqueeSelect> {
  Offset? _from;
  Offset? _to;

  bool _additive = false;

  bool _claimed = false;
  int? _pointer;

  void _show(Offset? to) {
    setState(() {
      _to = to;
      if (to == null) _from = null;
    });
    final from = _from;
    widget.box?.value =
        from == null || to == null ? null : Rect.fromPoints(from, to);
  }

  void _finish() {
    final from = _from;
    final to = _to;
    final additive = _additive;
    _show(null);
    if (from == null || to == null) return;
    widget.onSelect(Rect.fromPoints(from, to), additive);
  }

  void _endClaim({bool cancelled = false}) {
    _claimed = false;
    final finish = cancelled ? widget.onClaimedCancel ?? widget.onClaimedEnd : widget.onClaimedEnd;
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
              final keys = HardwareKeyboard.instance;
              _additive = keys.isShiftPressed ||
                  keys.isControlPressed ||
                  keys.isMetaPressed;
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
              _show(d.localPosition);
            },
            onPanUpdate: (d) {
              if (_claimed) {
                widget.onClaimedMove?.call(d.delta);
                widget.onClaimedPosition?.call(d.localPosition);
              } else {
                _show(d.localPosition);
              }
            },
            onPanEnd: (_) => _claimed ? _endClaim() : _finish(),
            onPanCancel: () => _claimed ? _endClaim(cancelled: true) : _show(null),
            ),
          ),
        ),
        if (widget.box == null)
          Positioned.fill(child: _MarqueeFace(_from != null && _to != null
              ? Rect.fromPoints(_from!, _to!) : null)),
      ],
    );
  }
}
