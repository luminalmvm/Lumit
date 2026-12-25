// The clock readouts that do not move, and can be typed into.
//
// **In plain terms.** A timecode or a frame number drawn as ordinary text
// changes width as it counts — `f9` is half the width of `f10`, and
// `00:00:09:00` narrower than `00:00:10:00` in a font whose digits are not all
// the same width. During playback that happens sixty times a second, and
// everything to the right of the number shuffles with it: the Timeline's
// search field used to twitch through every second of playback. So each
// readout gets a **fixed slot**, wide enough for the longest thing it can ever
// say, and the number sits in it without pushing anything.
//
// The same widget is also how a time is *typed*: clicking a readout turns it
// into a field holding exactly what was shown, in the same format, and what is
// typed is read back through the caller's own parser. A time outside the
// composition is clamped to the nearest end rather than refused — asking for
// frame 100000 in a 300-frame comp means "the end", and there is nothing
// useful about an error where a clamp will do (docs/07 §2.2, §4.1).
//
// A readout may also be **dragged** left and right, the way every number field
// in Lumit drags, for the places that were a drag field before they were a
// clock (the Retime row).

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart' show LumitState;
import 'clock_digits.dart';
import 'controls.dart';
import 'drag_escape.dart';

/// The width of [characters] characters of [style], measured once per style
/// and length.
///
/// Measured from the digit `0`: the readouts are drawn in the monospaced face
/// where every glyph is that wide, and where a build falls back to a
/// proportional font the digit is the widest thing a clock face carries, so
/// the slot comes out generous rather than short. Cached because it is asked
/// for on every rebuild of a bar that rebuilds per frame, and the answer
/// depends only on the face, the size and the count.
double monoSlotWidth(TextStyle style, int characters) {
  final key = (style.fontFamily, style.fontSize ?? 12.0, characters);
  final hit = _slotWidths[key];
  if (hit != null) return hit;
  final painter = TextPainter(
    text: TextSpan(text: '0' * characters, style: style),
    textDirection: TextDirection.ltr,
    maxLines: 1,
  )..layout();
  final width = painter.width;
  painter.dispose();
  _slotWidths[key] = width;
  return width;
}

final Map<(String?, double, int), double> _slotWidths = {};

const EdgeInsets readoutPadding = EdgeInsets.symmetric(horizontal: 6);

/// A readout drawn as a **value well** stands this tall, whatever size its own
/// type is. Stated rather than grown out of the text, so the timecode at 11
/// and the frame count at 10 are two faces of one height rather than two
/// nearly-equal boxes side by side, and so both fit the 19px secondary row
/// they sit in with two clear above and below.
const double readoutWellHeight = 15;

const double _pixelsPerFrame = 4;

/// A clock readout in a fixed slot: click it to type a new time.
///
/// [format] writes the frame the way this readout says times; [parse] reads
/// what was typed back into a frame, or returns null when it is not a time at
/// all — in which case the edit is dropped and the readout goes back to
/// showing where things really are. A parsed frame is clamped into
/// `[minFrame, maxFrame]` before it is handed to [onCommit].
class TimeReadout extends StatefulWidget {
  final int frame;

  final String Function(int frame) format;

  final int? Function(String text) parse;

  /// How wide the slot is, in characters — the longest thing this readout can
  /// ever say, so nothing moves as it counts.
  final int widthChars;

  final TextStyle style;

  /// Where a typed or dragged frame goes, already clamped.
  final ValueChanged<int> onCommit;

  final int minFrame;
  final int maxFrame;

  final bool draggable;

  /// The live frame during a drag, for a caller that shows the value it is
  /// dragging before the drag ends. [onCommit] still fires on release.
  final ValueChanged<int>? onDragLive;

  /// A drag that ended without ever moving a whole frame, or was cancelled —
  /// what a caller staging a live value uses to put its staging back.
  final VoidCallback? onDragCancel;

  final String? tooltip;

  /// Draw the readout as a **value well** — the inset `surface_0` face inside
  /// a hairline that [DragValueField] wears at rest (§2.1/§3.1).
  ///
  /// The well is what says *editable*. Without it a readout is bare text that
  /// happens to answer a click, which is a thing nobody clicks: the recess is
  /// the whole of the invitation, and it costs no colour to make.
  final bool well;

  /// How tall the well stands. A readout beside a [DragValueField] passes
  /// `wellHeight`, so the two are one height.
  final double wellFaceHeight;

  /// What the **editor** is seeded with, when that is not what the readout
  /// shows. The frame count rests as `f48` and edits as `48`: the `f`
  /// is a label saying which clock this is, not a digit, and leaving it in the
  /// field made every edit start by stepping over it. It goes back on at
  /// commit, because [format] is what draws the resting face.
  ///
  /// Null means the editor starts from [format], which is every other readout.
  final String Function(int frame)? editFormat;

  final bool clock;

  final bool commitOnLeave;

