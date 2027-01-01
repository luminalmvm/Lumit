
import 'package:flutter/gestures.dart' show PointerDeviceKind;
import '../../state/os_keys.dart';
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart'
    show kDoubleTapTimeout, kDoubleTapTouchSlop, kPrimaryButton;
import 'package:flutter/material.dart';
import 'package:flutter/semantics.dart' show SemanticsService;
import 'package:flutter/services.dart';
import 'package:provider/provider.dart';

import '../../icons/lumit_icon.dart';
import '../../icons/lumit_icons.dart';
import '../../l10n/strings.dart';
import '../../src/rust/api/project.dart' show ProjectReference;
import '../../state/app_state.dart' show LumitState;
import '../../state/staged_edit.dart';
import '../../theme/theme.dart';
import '../../theme/style_sheet.dart';
import '../pointer_hold.dart';
import '../drag_escape.dart';
import '../escape_ladder.dart';
import '../time_readout.dart' show monoSlotWidth;
import 'base.dart';
import 'caret.dart';
import 'digits.dart';
import 'menus.dart';
import 'motion.dart';
import 'popups.dart';
import 'text_field.dart' show TextFieldGestures;
import 'value_arithmetic.dart';

/// The **modifier ladder** a value scrub runs on, coarsest first — the study's
/// four rungs (`notes-editor-ux.md` §3): `Shift` ×10, nothing held ×1, `Ctrl`
/// ×0.1, `Alt` ×0.01. Ordered, because the list is both the arithmetic and the
/// chip's drawing.
const List<double> scrubLadder = [10, 1, 0.1, 0.01];

/// How much a scrub tick is worth right now, sampled inside the drag handler on
/// every update, so pressing or releasing a modifier mid-drag takes effect at
/// once. `Shift` wins, and `Ctrl+Alt` is the plain step.
double scrubFactor() => HardwareKeyboard.instance.isShiftPressed
    ? 10
    : switch ((HardwareKeyboard.instance.isAltPressed, ctrlHeld())) {
        (true, true) || (false, false) => 1,
        (true, false) => 0.01,
        (false, true) => 0.1,
      };

/// The floating **sensitivity ladder** shown while a value scrub runs: all four
/// rungs at once, the one in force boxed.
class ScrubLadder extends StatelessWidget {
  final double factor;
  final bool sharing;

  const ScrubLadder({super.key, required this.factor, this.sharing = false});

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
            if (sharing)
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: LumitIcon(LumitIcons.shareOut,
                  size: _shareMark, colour: t.textPrimary),
              ),
          ],
        ),
      ),
    );
  }
}

const double _shareMark = 13;
const Offset _shareMarkOffset = Offset(8, 8);

bool shareKeysHeld() => ctrlHeld() && HardwareKeyboard.instance.isAltPressed;

class ValueEditorFocusNode extends FocusNode {
  final VoidCallback leave;

  ValueEditorFocusNode({required this.leave, super.onKeyEvent});
}

/// A value well's height in a panel (docs/15 §12A.6). Fixed rather than grown
/// from the number inside it, so it does not drift with the face.
const double wellHeight = 20;

const double valueCellWidth = 84;
const double choiceCellWidth = 124;

class ValueCell extends StatelessWidget {
  final Widget child;

  const ValueCell({super.key, required this.child});

  @override
  Widget build(BuildContext context) => Align(
        alignment: AlignmentDirectional.centerStart,
        widthFactor: 1,
        heightFactor: 1,
        child: SizedBox(width: valueCellWidth, child: child),
      );
}

/// The number inside a well: **11px mono** (§7.1's mono row).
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

abstract final class ValueScrub {
  static Object? current;
}

/// Sees every edit the value wells under it make, and whether each was typed
/// (or reset, or pasted) or dragged. The Timeline puts one round each property
/// row, so an edit on a row with several picked keys can move them all.
class ValueEditScope extends InheritedWidget {
  static void through(BuildContext context, bool typed, VoidCallback edit) {
    final scope = context.mounted
        ? context.getInheritedWidgetOfExactType<ValueEditScope>()
        : null;
    scope == null ? edit() : scope.run(typed, edit);
  }

  final void Function(bool typed, VoidCallback edit) run;
  final bool Function()? shares;

  const ValueEditScope(
      {super.key, required this.run, this.shares, required super.child});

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

class ValueChoice {
  final num? value;
  final String? label;
  final String? disabledReason;
  final bool gap;
  final bool chosen;
  final VoidCallback? onPicked;

  const ValueChoice(num this.value,
      {this.label, this.disabledReason, this.gap = false})
      : chosen = false,
        onPicked = null;

