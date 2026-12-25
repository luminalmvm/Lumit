
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import '../../state/os_keys.dart';
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart'
    show kDoubleTapTimeout, kDoubleTapTouchSlop, kPrimaryButton;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../../l10n/strings.dart';
import '../../src/rust/api/project.dart' show ProjectReference;
import '../../state/app_state.dart' show LumitState;
import '../../state/staged_edit.dart';
import '../../theme/theme.dart';
import '../../theme/style_sheet.dart';
import '../pointer_hold.dart';
import '../drag_escape.dart';
import '../time_readout.dart' show monoSlotWidth;
import 'base.dart';
import 'digits.dart';
import 'menus.dart';
import 'motion.dart';
import 'popups.dart';
import 'text_field.dart' show TextFieldGestures;
import 'value_arithmetic.dart';

/// The **modifier ladder** a value scrub runs on, coarsest first — the study's
/// four rungs (`notes-editor-ux.md` §3, docs/impl
/// /timeline-interaction.md polish 27), which are After Effects' own two with
/// a finer one under them: `Shift` ×10, nothing held ×1, `Ctrl` ×0.1, `Alt`
/// ×0.01.
///
/// Ordered, because the list is both the arithmetic and the chip's drawing:
/// [ScrubLadder] boxes whichever rung [scrubFactor] is answering.
const List<double> scrubLadder = [10, 1, 0.1, 0.01];

/// How much a scrub tick is worth right now, from the modifier keys — the
/// [scrubLadder]'s four rungs. Sampled inside the drag handler on every
/// update, so pressing or releasing a modifier mid-drag takes effect at once.
///
/// Coarse beats fine where two are held at once: `Shift` first, then `Alt`,
/// then `Ctrl`. A ladder needs one answer, and the one the hand meant is the
/// one it pressed on purpose — which, with two held, cannot be told apart, so
/// the order is fixed here rather than guessed.
double scrubFactor() => HardwareKeyboard.instance.isShiftPressed
    ? 10
    : HardwareKeyboard.instance.isAltPressed
        ? 0.01
        : ctrlHeld()
            ? 0.1
            : 1;

/// The floating **sensitivity ladder** shown while a value scrub runs (polish
/// 27, study §3): all four rungs at once, the one in force boxed, so the
/// modifier that makes a drag fine is learned by using the field rather than
/// by reading the manual.
///
/// Transient and local (P1): [DragValueField] puts it up on the pointer's way
/// down and takes it down on release, and the resting panel keeps every pixel
/// it had.
class ScrubLadder extends StatelessWidget {
  final double factor;

  const ScrubLadder({super.key, required this.factor});