  const TimeReadout({
    super.key,
    required this.frame,
    required this.format,
    required this.parse,
    required this.widthChars,
    required this.style,
    required this.onCommit,
    required this.minFrame,
    required this.maxFrame,
    this.wellFaceHeight = readoutWellHeight,
    this.draggable = false,
    this.onDragLive,
    this.onDragCancel,
    this.tooltip,
    this.well = false,
    this.editFormat,
    this.clock = false,
    this.commitOnLeave = true,
  });

  @override
  State<TimeReadout> createState() => _TimeReadoutState();
}

class _TimeReadoutState extends State<TimeReadout>
    implements TextSelectionGestureDetectorBuilderDelegate {
  final ClockController _controller = ClockController();
  final FocusNode _focus = FocusNode();
  bool _editing = false;
  bool _hovered = false;

  final GlobalKey<EditableTextState> textFieldKey = GlobalKey();

  @override
  GlobalKey<EditableTextState> get editableTextKey => textFieldKey;

  @override
  bool get forcePressEnabled => false;

  @override
  bool get selectionEnabled => true;

  double _dragAccum = 0;

  int? _dragged;
  int _dragFrom = 0;

  int get _low => widget.minFrame;
  int get _high => widget.maxFrame < _low ? _low : widget.maxFrame;

  final DragEscape _escape = DragEscape();

  Set<VoidCallback>? _held;

  String _seeded = '';

  @override
  void initState() {
    super.initState();
    _focus.addListener(() {
      if (_focus.hasFocus || !_editing || !mounted) return;
      if (widget.commitOnLeave) {
        _leave();
      } else if (WidgetsBinding.instance.lifecycleState
          case null || AppLifecycleState.resumed) {
        _cancel();
      }
    });
    _held = Provider.of<LumitState?>(context, listen: false)?.heldTyping;
    _held?.add(_leave);
  }

  void _leave() {
    if (!_editing || !mounted || !widget.commitOnLeave) return;
    _controller.text == _seeded ? _cancel() : _commitTyped();
  }

  void _dropDrag() {
    final from = _dragFrom;
    setState(() => _dragged = null);
    if (widget.onDragCancel case final cancel?) {
      cancel();
    } else {
      widget.onDragLive?.call(from);
    }
  }

  @override
  void dispose() {
    _held?.remove(_leave);
    _escape.dispose();
    _controller.dispose();
    _focus.dispose();
    super.dispose();
  }

  void _menu(Offset at) {
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        width: 160,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            MenuRow(
              key: const ValueKey('time-readout-copy'),
              onPressed: () {
                close(null);
                Clipboard.setData(
                    ClipboardData(text: widget.format(widget.frame)));
              },
              child: MenuLabel(l10n.paramMenuCopyValue),
            ),
            MenuRow(
              key: const ValueKey('time-readout-paste'),
              onPressed: () async {
                close(null);
                final data = await Clipboard.getData(Clipboard.kTextPlain);
                final frame = widget.parse(data?.text?.trim() ?? '');
                if (frame == null || !mounted) return;
                widget.onCommit(
                    frame.clamp(widget.minFrame, widget.maxFrame));
              },
              child: MenuLabel(l10n.paramMenuPasteValue),
            ),
          ],
        ),
      ),
    );
  }

  void _beginEdit() {
    var text = (widget.editFormat ?? widget.format)(widget.frame);
    if (widget.clock) text = _padded(text);
    setState(() {
      _editing = true;
      _controller.clock = widget.clock;
      _seeded = _controller.text = text;
      // Selected, not merely placed: a readout is retyped far more often than
      // it is amended, and a caret at the end would make every edit start with
      // a select-all of its own.
      _controller.selection =
          TextSelection(baseOffset: 0, extentOffset: text.length);
    });
  }

  void _commitTyped() {
    if (!_editing) return;
    final parsed = widget.parse(_controller.text);
    setState(() => _editing = false);
    if (parsed == null) return;
    widget.onCommit(parsed.clamp(_low, _high));
  }

  String _padded(String text) =>
      text.padLeft(widget.format(_high).length, '0');

  String? _wholeTime(String text) => switch (widget.parse(text)) {
        final f? => _padded(widget.format(f.clamp(_low, _high))),
        null => null,
      };

  void _cancel() => setState(() => _editing = false);

  Widget _clockKeys(Widget child) => !widget.clock
      ? child
      : Actions(
          actions: {
            DeleteCharacterIntent: CallbackAction<DeleteCharacterIntent>(
              onInvoke: (intent) {
                _controller.value = ClockDigits.delete(_controller.value,
                    forward: intent.forward);
                return null;
              },
            ),
          },
          child: child,
        );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final states = {
      if (_editing) WidgetState.focused,
      if (_hovered) WidgetState.hovered,
    };
    // The well's hairline insets its own child, so a welled readout is two
    // pixels wider than a bare one and its slot holds the same digits.
    // Never narrower than the far ends it can reach: a comp of a hundred
    // hours writes a third hour digit, and a slot cut for two would lose it.
    final chars = [
      widget.widthChars,
      widget.format(_low).length,
      widget.format(_high).length,
    ].reduce(math.max);
    final width = monoSlotWidth(widget.style, chars) +
        readoutPadding.horizontal +
        (widget.well ? 2 : 0);

    final Widget inner = _editing
        ? Focus(
            onKeyEvent: (node, event) {
              if (event is KeyDownEvent &&
                  event.logicalKey == LogicalKeyboardKey.escape) {
                _cancel();
                return KeyEventResult.handled;
              }
              return KeyEventResult.ignored;
            },
            child: _clockKeys(
              TextFieldGestures(delegate: this, context: context)
                  .buildGestureDetector(
                child: EditableText(
                  key: textFieldKey,
                  controller: _controller,
                  focusNode: _focus,
                  autofocus: true,
                  inputFormatters:
                      widget.clock ? [ClockDigits(_wholeTime)] : null,
                  style: widget.style.copyWith(color: t.textPrimary),
                  cursorColor: t.accent,
                  backgroundCursorColor: t.surface2,
                  selectionColor: t.accent.withValues(alpha: 0.5),
                  // The resting face's own anchor (see the `Text` below), so
                  // the reading does not jump across its slot on the click that
                  // opens the editor.
                  textAlign: TextAlign.right,
                  onSubmitted: (_) => _commitTyped(),
                  // Clicking away finishes the edit rather than throwing it
                  // away: people leave a field by looking at the next thing.
                  onTapOutside: (_) =>
                      widget.commitOnLeave ? _leave() : _cancel(),
                ),
              ),
            ),
          )
        : Text(
            widget.format(_dragged ?? widget.frame),
            style: widget.style,
            // Right-anchored, like every other number in the editor — and
            // here it is load-bearing rather than a convention. A readout's
            // slot is cut for the longest reading it can carry, so a shorter
            // one leaves slack; and the editor's text is not always the
            // resting text (`F48` rests, `48` edits). Anchored left,
            // clicking the frame count threw its digits one glyph to the left
            // the moment the letter went. Anchored right, the digits that
            // survive the change stay exactly where they were.
            textAlign: TextAlign.right,
            maxLines: 1,
            overflow: TextOverflow.clip,
            softWrap: false,
          );

    final Widget slot = MouseRegion(
      cursor: widget.draggable
          ? SystemMouseCursors.resizeLeftRight
          : SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        supportedDevices: dragDevices,
        behavior: HitTestBehavior.opaque,
        onTap: _editing ? null : _beginEdit,
        onSecondaryTapUp: (d) {
          if (!_editing) _menu(d.globalPosition);
        },
        onHorizontalDragStart: widget.draggable
            ? (_) {
                _dragAccum = 0;
                _dragged = null;
                _dragFrom = widget.frame;
                _escape.begin(_dropDrag);
              }
            : null,
        onHorizontalDragUpdate: widget.draggable
            ? (d) {
                if (!_escape.running) return;
                // Shift scrubs coarse (×10), Ctrl fine (×0.1) — with whole
                // frames, fine means ten times the drag per frame.
                _dragAccum += d.delta.dx * scrubFactor();
                final steps = (_dragAccum / _pixelsPerFrame).truncate();
                if (steps == 0) return;
                _dragAccum -= steps * _pixelsPerFrame;
                final next =
                    ((_dragged ?? widget.frame) + steps).clamp(_low, _high);
                setState(() => _dragged = next);
                widget.onDragLive?.call(next);
              }
            : null,
        onHorizontalDragEnd: widget.draggable
            ? (_) {
                if (!_escape.end()) return;
                final last = _dragged;
                setState(() => _dragged = null);
                if (last != null) {
                  widget.onCommit(last);
                } else if (!_editing) {
                  // Never crossed a whole frame: the press was a click that
                  // wobbled, not a scrub — cancel the drag, then do what the
                  // click meant and open the editor.
                  widget.onDragCancel?.call();
                  _beginEdit();
                }
              }
            : null,
        onHorizontalDragCancel: widget.draggable ? _escape.revert : null,
        child: Container(
          width: width,
          height: widget.well ? widget.wellFaceHeight : null,
          padding: (widget.well
                  ? readoutPadding + const EdgeInsets.all(1)
                  : readoutPadding) -
              (_editing ? const EdgeInsets.only(right: 3) : EdgeInsets.zero),
          alignment: Alignment.centerRight,
          decoration: widget.well || _editing
              ? t.m.wellBox(context, states)
              : BoxDecoration(
                  color: _hovered ? t.m.wash : null,
                  borderRadius: BorderRadius.circular(t.m.rSm),
                ),
          foregroundDecoration: widget.well ? t.m.wellEdge(states) : null,
          child: inner,
        ),
      ),
    );

    final tip = widget.tooltip;
    return tip == null ? slot : LumitTooltip(message: tip, child: slot);
  }
}