  const ValueChoice.word(String this.label,
      {this.value, required this.chosen, required VoidCallback this.onPicked})
      : disabledReason = null,
        gap = false;
}

class _WellFocusNode extends ControlFocusNode {
  _WellFocusNode() : super(debugLabel: 'value');
}

class _WellOrder extends ReadingOrderTraversalPolicy {
  List<FocusNode> sorted(List<FocusNode> nodes, FocusNode from) =>
      sortDescendants(nodes, from).toList();
}

VoidCallback keepFocusNear(BuildContext context) {
  final at = FocusManager.instance.primaryFocus;
  final scope = at?.nearestScope;
  if (at is! ControlFocusNode || scope == null) return () {};
  var inside = false;
  at.context?.visitAncestorElements((el) => !(inside = el == context));
  if (!inside) return () {};
  final panel =
      context.getElementForInheritedWidgetOfExactType<ValueTabScope>();
  final scroll = Scrollable.maybeOf(context)?.position;
  double down(FocusNode node) => node.rect.center.dy + (scroll?.pixels ?? 0);
  final was = down(at);
  double away(FocusNode node) => (down(node) - was).abs();
  return () => WidgetsBinding.instance.addPostFrameCallback((_) {
        if (at.parent != null) return;
        final left = _WellOrder().sorted([
          for (final node in scope.traversalDescendants)
            if (node is ControlFocusNode &&
                node is! _WellFocusNode &&
                node.context?.getElementForInheritedWidgetOfExactType<
                        ValueTabScope>() ==
                    panel)
              node,
        ], scope);
        if (left.isEmpty) return;
        final nearest = left.map(away).reduce(math.min);
        const sameRow = 4;
        FocusTraversalPolicy.defaultTraversalRequestFocusCallback(
            left.firstWhere((node) => away(node) <= nearest + sameRow));
      });
}

/// The **value well** (docs/15-DESIGN.md §2.1/§3.1): drag horizontally
/// to adjust, click to type, right-click for Reset / Copy / Paste.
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

  /// Whether a positive value is shown with its `+`, for a field whose zero is
  /// a *middle* rather than a floor. Display only: what is typed, copied and
  /// pasted is the plain number.
  final bool signed;

  final bool keyed;

  /// The well's own fill, for the rare ground `surface0` cannot sit on. It is
  /// the inset every well now takes by default (§2.1), so a call site has no
  /// reason to pass anything.
  final Color? fill;