  static List<String> get labels => [
        l10n.scrubLadderShift,
        l10n.scrubLadderBase,
        l10n.scrubLadderCtrl,
        l10n.scrubLadderAlt,
      ];

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final m = t.m;
    return IgnorePointer(
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 2, vertical: 2),
        decoration: m.raisedBox(context, const {}, radius: m.rSm),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            // Coarsest on the right, finest on the left: the chip reads the
            // way the drag does, and the rungs sit in the order the study
            // draws them (ALT · CTRL · BASE · SHIFT).
            for (var i = scrubLadder.length - 1; i >= 0; i--)
              Container(
                margin: const EdgeInsets.symmetric(horizontal: 1),
                padding:
                    const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
                decoration: BoxDecoration(
                  color: factor == scrubLadder[i] ? m.press : null,
                  borderRadius: BorderRadius.circular(m.rSm - m.pad),
                ),
                child: Text(
                  labels[i],
                  style: t.mono.copyWith(
                    fontSize: t.caption.fontSize,
                    color:
                        factor == scrubLadder[i] ? t.textPrimary : t.textMuted,
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class ValueEditorFocusNode extends FocusNode {
  final VoidCallback leave;

  ValueEditorFocusNode({required this.leave, super.onKeyEvent});
}

/// A value well's height in a panel: **20** (docs/15 §12A.6). Fixed
/// rather than grown from the number inside it, because the mockups' heights
/// are canonical and a well that measured its own font drifted with the face.
/// Dialog wells are 22 and set their own; they do not come through here yet.
const double wellHeight = 20;

/// The number inside a well: **11px mono**, the size the approved mockups
/// compute for every `.well` they draw (§7.1's mono row). It had been
/// 13, which is a size the mockups use nowhere and which crowded the well's
/// 20 from the inside.
const double wellTextSize = 11;

/// The number on a **bar**, where the drawing gives it no well: 10px mono, the
/// Viewer bottom bar's own `+0.0`. A bar reading is an aside beside the
/// picture, and it is set a size down from a panel's editable value.
const double barValueTextSize = 10;

DateTime? _setExpressionAt;
bool _setExpressionSelects = true;

/// Set expression was chosen from a value's menu. The row the value turns
/// into asks [tookSetExpression], and opens its editor when it was. A seeded
/// number opens selected, so the first key replaces it; a dropped reference
/// keeps the caret after it, which is [select] false.
void noteSetExpression({bool select = true}) {
  _setExpressionAt = DateTime.now();
  _setExpressionSelects = select;
}

bool get setExpressionSelects => _setExpressionSelects;

/// Whether Set expression was chosen a moment ago. It answers yes once.
bool tookSetExpression() {
  final at = _setExpressionAt;
  _setExpressionAt = null;
  return at != null &&
      DateTime.now().difference(at) < const Duration(seconds: 1);
}

/// Sees every edit the value wells under it make, and whether each was typed
/// (or reset, or pasted) or dragged. The Timeline puts one round each property
/// row, so an edit on a row with several picked keys can move them all.
class ValueEditScope extends InheritedWidget {
  final void Function(bool typed, VoidCallback edit) run;

  const ValueEditScope({super.key, required this.run, required super.child});

  @override
  bool updateShouldNotify(ValueEditScope old) => false;
}

/// The menu of the property around a value well, which a right press on the well
/// opens in place of the well's own.
class ValueMenuScope extends InheritedWidget {
  final void Function(BuildContext context, Offset at) open;

  const ValueMenuScope({super.key, required this.open, required super.child});

  @override
  bool updateShouldNotify(ValueMenuScope old) => false;
}

class ValueTabScope extends InheritedWidget {
  const ValueTabScope({super.key, required super.child});

  @override
  bool updateShouldNotify(ValueTabScope old) => false;
}

class _WellFocusNode extends ControlFocusNode {
  _WellFocusNode() : super(debugLabel: 'value');
}

class _WellOrder extends ReadingOrderTraversalPolicy {
  List<FocusNode> sorted(List<FocusNode> nodes, FocusNode from) =>
      sortDescendants(nodes, from).toList();
}

/// The **value well** (docs/15-DESIGN.md §2.1/§3.1): drag horizontally
/// to adjust, click to type, right-click for Reset / Copy / Paste.
///
/// In plain terms, a number you can edit is drawn as a *recess* rather than as
/// a raised box: the sunk surface, darker than the panel around it, inside an
/// ink ring. The well is what says "editable". The number itself is mono at
/// [wellTextSize]. The ring firms under the pointer and while it is dragged,
/// and the number takes `animated` when the property is keyed ([keyed]).
///
/// [resetTo] is the field's known default — Reset appears only when a call site
/// supplies one.
class DragValueField extends StatefulWidget {
  final num value;
  final num min;
  final num max;
  final double speed;
  final int decimals;
  final String? suffix;

  /// What the resting face reads in place of nought, for a field whose
  /// nought means "work it out", such as a box height of Auto.
  final String? zeroLabel;

  /// What the resting face reads in place of the number, for a value with
  /// words of its own, such as a pan's C, L 30 and R 20. Typing still takes
  /// the plain number.
  final String Function(num value)? reading;
  final num? resetTo;
  final bool doubleTapReset;

  /// Whether a positive value is shown with its `+`.
  ///
  /// For a field whose zero is a *middle* rather than a floor — the Viewer's
  /// exposure in stops, which reads `+1.4` and `-2.3` — so the sign is
  /// part of the reading and the number does not appear to jump width when it
  /// crosses zero. Display only: what is typed, copied and pasted is the plain
  /// number, and `+1.4` parses as readily as `1.4`.
  final bool signed;

  /// The property this well edits has keyframes on it, so the number rests in
  /// `animated` rather than `text_primary` (§3.1). A live drag still wins: a
  /// value in hand is `accent` whether or not it is keyed.
  final bool keyed;

  /// The well's own fill, for the rare ground `surface0` cannot sit on. It is
  /// the inset every well now takes by default (§2.1), so a call site has no
  /// reason to pass anything.
  final Color? fill;

  /// Drawn **bare**: no inset, no hairline, the number alone at a bar's own
  /// 10px in `text_secondary`.
  ///
  /// One caller, and it is a measurement rather than a taste: the approved
  /// Viewer drawing sets the exposure as a plain `.mono` span on the bottom
  /// bar, with no background and no border, where every other editable number
  /// in the application rests in a well. A 20px well in a 22px bar would leave
  /// a pixel of ground above and below it and read as the bar's own edge.
  /// Everything else about the field is unchanged — the scrub, the modifier
  /// ladder, click-to-type, the context menu — and the drag and focus colours
  /// still speak, through the number rather than through an edge it has not
  /// got.
  final bool bare;
  final ValueChanged<num> onChanged;

  final VoidCallback? onChangeStart;

  /// Fired with the live value on every accumulated drag tick, when
  /// supplied, for a row that echoes the number itself. Either way the
  /// release's edit is staged on each tick, shown and heard but not written,
  /// and committed once when the drag ends.
  final ValueChanged<num>? onChangeLive;

  /// Fired once, with the final value, when a drag ends (mouse-up). Falls
  /// back to [onChanged] when null. Reset/Copy/Paste and the text-edit commit
  /// always call [onChanged] directly and never this — they are already
  /// one-shot edits, not a drag.
  final ValueChanged<num>? onChangeEnd;

  /// Fired when a drag is cancelled (a gesture cancel, or a released drag
  /// that never crossed one [speed] increment — so nothing was ever ticked).
  final VoidCallback? onDragCancel;

  final bool stageLive;

  final ValueChanged<num>? onStage;

  const DragValueField({
    super.key,
    required this.value,
    required this.min,
    required this.max,
    required this.onChanged,
    this.speed = 1,
    this.decimals = 0,
    this.suffix,
    this.zeroLabel,
    this.reading,
    this.resetTo,
    this.doubleTapReset = false,
    this.signed = false,
    this.keyed = false,
    this.fill,
    this.bare = false,
    this.onChangeStart,
    this.onChangeLive,
    this.onChangeEnd,
    this.onDragCancel,
    this.stageLive = true,
    this.onStage,
    this.setExpression,
    this.autofocus = false,
    this.onSubmitted,
  });

  final bool autofocus;

  /// Fired after [onChanged] when the number was committed with `Enter`, and
  /// not when the editor was clicked or tabbed away from. For the same small
  /// box, which shuts once its number is in.
  final VoidCallback? onSubmitted;

  final VoidCallback? setExpression;

  @override
  State<DragValueField> createState() => _DragValueFieldState();
}

class _DragValueFieldState extends State<DragValueField>
    implements TextSelectionGestureDetectorBuilderDelegate {
  (Duration, Offset)? _firstPress;
  bool _editing = false;
  bool _typed = false;

  /// Whether the field has still to take the focus it opens with. Once only:
  /// the resting face is mounted again each time the editor shuts, and taking
  /// the focus again there would open the editor straight back up.
  late bool _autofocus = widget.autofocus;
  bool _hover = false;
  bool _focused = false;

  bool _dragging = false;
  double _dragAccum = 0;
  final PointerHold _hold = PointerHold();
  PointerDeviceKind? _pressKind;

  /// The last value ticked this drag (shown, or sent to [onChangeLive]), or
  /// null before the first tick / after a commit or cancel. Distinguishes "a
  /// released drag that ticked at least once" (commit the last value) from "a
  /// released drag that never crossed one [DragValueField.speed] increment"
  /// (nothing to commit — a no-op cancel, which still opens the editor: the
  /// press was a click that wobbled, not a scrub).
  num? _lastDragValue;

  /// The project while a drag holds an undo group open. A row that writes on
  /// every tick would otherwise leave one undo step per tick.
  ProjectReference? _group;
  final StagedEdit _staged = StagedEdit();

  num get _shown => widget.onChangeLive == null
      ? _lastDragValue ?? widget.value
      : widget.value;

  final DragEscape _escape = DragEscape();
  num _dragFrom = 0;

  void _cancelDrag() {
    _hold.end();
    final moved = _lastDragValue != null;
    _lastDragValue = null;
    _hideLadder();
    setState(() => _dragging = false);
    _staged.cancel();
    if (widget.onDragCancel case final cancel?) {
      cancel();
    } else if (moved) {
      _edit(false, () => widget.onChangeLive?.call(_dragFrom));
    }
    _closeGroup();
  }

  void _closeGroup() {
    final group = _group;
    _group = null;
    try {
      group?.endUndoGroup();
    } catch (_) {
      return;
    }
  }

  late TextEditingController _controller;
  late final FocusNode _focus =
      ValueEditorFocusNode(leave: _leave, onKeyEvent: _onEditorKey);

  /// The floating [ScrubLadder], up only while a drag runs (polish 27).
  ///
  /// An overlay entry rather than a child of this field: the chip is bigger
  /// than the well it belongs to and every well in the application sits in a
  /// row that would either clip it or make room for it, and making room is a
  /// resting-state change (P1). Placed from the field's rect taken once at the
  /// down — a field does not move while it is being scrubbed — so a pointer
  /// move costs the overlay nothing.
  OverlayEntry? _ladder;

  /// Which rung is boxed, read afresh whenever a modifier goes down or up.
  /// A notifier rather than `setState`, so a modifier pressed mid-drag
  /// repaints the chip alone and not the panel behind it.
  final ValueNotifier<double> _factor = ValueNotifier<double>(1);

  /// Modifiers pressed and released **without the pointer moving** still change
  /// what the next pixel is worth, so the chip cannot wait for a drag update to
  /// find out. Never handles the key: it only looks.
  bool _ladderKey(KeyEvent event) {
    _factor.value = scrubFactor();
    return false;
  }

  void _showLadder() {
    final overlay = rootOverlayOf(context);
    final box = context.findRenderObject();
    final overlayBox = overlay?.context.findRenderObject();
    // No overlay above this field (a bare widget-test host) simply means no
    // chip: the scrub itself is unaffected.
    if (overlay == null ||
        box is! RenderBox ||
        !box.hasSize ||
        overlayBox is! RenderBox) {
      return;
    }
    final top =
        box.localToGlobal(Offset(box.size.width / 2, 0), ancestor: overlayBox);
    final scope = ThemeScope.of(context);
    _factor.value = scrubFactor();
    _ladder = OverlayEntry(
      builder: (_) => Positioned(
        left: top.dx,
        top: top.dy - 4,
        // Centred over the field and sitting just above it, wherever that
        // leaves it: the chip is placed by its own bottom-centre, so a field
        // at the left edge of the window does not push it off screen.
        child: FractionalTranslation(
          translation: const Offset(-0.5, -1),
          // The overlay is above this field's own ThemeScope, so the chip is
          // handed the scope again on its way in.
          child: ThemeScope(
            theme: scope.theme,
            animationLevel: scope.animationLevel,
            showTooltips: scope.showTooltips,
            child: ValueListenableBuilder<double>(
              valueListenable: _factor,
              builder: (_, factor, __) => ScrubLadder(factor: factor),
            ),
          ),
        ),
      ),
    );
    overlay.insert(_ladder!);
    HardwareKeyboard.instance.addHandler(_ladderKey);
  }

  void _hideLadder() {
    HardwareKeyboard.instance.removeHandler(_ladderKey);
    _ladder?.remove();
    _ladder = null;
  }

  /// `Escape` in the open editor: shut it and keep the value the field had.
  /// Every other way out commits what was typed — Enter, Tab, clicking away —
  /// so without this a half-typed number had no way back.
  ///
  /// Clearing `_editing` first matters: the focus listener below commits on
  /// focus loss, and closing the editor is what loses it.
  KeyEventResult _onEditorKey(FocusNode node, KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape &&
        _editing) {
      setState(() => _editing = false);
      return KeyEventResult.handled;
    }
    if (event is! KeyUpEvent &&
        event.logicalKey == LogicalKeyboardKey.tab &&
        !HardwareKeyboard.instance.isControlPressed &&
        _editing) {
      final back = HardwareKeyboard.instance.isShiftPressed;
      if (_neighbour(back) case final next?) {
        FocusTraversalPolicy.defaultTraversalRequestFocusCallback(next,
            alignmentPolicy: back
                ? ScrollPositionAlignmentPolicy.keepVisibleAtStart
                : ScrollPositionAlignmentPolicy.keepVisibleAtEnd);
        return KeyEventResult.handled;
      }
    }
    return KeyEventResult.ignored;
  }

  FocusNode? _neighbour(bool back) {
    final panel =
        context.getElementForInheritedWidgetOfExactType<ValueTabScope>();
    final scope = _focus.nearestScope;
    if (panel == null || scope == null) return null;
    final order = _WellOrder().sorted([
      _focus,
      for (final node in scope.traversalDescendants)
        if (node is _WellFocusNode &&
            node.context
                    ?.getElementForInheritedWidgetOfExactType<ValueTabScope>() ==
                panel)
          node,
    ], _focus);
    if (order.length < 2) return null;
    return order[(order.indexOf(_focus) + (back ? -1 : 1)) % order.length];
  }

  final _WellFocusNode _idleFocus = _WellFocusNode();

  final GlobalKey<EditableTextState> textFieldKey = GlobalKey();

  @override
  GlobalKey<EditableTextState> get editableTextKey => textFieldKey;

  late final _gestures = TextFieldGestures(delegate: this, context: context);

  @override
  bool get forcePressEnabled => false;

  @override
  bool get selectionEnabled => true;

  @override
  void initState() {
    super.initState();
    _controller = TextEditingController();
    _focus.addListener(() {
      if (!_focus.hasFocus && _editing) _commitText();
    });
    _held = Provider.of<LumitState?>(context, listen: false)?.heldTyping;
    _held?.add(_flushOpen);
  }

  Set<VoidCallback>? _held;

  void _flushOpen() {
    if (_editing && mounted) _commitText();
  }

  @override
  void dispose() {
    // The chip lives in the Overlay rather than under this field, so a field
    // disposed mid-drag would leave it on screen over whatever came next.
    _held?.remove(_flushOpen);
    _hideLadder();
    _hold.end();
    _escape.dispose();
    _staged.cancel();
    _closeGroup();
    _refusal?.cancel();
    _factor.dispose();
    _controller.dispose();
    _focus.dispose();
    _idleFocus.dispose();
    super.dispose();
  }

  @override
  void didUpdateWidget(DragValueField old) {
    super.didUpdateWidget(old);
    if (_editing && !_typed && widget.value != old.value) _seed();
  }

  /// Open the text editor with the whole value selected — a value box is
  /// retyped far more often than it is amended, and a selected value means
  /// the first keystroke replaces it.
  void _beginEdit() {
    setState(() {
      _editing = true;
      _typed = false;
      _focused = false;
      _autofocus = false;
      _seed();
    });
    _focus.requestFocus();
  }

  void _seed() {
    final text = _plain(widget.value);
    _controller.value = TextEditingValue(
        text: text,
        selection: TextSelection(baseOffset: 0, extentOffset: text.length));
  }

  /// The face both states are set in: the resting reading and the open
  /// editor, so neither can drift from the other.
  TextStyle _valueStyle(LumitTheme t) =>
      t.mono.copyWith(fontSize: widget.bare ? barValueTextSize : wellTextSize);

  /// How wide the open editor draws — the full number's width plus the well's
  /// padding and its edge, and never narrower than [_minWidth].
  ///
  /// The reading is monospaced, so a character count is a width; [monoSlotWidth]
  /// is the same measurement the readouts use, and caches by face and length.
  double _restingWidth(LumitTheme t) => math.max(
      monoSlotWidth(_valueStyle(t), _format(widget.value, full: true).length) +
          (widget.bare ? 0 : 12) +
          2,
      _minWidth(t));

  /// The narrowest a well draws: six characters. A reading that gains a digit
  /// as it is dragged, 9.9 to 10.0, then does not push its neighbour along,
  /// and a longer number typed over a short one stays in view. A bare number
  /// keeps its own width, as a bar has no room to spare.
  double _minWidth(LumitTheme t) =>
      widget.bare ? 0 : monoSlotWidth(_valueStyle(t), 6) + 12 + 2;

  String _format(num v, {bool full = false}) {
    if (widget.reading case final reading?) return reading(v);
    if (v == 0 && widget.zeroLabel != null) return widget.zeroLabel!;
    var s = full ? _plain(v) : _short(v);
    // `toStringAsFixed` already carries a minus; only the plus has to be put
    // back, and only where the reading is signed.
    if (widget.signed && !s.startsWith('-')) s = '+$s';
    return widget.suffix == null ? s : '$s${widget.suffix}';
  }

  void _edit(bool typed, VoidCallback edit) {
    final scope = context.getInheritedWidgetOfExactType<ValueEditScope>();
    scope == null ? edit() : scope.run(typed, edit);
  }

  void _commitText({bool submitted = false}) {
    if (!submitted && !_typed) {
      setState(() => _editing = false);
      return;
    }
    final raw = _controller.text.replaceAll((widget.suffix ?? '').trim(), '').trim();
    final parsed = _typed
        ? parseNumberField(raw)?.clamp(widget.min, widget.max)
        : widget.value;
    if (parsed != null) {
      _edit(true, () => widget.onChanged(parsed));
      if (submitted) widget.onSubmitted?.call();
    } else if (raw.isNotEmpty) {
      // Neither a number nor a sum. The edge says so, and on Enter the
      // editor stays open with what was typed, so it can be put right.
      // Pressing Enter has already asked to drop the focus, and asking for
      // it back is what cancels that.
      _refuse();
      if (submitted) {
        _focus.requestFocus();
        return;
      }
    }
    setState(() => _editing = false);
  }

  void _leave() {
    _commitText();
    _focus.unfocus();
  }

  /// What was typed could not be read: the edge takes the error colour for a
  /// moment and then lets go. No message, the same as a well has always been.
  bool _refused = false;
  Timer? _refusal;

  int _refusals = 0;

  void _refuse() {
    _refusal?.cancel();
    setState(() {
      _refused = true;
      _refusals++;
    });
    _refusal = Timer(const Duration(milliseconds: 900), () {
      if (mounted) setState(() => _refused = false);
    });
  }

  /// The plain numeric string (no suffix) — what Copy puts on the clipboard and
  /// what Paste parses back, so a value round-trips between fields.
  String _plain(num v) => widget.decimals == 0
      ? v.round().toString()
      : fixedText(v, widget.decimals);

  String _short(num v) {
    if (v.abs() < 1) return _plain(v);
    final whole = v.abs().round().toString().length;
    final places = math.min(widget.decimals, math.max(0, 3 - whole));
    return places == 0
        ? v.round().toString()
        : fixedText(v, places);
  }

  bool get _atDefault {
    final fallback = widget.resetTo;
    return fallback != null && (widget.value - fallback).abs() < 1e-5;
  }

  /// The value's right-click menu: the property's own where it has one
  /// ([ValueMenuScope]), else Reset where a default is known, and Copy and Paste
  /// over the system clipboard with the field's own clamp.
  Future<void> _contextMenu(BuildContext context, Offset globalPos) async {
    final scope = context.getInheritedWidgetOfExactType<ValueMenuScope>();
    if (scope != null) {
      scope.open(context, globalPos);
      return;
    }
    // Read first, so Paste value greys with nothing it can take.
    final clip = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    final pasted = clip == null
        ? null
        : parseNumberField(clip.replaceAll(widget.suffix ?? '', '').trim());
    if (!context.mounted) return;
    showLumitPopup<void>(
      context: context,
      position: globalPos,
      builder: (close) {
        void done() => close(null);
        return FloatSurface(
          child: IntrinsicWidth(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (widget.resetTo != null) ...[
                  MenuRow(
                    enabled: !_atDefault,
                    onPressed: () {
                      done();
                      _reset();
                    },
                    child: MenuLabel(l10n.reset, enabled: !_atDefault),
                  ),
                  const MenuDivider(),
                ],
                MenuRow(
                  onPressed: () {
                    done();
                    Clipboard.setData(ClipboardData(text: _plain(widget.value)));
                  },
                  child: MenuLabel(l10n.paramMenuCopyValue),
                ),
                MenuRow(
                  enabled: pasted != null,
                  onPressed: () {
                    done();
                    if (pasted != null && mounted) {
                      _edit(
                          true,
                          () => widget
                              .onChanged(pasted.clamp(widget.min, widget.max)));
                    }
                  },
                  child: MenuLabel(l10n.paramMenuPasteValue,
                      enabled: pasted != null),
                ),
                if (widget.setExpression != null) ...[
                  const MenuDivider(),
                  MenuRow(
                    onPressed: () {
                      done();
                      noteSetExpression();
                      widget.setExpression?.call();
                    },
                    child: MenuLabel(l10n.menuAddExpression,
                        action: 'expression.add'),
                  ),
                ],
              ],
            ),
          ),
        );
      },
    );
  }

  void _press(PointerDownEvent event) {
    final first = _firstPress;
    _firstPress = null;
    if (event.buttons != kPrimaryButton) return;
    if (!_editing) {
      _firstPress = (event.timeStamp, event.position);
    } else if (!_typed && first != null &&
        event.timeStamp - first.$1 <= kDoubleTapTimeout &&
        (event.position - first.$2).distance <= kDoubleTapTouchSlop) {
      setState(() => _editing = false);
      _focus.unfocus();
      if (!_atDefault) _reset();
    }
  }

  void _reset() => _edit(true,
      () => widget.onChanged(widget.resetTo!.clamp(widget.min, widget.max)));

  @override
  Widget build(BuildContext context) {
    final field = _field(context);
    return widget.doubleTapReset && widget.resetTo != null
        ? Listener(onPointerDown: _press, child: field)
        : field;
  }

  Widget _field(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    final m = t.m;
    if (_editing) {
      // **The editor is the resting face, with a caret in it.** Same box, same
      // padding, same border, same type, same right-hand anchor — because
      // anything else moves the number under the pointer that just clicked it,
      // which the owner read as jarring and was right to. It used to be a
      // fixed 72-wide box with the text against its *left* edge, so clicking
      // a well both resized the box and threw the digits across it.
      return Shake(
        count: _refusals,
        child: SizedBox(
        width: _restingWidth(t),
        height: widget.bare ? null : wellHeight,
        child: Container(
          decoration: widget.bare
              ? null
              : m.wellBox(context, const {WidgetState.focused},
                  fill: widget.fill),
          foregroundDecoration: m.wellEdge({
            _refused ? WidgetState.error : WidgetState.focused
          }, style: widget.bare ? PartStyle.none : m.part(context, 'well')),
          // The selection gestures, so a press puts the caret down and a drag
          // highlights — without this the editor took keys but a drag over the
          // text selected nothing. The I-beam says it can be typed in, and a
          // right-click opens the same menu every field has.
          child: MouseRegion(
            cursor: SystemMouseCursors.text,
            child: _gestures.buildGestureDetector(
            child: Padding(
              // The resting face's 6 of padding **plus its 1px edge**: a
              // `Container`'s decoration insets its child by the border it
              // draws and a `DecoratedBox` does not, so the 7 here is what
              // puts the two readings on exactly the same pixel.
              padding: const EdgeInsets.symmetric(horizontal: 7),
              // **Centred down the well, exactly as the resting reading is.**
              // The well hands its child a tight height, and an `EditableText`
              // given one lays its line out at the *top* of it — so the digits
              // rose four and a half pixels the moment the editor opened, on
              // top of not moving sideways. The `Expanded` keeps the full
              // width, which is what the right-hand anchor needs; the `Center`
              // gives the line its natural height and puts it down the middle.
              // The unit stays beside the digits, so the number still says
              // what it counts and does not move when the editor opens.
              child: Center(
                child: Row(children: [
                  Expanded(
                    child: EditableText(
                      key: textFieldKey,
                      controller: _controller,
                      focusNode: _focus,
                      // Mono while focused too, so the number keeps its width
                      // between reading it and typing over it (§7.1), and the
                      // same size as the resting number, so nothing reflows on
                      // the click.
                      style: _valueStyle(t).copyWith(color: t.textPrimary),
                      // The resting face is right-anchored, so the editor is
                      // too: the digits stay where they were even though the
                      // reading loses its sign on the way into the
                      // field.
                      textAlign: TextAlign.right,
                      // A number reads left to right in every language.
                      textDirection: TextDirection.ltr,
                      cursorColor: m.accentLine,
                      backgroundCursorColor: t.surface2,
                      selectionColor: t.accent.withValues(alpha: 0.5),
                      selectionControls: desktopTextSelectionHandleControls,
                      onChanged: (_) => _typed = true,
                      onSubmitted: (_) => _commitText(submitted: true),
                    ),
                  ),
                  if (widget.suffix case final unit?)
                    Text(unit,
                        style: _valueStyle(t).copyWith(color: t.textMuted)),
                ]),
              ),
            ),
          ),
          ),
        ),
        ),
      );
    }
    final states = {
      if (_refused) WidgetState.error,
      if (_hover) WidgetState.hovered,
      if (_focused) WidgetState.focused,
      if (_dragging) WidgetState.pressed,
    };
    final well =
        widget.bare ? PartStyle.none : m.part(context, 'well', states);
    return FocusableActionDetector(
      focusNode: _idleFocus,
      autofocus: _autofocus,
      // Enter only, no Space: this is a number box, and `Enter` opening the
      // editor is what Tab-and-type needs.
      shortcuts: const {
        SingleActivator(LogicalKeyboardKey.enter, includeRepeats: false):
            ActivateIntent(),
        SingleActivator(LogicalKeyboardKey.numpadEnter, includeRepeats: false):
            ActivateIntent(),
      },
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          _beginEdit();
          return null;
        }),
      },
      onFocusChange: (has) {
        setState(() => _focused = has);
        // **Tab arrives ready to type** (§12A.3). The only way this box
        // takes focus is keyboard traversal — a click opens the editor
        // directly — and a value well reached by Tab is one about to be
        // retyped, so it opens its editor at once. `_beginEdit` is the call
        // that already selects the whole value, which is the half the owner
        // read as missing: the hop worked, the first keystroke appended.
        if (has && !_editing) _beginEdit();
      },
      mouseCursor: SystemMouseCursors.resizeLeftRight,
      onShowHoverHighlight: (over) => setState(() => _hover = over),
      child: GestureDetector(
        supportedDevices: dragDevices,
        behavior: HitTestBehavior.opaque,
        onTap: _beginEdit,
        onSecondaryTapDown: (d) => _contextMenu(context, d.globalPosition),
        onHorizontalDragDown: (d) => _hold.begin(d.localPosition, _pressKind),
        onHorizontalDragStart: (_) {
          _hold.start(rootOverlayOf(context));
          _dragAccum = 0;
          _lastDragValue = null;
          setState(() => _dragging = true);
          _showLadder();
          _closeGroup();
          // Null in a bare widget test, where there is no history to group.
          _group = Provider.of<LumitState?>(context, listen: false)?.project
            ?..beginUndoGroup();
          _dragFrom = widget.value;
          _escape.begin(_cancelDrag);
        },
        onHorizontalDragUpdate: (d) {
          if (!_escape.running) return;
          final factor = scrubFactor();
          _factor.value = factor;
          _dragAccum += _hold.moved(d.localPosition, d.delta).dx *
              widget.speed *
              factor;
          if (_dragAccum.abs() >= widget.speed * factor) {
            // The drag runs from its own last tick, not from `widget.value`:
            // pointer events arrive faster than rebuilds, and a base read
            // from the stale prop dropped every chunk but the frame's last —
            // a fast drag lost most of its travel.
            final next = ((_lastDragValue ?? widget.value) + _dragAccum)
                .clamp(widget.min, widget.max);
            _dragAccum = 0;
            if (_lastDragValue == null) {
              _edit(false, () => widget.onChangeStart?.call());
            }
            _lastDragValue = next;
            final live = widget.onChangeLive;
            setState(() {});
            if (live != null) _edit(false, () => live(next));
            if (widget.stageLive) {
              final commit =
                  widget.onStage ?? widget.onChangeEnd ?? widget.onChanged;
              _staged.tick(
                  _group,
                  () => _edit(false, () {
                        commit(next);
                        live?.call(next);
                      }));
            }
          }
        },
        onHorizontalDragEnd: (_) {
          _hold.end();
          if (!_escape.end()) return;
          final v = _lastDragValue;
          _lastDragValue = null;
          _hideLadder();
          setState(() => _dragging = false);
          if (v != null) {
            try {
              _edit(false, () => (widget.onChangeEnd ?? widget.onChanged)(v));
            } finally {
              _staged.cancel();
              _closeGroup();
            }
          } else {
            // Never crossed one speed-increment: nothing was ticked, so the
            // press was a click that wobbled a few pixels, not a scrub. It
            // cancels as a drag — and then does what the click meant, which
            // is open the editor. Before this, a click that moved
            // at all did nothing, and value boxes felt like they swallowed
            // clicks.
            _staged.cancel();
            _closeGroup();
            widget.onDragCancel?.call();
            _beginEdit();
          }
        },
        onHorizontalDragCancel: () {
          _escape.end();
          _cancelDrag();
        },
        child: Listener(
          behavior: HitTestBehavior.opaque,
          onPointerDown: (event) => _pressKind = event.kind,
          child: AnimatedContainer(
          duration: _dragging
              ? Duration.zero
              : (_hover || _focused ? motion.hoverIn : motion.hoverOut)
                  .duration,
          curve: motion.hoverOut.curve,
          height: widget.bare ? null : wellHeight,
          constraints: BoxConstraints(minWidth: _minWidth(t)),
          padding: widget.bare
              ? const EdgeInsets.all(1)
              : const EdgeInsets.symmetric(horizontal: 7, vertical: 1),
          decoration: widget.bare
              ? null
              : m.wellBox(context, states, fill: widget.fill, style: well),
          foregroundDecoration: widget.bare && !_refused
              ? null
              : m.wellEdge(states, style: well),
          child: Align(
            alignment: Alignment.centerRight,
            widthFactor: 1,
            // A number too long for its box is drawn smaller, on one line. It
            // used to wrap, and a ten-digit seed lost its last digit to a
            // second line the box cut off.
            child: FittedBox(
              fit: BoxFit.scaleDown,
              alignment: Alignment.centerRight,
              child: PopDigits(
                _format(_shown, full: _dragging),
                value: _shown,
                live: _dragging,
                style: _valueStyle(t).copyWith(
                  color: !widget.bare ||
                          _dragging ||
                          widget.keyed ||
                          _hover ||
                          _focused ||
                          !_atDefault
                      ? t.textPrimary
                      : t.textMuted,
                ),
              ),
            ),
          ),
        ),
        ),
      ),
    );
  }
}