  /// Drawn **bare**: no inset, no hairline, the number alone at a bar's own
  /// 10px in `text_secondary`.
  /// A 20px well in a 22px bar would leave a pixel of ground above and below it
  /// and read as the bar's own edge.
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
    this.choices,
    this.name,
    this.read,
    this.detent,
    this.dense = false,
    this.onTyped,
  }) : assert(choices == null || name != null);

  final List<ValueChoice>? choices;
  final String? name;
  final num? Function(String text)? read;
  final double? detent;
  final bool dense;
  final ValueChanged<bool>? onTyped;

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
  Object? _scrub;
  final StagedEdit _staged = StagedEdit();

  num get _shown => widget.onChangeLive == null
      ? _lastDragValue ?? widget.value
      : widget.value;

  final DragEscape _escape = DragEscape();
  num _dragFrom = 0;
  VoidCallback? _dragWord;

  void _cancelDrag() {
    _hold.end();
    final moved = _lastDragValue != null;
    _lastDragValue = null;
    _hideLadder();
    setState(() => _dragging = false);
    final back = _dragWord ?? () => _stage(_dragFrom);
    _staged.cancel(moved && widget.onDragCancel == null
        ? () => _edit(false, back)
        : null);
    if (widget.onDragCancel case final cancel?) {
      cancel();
    } else if (widget.onChangeLive case final live? when moved) {
      _edit(false, _dragWord ?? () => live(_dragFrom));
    }
    _closeGroup();
  }

  void _stage(num value) {
    (widget.onStage ?? widget.onChangeEnd ?? widget.onChanged)(value);
    widget.onChangeLive?.call(value);
  }

  void _closeGroup() {
    if (identical(ValueScrub.current, _scrub)) ValueScrub.current = null;
    _scrub = null;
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
      widget.choices?.any((c) => c.label != null) ?? false
          ? FocusNode(onKeyEvent: _onEditorKey)
          : ValueEditorFocusNode(leave: _leave, onKeyEvent: _onEditorKey);

  /// The floating [ScrubLadder], up only while a drag runs. An overlay entry
  /// rather than a child of this field: the chip is bigger than the well, and
  /// the row it sits in would either clip it or make room for it.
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
    _sharing.value = _shares;
    return false;
  }

  final ValueNotifier<bool> _sharing = ValueNotifier<bool>(false);
  final ValueNotifier<Offset> _pointer = ValueNotifier<Offset>(Offset.zero);
  OverlayEntry? _mark;

  bool get _shares =>
      shareKeysHeld() &&
      (context
              .getInheritedWidgetOfExactType<ValueEditScope>()
              ?.shares
              ?.call() ??
          false);

  bool _hoverKey(KeyEvent event) {
    _markPointer();
    return false;
  }

  void _hovered(bool over) {
    setState(() => _hover = over);
    HardwareKeyboard.instance.removeHandler(_hoverKey);
    if (over) HardwareKeyboard.instance.addHandler(_hoverKey);
    _markPointer();
  }

  void _dropMark() {
    HardwareKeyboard.instance.removeHandler(_hoverKey);
    _mark?.remove();
    _mark = null;
  }

  void _markPointer() {
    final wanted = _hover && !_dragging && !_editing && _shares;
    if (wanted == (_mark != null)) return;
    if (!wanted) {
      _mark?.remove();
      _mark = null;
      return;
    }
    final overlay = rootOverlayOf(context);
    final box = overlay?.context.findRenderObject();
    if (overlay == null || box is! RenderBox) return;
    final t = ThemeScope.of(context).theme;
    overlay.insert(_mark = OverlayEntry(
      builder: (_) => ValueListenableBuilder<Offset>(
        valueListenable: _pointer,
        builder: (_, at, child) {
          final p = box.globalToLocal(at) + _shareMarkOffset;
          return Positioned(left: p.dx, top: p.dy, child: child!);
        },
        child: IgnorePointer(
          child: Stack(
            key: const ValueKey('share-pointer'),
            children: [
              Transform.translate(
                offset: const Offset(1, 1),
                child: LumitIcon(LumitIcons.shareOut,
                  size: _shareMark, colour: t.surface0),
              ),
              LumitIcon(LumitIcons.shareOut,
                  size: _shareMark, colour: t.textPrimary),
            ],
          ),
        ),
      ),
    ));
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
    _sharing.value = _shares;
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
            child: ListenableBuilder(
              listenable: Listenable.merge([_factor, _sharing]),
              builder: (_, __) => ScrubLadder(
                  factor: _factor.value, sharing: _sharing.value),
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
    if (_listOpen && event.logicalKey == LogicalKeyboardKey.escape) {
      return KeyEventResult.handled;
    }
    if (widget.choices != null &&
        event is KeyDownEvent &&
        (event.logicalKey == LogicalKeyboardKey.arrowDown ||
            event.logicalKey == LogicalKeyboardKey.arrowUp)) {
      _openList();
      return KeyEventResult.handled;
    }
    if (widget.choices == null &&
        _editing &&
        event is! KeyUpEvent &&
        (event.logicalKey == LogicalKeyboardKey.arrowDown ||
            event.logicalKey == LogicalKeyboardKey.arrowUp)) {
      _stepBy(event.logicalKey == LogicalKeyboardKey.arrowUp ? 1 : -1);
      return KeyEventResult.handled;
    }
    if (event is KeyUpEvent && !_dragging) _closeGroup();
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape &&
        _editing) {
      if (_typed) widget.onTyped?.call(false);
      _endEdit();
      if (_byKeys) {
        _resting = true;
        _idleFocus.requestFocus();
      }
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

  void _stepBy(int way) {
    final from = _typed ? _read(_controller.text) : widget.value;
    if (from == null) return _refuse();
    final step = HardwareKeyboard.instance.isShiftPressed
        ? 10.0
        : ctrlHeld()
            ? 0.1
            : 1.0;
    final next = (from + way * step).clamp(widget.min, widget.max);
    _typed = false;
    _group ??= Provider.of<LumitState?>(context, listen: false)?.project
      ?..beginUndoGroup();
    _edit(false, () => widget.onChanged(next));
    final text = _plain(next);
    _controller.value = TextEditingValue(
        text: text,
        selection: TextSelection(baseOffset: 0, extentOffset: text.length));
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
  bool _byKeys = false;
  bool _resting = false;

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
    if (widget.choices != null) {
      _keepWindow =
          EscapeLadder.register(EscapeRung.gesture, () => _editing && _typed);
    }
  }

  VoidCallback? _keepWindow;

  Set<VoidCallback>? _held;

  void _flushOpen() {
    if (_editing && mounted) _commitText();
  }

  @override
  void dispose() {
    // The chip lives in the Overlay rather than under this field, so a field
    // disposed mid-drag would leave it on screen over whatever came next.
    _held?.remove(_flushOpen);
    _keepWindow?.call();
    _hideLadder();
    _dropMark();
    _hold.end();
    _escape.dispose();
    _staged.cancel();
    _closeGroup();
    _refusal?.cancel();
    _factor.dispose();
    _sharing.dispose();
    _pointer.dispose();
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
  void _beginEdit({bool byKeys = false}) {
    _byKeys = byKeys;
    _resting = false;
    _held?.add(_flushOpen);
    setState(() {
      _editing = true;
      _typed = false;
      _focused = false;
      _autofocus = false;
      _seed();
    });
    _focus.requestFocus();
  }

  void _endEdit() {
    _closeGroup();
    _held?.remove(_flushOpen);
    setState(() => _editing = false);
  }

  void _seed() {
    final now = _now;
    final text =
        now != null && now.value == null ? now.label! : _plain(widget.value);
    _controller.value = TextEditingValue(
        text: text,
        selection: TextSelection(baseOffset: 0, extentOffset: text.length));
  }

  /// The face both states are set in: the resting reading and the open
  /// editor, so neither can drift from the other.
  TextStyle _valueStyle(LumitTheme t) => t.mono.copyWith(
      fontSize:
          widget.bare || widget.dense ? barValueTextSize : wellTextSize);

  TextStyle _wordStyle(LumitTheme t) => t.body.copyWith(
      fontSize: widget.dense ? barValueTextSize : null, color: t.textMuted);

  double _wellHeight(LumitTheme t) =>
      widget.dense ? t.density.inRowPicker : wellHeight;

  /// How wide the open editor draws — the full number's width plus the well's
  /// padding and its edge, and never narrower than [_minWidth].
  ///
  /// The reading is monospaced, so a character count is a width; [monoSlotWidth]
  /// is the same measurement the readouts use, and caches by face and length.
  double _restingWidth(LumitTheme t) => widget.choices != null
      ? _listedWidth(t)
      : math.max(
      monoSlotWidth(_valueStyle(t), _format(widget.value, full: true).length) +
          (widget.bare ? 0 : 12) +
          2,
      _minWidth(t));

  double _listedWidth(LumitTheme t) {
    final now = _now;
    final digits = now != null && now.value == null
        ? 0.0
        : monoSlotWidth(_valueStyle(t),
            math.max(widget.dense ? 4 : 3, _format(_shown).length));
    var word = 0.0;
    if (now != null) {
      final painter = TextPainter(
        text: TextSpan(text: now.label, style: _wordStyle(t)),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      word = painter.width.ceilToDouble() + (digits == 0 ? 0 : _wordGap);
      painter.dispose();
    }
    return 7 + word + digits + 2 + _arrowRoom;
  }

  /// The narrowest a well draws: six characters. A reading that gains a digit
  /// as it is dragged, 9.9 to 10.0, then does not push its neighbour along,
  /// and a longer number typed over a short one stays in view. A bare number
  /// keeps its own width, as a bar has no room to spare.
  double _minWidth(LumitTheme t) =>
      widget.bare ? 0 : monoSlotWidth(_valueStyle(t), 6) + 12 + 2;

  String _format(num v, {bool full = false}) {
    if (widget.reading case final reading?) {
      return widget.choices == null
          ? reading(v)
          : '${reading(v)}${widget.suffix ?? ''}';
    }
    if (v == 0 && widget.zeroLabel != null) return widget.zeroLabel!;
    var s = full ? _plain(v) : _short(v);
    // `toStringAsFixed` already carries a minus; only the plus has to be put
    // back, and only where the reading is signed.
    if (widget.signed && !s.startsWith('-')) s = '+$s';
    return widget.suffix == null ? s : '$s${widget.suffix}';
  }

  void _edit(bool typed, VoidCallback edit) =>
      ValueEditScope.through(context, typed, edit);

  num? _read(String text) {
    final raw = text.replaceAll((widget.suffix ?? '').trim(), '').trim();
    if (widget.read case final read?) return read(raw);
    return parseNumberField(
        widget.choices == null ? raw : pointForComma(raw));
  }

  ValueChoice? get _now {
    final choices = widget.choices;
    if (choices == null) return null;
    return (_lastDragValue == null
            ? choices.where((c) => c.chosen).firstOrNull
            : null) ??
        choices
            .where((c) =>
                c.onPicked == null && c.label != null && c.value == _shown)
            .firstOrNull;
  }

  bool get _inWindow => widget.onSubmitted != null;

  void _leaveListed(bool submitted) {
    _shutList?.call();
    final landed = _take();
    if (submitted && !landed && (_inWindow || _refused)) {
      _focus.requestFocus();
      return;
    }
    _endEdit();
    if (submitted) widget.onSubmitted?.call();
  }

  bool _take() {
    if (!_typed) return true;
    final text = _controller.text.trim();
    setState(() => _typed = false);
    if (text.isEmpty && _controller.text.isNotEmpty) {
      widget.onTyped?.call(false);
      _seed();
      return true;
    }
    final named = widget.choices!
        .where((c) => text.isEmpty
            ? c.onPicked != null
            : c.disabledReason == null &&
                c.label?.toLowerCase() == text.toLowerCase())
        .firstOrNull;
    if (named != null) {
      _pick(named);
      return true;
    }
    final read = text.isEmpty ? null : _read(text);
    final kept = read?.clamp(widget.min, widget.max);
    kept == null
        ? widget.onTyped?.call(false)
        : _edit(true, () => widget.onChanged(kept));
    _seed();
    if (text.isEmpty || kept != null && kept == read) return true;
    _refuse(held: kept != null);
    return false;
  }

  void _pick(ValueChoice choice) {
    _typed = false;
    _edit(true, choice.onPicked ?? () => widget.onChanged(choice.value!));
    if (_editing) _seed();
  }

  bool _listOpen = false;
  VoidCallback? _shutList;

  Future<void> _openList({bool byArrow = false}) async {
    if (_listOpen) return _shutList?.call();
    if (_typed) {
      _take();
      await WidgetsBinding.instance.endOfFrame;
      if (!mounted) return;
    }
    final box = context.findRenderObject()! as RenderBox;
    final rtl = Directionality.of(context) == TextDirection.rtl;
    setState(() => _listOpen = true);
    final picked = await showLumitPopup<ValueChoice>(
      context: context,
      position: box.localToGlobal(
          Offset(rtl ? 0 : box.size.width, box.size.height + 2)),
      hangsFromEnd: true,
      builder: (close) {
        _shutList = () => close(null);
        return TextFieldTapRegion(child: _list(box.size.width, close));
      },
    );
    _shutList = null;
    if (!mounted) return;
    setState(() => _listOpen = false);
    if (picked != null) _pick(picked);
    if (!_inWindow && !_typed && (picked != null || byArrow)) _leave();
  }

  Widget _list(double width, void Function(ValueChoice?) close) {
    final choices = widget.choices!;
    final now = _now;
    bool on(ValueChoice c) =>
        now != null ? c == now : c.onPicked == null && c.value == widget.value;
    num away(ValueChoice c) => c.onPicked != null || c.disabledReason != null
        ? double.infinity
        : (c.value! - widget.value).abs();
    var lit = choices.indexWhere(on);
    if (lit < 0) {
      lit = 0;
      for (final (i, c) in choices.indexed) {
        if (away(c) < away(choices[lit])) lit = i;
      }
    }
    return FloatSurface(
      lit: lit,
      fromField: true,
      onLit: (i) => _announce(_reading(choices[i as int])),
      tickColumn: true,
      child: Builder(builder: (context) {
        final t = ThemeScope.of(context).theme;
        final digits = _valueStyle(t);
        Widget row(int i, ValueChoice c) {
          final off = c.disabledReason;
          final line = MenuRow(
            hoverId: i,
            enabled: off == null,
            onPressed: () => close(c),
            child: Row(children: [
              MenuTick(on(c)),
              if (c.label case final label?) Text(label),
              const Spacer(),
              if (c.value case final value?) ...[
                const SizedBox(width: 14),
                Text(_format(value, full: true),
                    textDirection: TextDirection.ltr,
                    style: digits.copyWith(
                        color: off != null
                            ? t.textDisabled
                            : c.label == null
                                ? t.textPrimary
                                : t.textMuted)),
              ],
              SizedBox(width: math.max(0, _arrowRoom - t.m.pad - 8)),
            ]),
          );
          return off == null ? line : LumitTooltip(message: off, child: line);
        }

        return ConstrainedBox(
          constraints: BoxConstraints(minWidth: width - 2 * t.m.pad),
          child: IntrinsicWidth(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final (i, c) in choices.indexed) ...[
                  if (c.gap || i > 0 && choices[i - 1].onPicked != null)
                    const MenuDivider(),
                  row(i, c),
                ],
              ],
            ),
          ),
        );
      }),
    );
  }

  static const double _wordGap = 6;
  double get _arrowWidth => widget.dense ? 16 : 20;
  double get _arrowRoom => _arrowWidth + 3;

  void _pressArrow(PointerDeviceKind kind) {
    final fresh = !_editing;
    if (fresh) {
      kind == PointerDeviceKind.mouse
          ? _beginEdit()
          : FocusManager.instance.primaryFocus?.unfocus();
    }
    _openList(byArrow: fresh);
  }

  String _reading(ValueChoice c) => [
        if (c.value case final value?) _format(value, full: true),
        if (c.label case final label?) label,
      ].join(', ');

  String get _spoken {
    final now = _now;
    return now == null ? _format(_shown) : _reading(now);
  }

  void _announce(String text) => SemanticsService.sendAnnouncement(
      View.of(context), text, Directionality.of(context));

  Widget _listed(BuildContext context, Widget field) {
    final t = ThemeScope.of(context).theme;
    final m = t.m;
    final corner = Radius.circular(math.max(0, m.rSm - 1));
    final arrow = Semantics(
      container: true,
      button: true,
      label: l10n.valueListOf(widget.name!),
      expanded: _listOpen,
      onTap: () => _pressArrow(PointerDeviceKind.touch),
      child: TextFieldTapRegion(
        child: HoverMark(
          cursor: SystemMouseCursors.basic,
          builder: (context, over) {
            final lit = _listOpen ? 1.0 : over;
            return Listener(
              onPointerDown: (e) {
                if (e.kind == PointerDeviceKind.mouse &&
                    e.buttons == kPrimaryButton) {
                  _pressArrow(e.kind);
                }
              },
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                excludeFromSemantics: true,
                onTapUp: (d) {
                  if (d.kind != PointerDeviceKind.mouse) _pressArrow(d.kind);
                },
                child: Container(
                  margin: const EdgeInsets.all(1),
                  decoration: BoxDecoration(
                    color: m.inkAt(0.09 * lit),
                    borderRadius:
                        BorderRadiusDirectional.horizontal(end: corner),
                  ),
                  alignment: Alignment.center,
                  child: Caret(
                      colour: Color.lerp(t.textMuted, t.textPrimary, lit)!),
                ),
              ),
            );
          },
        ),
      ),
    );
    return Shake(
      count: _refusals,
      child: SizedBox(
        width: _restingWidth(t),
        height: _wellHeight(t),
        child: Semantics(
          container: true,
          label: widget.name,
          value: _editing ? null : _spoken,
          hint: _editing && !_typed ? _now?.label : null,
          expanded: _listOpen,
          onTap: _editing ? null : _beginEdit,
          child: Stack(
            fit: StackFit.expand,
            children: [
              _editing ? field : ExcludeSemantics(child: field),
              PositionedDirectional(
                end: 0,
                top: 0,
                bottom: 0,
                width: _arrowWidth,
                child: arrow,
              ),
            ],
          ),
        ),
      ),
    );
  }

  void _commitText({bool submitted = false}) {
    if (widget.choices != null) return _leaveListed(submitted);
    if (!submitted && !_typed) {
      _endEdit();
      return;
    }
    final raw = _controller.text.replaceAll((widget.suffix ?? '').trim(), '').trim();
    final parsed = _typed
        ? parseNumberField(raw)?.clamp(widget.min, widget.max)
        : widget.value;
    if (parsed != null) {
      final typed = _typed;
      _endEdit();
      _edit(typed, () => widget.onChanged(parsed));
      if (submitted) widget.onSubmitted?.call();
      return;
    }
    if (raw.isNotEmpty) {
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
    widget.onTyped?.call(false);
    _endEdit();
  }

  void _leave() {
    _commitText();
    _focus.unfocus();
  }

  /// What was typed could not be read: the edge takes the error colour for a
  /// moment and then lets go. No message, the same as a well has always been.
  bool _refused = false;
  bool _clamped = false;
  Timer? _refusal;

  int _refusals = 0;

  void _refuse({bool held = false}) {
    _refusal?.cancel();
    setState(() {
      _refused = !held;
      _clamped = held;
      if (!held) _refusals++;
    });
    _refusal = Timer(const Duration(milliseconds: 900), () {
      if (mounted) setState(() => _refused = _clamped = false);
    });
    if (widget.choices == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _announce(_spoken);
    });
  }

  /// The plain numeric string (no suffix) — what Copy puts on the clipboard and
  /// what Paste parses back, so a value round-trips between fields.
  String _plain(num v) {
    if (widget.decimals == 0) return v.round().toString();
    final text = fixedText(v, widget.decimals);
    return widget.choices == null
        ? text
        : text.replaceFirst(RegExp(r'\.?0+$'), '');
  }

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
    final pasted = clip == null ? null : _read(clip);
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
                  commandRow(
                      l10n.reset,
                      _atDefault
                          ? null
                          : () => _edit(
                              true,
                              () => widget.onChanged(widget.resetTo!
                                  .clamp(widget.min, widget.max))),
                      done),
                  const MenuDivider(),
                ],
                commandRow(
                    l10n.paramMenuCopyValue,
                    () => Clipboard.setData(
                        ClipboardData(text: _plain(widget.value))),
                    done),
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

  num _atDetent(double step) {
    final moved = (_dragAccum / step).truncate();
    if (moved == 0) return _dragFrom;
    final at = _dragFrom / step;
    final whole = moved > 0 ? (at + 1e-9).floor() : (at - 1e-9).ceil();
    final to = (whole + moved) * step;
    final next = math
        .max(to, moved > 0 ? step : math.min(step, _dragFrom))
        .clamp(widget.min, widget.max);
    if (next != to) _dragAccum = (next / step - whole) * step;
    return next;
  }

  void _tickDrag(num next) {
    if (_lastDragValue == null) {
      _edit(false, () => widget.onChangeStart?.call());
    }
    _lastDragValue = next;
    final live = widget.onChangeLive;
    setState(() {});
    if (live != null) _edit(false, () => live(next));
    if (widget.stageLive) {
      _staged.tick(_group, () => _edit(false, () => _stage(next)));
    }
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
      _endEdit();
      _focus.unfocus();
      if (!_atDefault) _reset();
    }
  }

  void _reset() => _edit(true,
      () => widget.onChanged(widget.resetTo!.clamp(widget.min, widget.max)));

  @override
  Widget build(BuildContext context) {
    var field = _field(context);
    if (widget.choices != null) field = _listed(context, field);
    return widget.doubleTapReset && widget.resetTo != null
        ? Listener(onPointerDown: _press, child: field)
        : field;
  }

  Widget _editor(LumitTheme t) {
    final m = t.m;
    final lists = widget.choices != null;
    return EditableText(
      key: textFieldKey,
      controller: _controller,
      focusNode: _focus,
      // Mono while focused too, and the same size as the resting
      // number, so nothing reflows on the click (§7.1).
      style: _valueStyle(t).copyWith(color: t.textPrimary),
      // The resting face is right-anchored, so the editor is too.
      textAlign: lists &&
              Directionality.of(context) == TextDirection.rtl
          ? TextAlign.left
          : TextAlign.right,
      // A number reads left to right in every language.
      textDirection: TextDirection.ltr,
      cursorColor: m.accentLine,
      backgroundCursorColor: t.surface2,
      selectionColor: t.accent.withValues(alpha: 0.5),
      selectionControls: desktopTextSelectionHandleControls,
      onChanged: (_) {
        _shutList?.call();
        widget.onTyped?.call(true);
        lists && !_typed
            ? setState(() => _typed = true)
            : _typed = true;
      },
      onSubmitted: (_) => _commitText(submitted: true),
    );
  }

  Widget _beside(Widget? word, Widget digits) => word == null
      ? digits
      : Row(children: [
          Expanded(child: word),
          const SizedBox(width: _wordGap),
          digits,
        ]);

  Widget _field(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final motion = scope.motion;
    final m = t.m;
    final lists = widget.choices != null;
    final now = _now;
    final lit = _clamped ? t.warning : null;
    final word = now?.value == null
        ? null
        : Text(now!.label!,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: _wordStyle(t));
    if (_editing) {
      // **The editor is the resting face, with a caret in it.** Same box, same
      // padding, same border, same type, same right-hand anchor, because
      // anything else moves the number under the pointer that just clicked it.
      return Shake(
        count: lists ? 0 : _refusals,
        child: SizedBox(
        width: _restingWidth(t),
        height: widget.bare ? null : _wellHeight(t),
        child: Container(
          decoration: widget.bare
              ? null
              : m.wellBox(context, const {WidgetState.focused},
                  fill: widget.fill),
          foregroundDecoration: m.wellEdge({
            _refused ? WidgetState.error : WidgetState.focused
          },
              style: widget.bare ? PartStyle.none : m.part(context, 'well'),
              lit: lit),
          // The selection gestures, so a press puts the caret down and a drag
          // highlights.
          child: MouseRegion(
            cursor: SystemMouseCursors.text,
            child: _gestures.buildGestureDetector(
            child: Padding(
              // The resting face's 6 of padding **plus its 1px edge**: a
              // `Container`'s decoration insets its child by the border it
              // draws and a `DecoratedBox` does not.
              padding: EdgeInsetsDirectional.only(
                  start: 7, end: lists ? _arrowRoom : 7),
              // **Centred down the well, exactly as the resting reading is.**
              // The well hands its child a tight height, and an `EditableText`
              // given one lays its line out at the *top* of it. The `Expanded`
              // keeps the full width, which is what the right-hand anchor needs.
              child: Center(
                child: Row(children: [
                  if (word != null && !_typed) ...[
                    Expanded(child: ExcludeSemantics(child: word)),
                    const SizedBox(width: _wordGap),
                    SizedBox(
                      width: monoSlotWidth(
                              _valueStyle(t), _controller.text.length) +
                          2,
                      child: _editor(t),
                    ),
                  ] else
                    Expanded(child: _editor(t)),
                  if (widget.suffix case final unit?
                      when _typed || now == null || now.value != null)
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
      shortcuts: {
        const SingleActivator(LogicalKeyboardKey.enter, includeRepeats: false):
            const ActivateIntent(),
        const SingleActivator(LogicalKeyboardKey.numpadEnter,
            includeRepeats: false): const ActivateIntent(),
        if (_resting)
          const SingleActivator(LogicalKeyboardKey.escape):
              const DismissIntent(),
      },
      actions: <Type, Action<Intent>>{
        ActivateIntent: CallbackAction<ActivateIntent>(onInvoke: (_) {
          _beginEdit(byKeys: true);
          return null;
        }),
        DismissIntent: CallbackAction<DismissIntent>(onInvoke: (_) {
          _idleFocus.unfocus();
          return null;
        }),
      },
      onFocusChange: (has) {
        setState(() => _focused = has);
        // **Tab arrives ready to type** (§12A.3). The only way this box
        // takes focus is keyboard traversal: a click opens the editor
        // directly.
        if (!has) _resting = false;
        if (has && !_editing && !_resting) _beginEdit(byKeys: true);
      },
      mouseCursor: SystemMouseCursors.resizeLeftRight,
      onShowHoverHighlight: _hovered,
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
          _markPointer();
          _showLadder();
          _closeGroup();
          // Null in a bare widget test, where there is no history to group.
          _group = Provider.of<LumitState?>(context, listen: false)?.project
            ?..beginUndoGroup();
          ValueScrub.current = _scrub = Object();
          _dragWord = _now?.onPicked;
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
          if (widget.detent case final detent?) {
            final next = _atDetent(detent * math.min(1, factor));
            if (next != (_lastDragValue ?? _dragFrom)) _tickDrag(next);
          } else if (_dragAccum.abs() >= widget.speed * factor) {
            // The drag runs from its own last tick, not from `widget.value`:
            // pointer events arrive faster than rebuilds, and a base read
            // from the stale prop dropped every chunk but the frame's last —
            // a fast drag lost most of its travel.
            final next = ((_lastDragValue ?? widget.value) + _dragAccum)
                .clamp(widget.min, widget.max);
            _dragAccum = 0;
            _tickDrag(next);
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
            // cancels as a drag, and then does what the click meant, which
            // is open the editor.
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
          onPointerHover: (event) {
            _pointer.value = event.position;
            _markPointer();
          },
          child: AnimatedContainer(
          duration: _dragging
              ? Duration.zero
              : (_hover || _focused ? motion.hoverIn : motion.hoverOut)
                  .duration,
          curve: motion.hoverOut.curve,
          height: widget.bare ? null : _wellHeight(t),
          constraints: BoxConstraints(minWidth: lists ? 0 : _minWidth(t)),
          padding: widget.bare
              ? const EdgeInsets.all(1)
              : EdgeInsetsDirectional.fromSTEB(
                  7, 1, lists ? _arrowRoom : 7, 1),
          decoration: widget.bare
              ? null
              : m.wellBox(context, states, fill: widget.fill, style: well),
          foregroundDecoration: widget.bare && !_refused && !_focused
              ? null
              : m.wellEdge(states, style: well, lit: lit),
          child: _beside(word, Align(
            alignment: lists
                ? AlignmentDirectional.centerEnd
                : Alignment.centerRight,
            widthFactor: 1,
            // A number too long for its box is drawn smaller, on one line.
            child: FittedBox(
              fit: BoxFit.scaleDown,
              alignment: Alignment.centerRight,
              child: now != null && now.value == null
                  ? Text(now.label!, style: _wordStyle(t))
                  : PopDigits(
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
          )),
        ),
        ),
      ),
    );
  }
}
