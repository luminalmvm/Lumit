// The shape of one section in the Effect controls panel: a heading that twirls,
// and property rows under it laid out in two columns.
//
// **In plain terms.** One list, the same list the Timeline twirls open under a
// layer: a heading bar per section, a hairline under every row, names down the
// left and their controls down the right. The columns are not divided by
// anything visible. They line up because every row starts them at the same x:
// the stopwatch, then the label, then the control.
//
// **The heading row.** The section's own enable switch where it has one, the
// twirl and the name, then whatever it has to say at the far end. What acts on
// the section comes up there under the pointer, and the rest is in its menu.
//
// **Round mode keeps its bubble**. Sharp draws the section edge to edge
// with hairlines, which is the After Effects reading; round wraps the same rows
// in the floating-card chrome, so the two shapes differ in chrome and not in
// layout.

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:uuid/uuid.dart';

import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeEffectInstance, BridgeKeyframe;
import 'package:lumit_flutter/src/rust/api/layer.dart' show LayerReference;

import '../icons/icons.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/share_marks.dart';
import '../widgets/time_readout.dart' show monoSlotWidth;
import '../widgets/controls.dart';
import '../widgets/dashed_outline.dart';
import '../widgets/row_marquee.dart';
import '../widgets/twirl_sweep.dart';
import 'fx_key_strip.dart';
import 'keyframe_controls_frb.dart' show KeyframeControlsFrb, editPickedKeys;

/// **The fixed column edges** (docs/15 §12A.3). Every row in the panel starts
/// on the same three x positions: the stopwatch, then the label, then the
/// control. A keyed row's navigator stands at the far end of the row, past the
/// control, so switching a stopwatch on moves nothing.
///
/// A glyph is 16px on its 16-unit grid (§5) and a [HouseButton] insets its child
/// by the 1px edge it always reserves, so one icon button measures 18.
const double fxStopwatchColumn = 18;

const double fxKeyColumnWidth = fxStopwatchColumn;

/// How wide a row's link mark is: a 14px glyph with 4 either side.
const double fxLinkMarkWidth = 22;

/// The label column on a row with room to spare, wide enough that the longest
/// names in the catalogue read whole. Longer ones ellipsise rather than pushing
/// the control column, which is the point of it being fixed.
const double fxLabelColumnWidth = 142;

const double fxNameColumnWidth = fxKeyColumnWidth + 4 + fxLabelColumnWidth;

/// The room the control column keeps before the label starts taking the
/// panel's extra width: a well, its unit and its reset, or on a keyed row
/// its key diamond.
const double fxControlColumnWidth = 116;

/// How wide the label column is on a row [width] wide: what is left once the
/// control column has its room, between a floor that still reads a short name
/// and a ceiling that keeps a value within reach of its name in a wide panel.
/// The ceiling leaves a choice's longer labels their room at the panel's
/// usual width.
double fxLabelWidthFor(double width) {
  if (!width.isFinite) return fxLabelColumnWidth;
  return (width - fxKeyColumnWidth - 10 - fxControlColumnWidth)
      .clamp(88.0, 170.0);
}

/// The label column of a row [width] wide. Beside a [compact] control a long
/// name widens it into the room the control leaves, and a short one keeps the
/// column's edge.
Widget _labelBox(double width, Widget name, double? compact) {
  final column = fxLabelWidthFor(width);
  final most = compact == null
      ? column
      : width - fxKeyColumnWidth - 10 - compact;
  if (most <= column) return SizedBox(width: column, child: name);
  return ConstrainedBox(
    constraints: BoxConstraints(minWidth: column, maxWidth: most),
    child: IntrinsicWidth(child: name),
  );
}

/// Says whether the pointer is over the row around it, for the marks that stay
/// quiet until then. A listenable, so a row lighting up repaints those marks and
/// nothing else on it.
class FxRowHover extends InheritedWidget {
  final ValueListenable<bool> over;
  const FxRowHover({super.key, required this.over, required super.child});

  @override
  bool updateShouldNotify(FxRowHover old) => old.over != over;
}

class FxLabelAction extends InheritedWidget {
  final Widget? action;
  final Widget? leading;
  const FxLabelAction({super.key, this.action, this.leading, required super.child});

  static Widget beside(BuildContext context, Widget name) {
    final slot = context.dependOnInheritedWidgetOfExactType<FxLabelAction>();
    if (slot?.action == null) return name;
    return Row(mainAxisSize: MainAxisSize.min, children: [
      if (slot?.leading case final leading?) leading,
      Flexible(child: FxLabelAction(child: name)),
      slot!.action!,
    ]);
  }

  @override
  bool updateShouldNotify(FxLabelAction old) => action != old.action || leading != old.leading;
}

class FxRowHoverRegion extends StatefulWidget {
  final Widget child;
  const FxRowHoverRegion({super.key, required this.child});

  @override
  State<FxRowHoverRegion> createState() => _FxRowHoverRegionState();
}

class _FxRowHoverRegionState extends State<FxRowHoverRegion> {
  final ValueNotifier<bool> _over = ValueNotifier(false);

  @override
  void dispose() {
    _over.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MouseRegion(
        onEnter: (_) => _over.value = true,
        onExit: (_) => _over.value = false,
        child: FxRowHover(over: _over, child: widget.child),
      );
}

/// A mark that rests at [rest] and comes up at once when the pointer is on its
/// row, or the keyboard is on the mark. It stays in place and answers the
/// pointer at rest, so nothing moves as it comes and goes.
class FxQuiet extends StatefulWidget {
  final Widget child;
  final double rest;
  const FxQuiet({super.key, required this.child, this.rest = 0});

  @override
  State<FxQuiet> createState() => _FxQuietState();
}

class _FxQuietState extends State<FxQuiet> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final over = context.dependOnInheritedWidgetOfExactType<FxRowHover>()?.over;
    if (over == null) return widget.child;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onFocusChange: (on) => setState(() => _focused = on),
      child: ValueListenableBuilder<bool>(
        valueListenable: over,
        child: widget.child,
        builder: (context, lit, child) =>
            Opacity(opacity: lit || _focused ? 1 : widget.rest, child: child),
      ),
    );
  }
}

/// The width the **Timeline's** fold-out leaves for a stopwatch on a row that
/// has none. Its lanes are not the Effect controls panel's columns — they
/// answer to the render-switch column group — so it keeps the single narrow
/// gutter it always had.
const double fxKeyframeGutter = 18;

/// How tall one property row's content is — **every** row in the Effect
/// controls panel, whatever control it carries.
///
/// One fixed height, so a stack of parameters never steps in and out.
///
/// It is the *content* box, which is why it is a function of the density
/// rather than one of its values: what §12A.6's table states is the height a
/// row **occupies**, and the section spends [_fxRowChrome] of that on its own
/// 2 px above, 2 px below and the hairline under the row. So the content box
/// is whatever is left — 22 of 27 under Regular, 21 of 26 under Compact.
///
/// Controls taller than this than sit inside it rather than pushing it out —
/// their padding is squeezed by the constraint, never their text.
///
/// Not shared with the Timeline: its lanes have their own heights, and its
/// fold-out rows take the other branch of these row widgets entirely.
double fxRowHeight(LumitTheme t) => t.density.propertyRow - _fxRowChrome;

/// What a row spends on itself before its content gets any: 2 above, 2 below,
/// and the 1 px hairline beneath it. Declared once so the two numbers in
/// §12A.6's table and the box inside them cannot drift apart.
const double _fxRowChrome = 5;

/// A section heading's height (docs/15 §12A.6): **24**, fixed, so a
/// stack of effects steps at one pitch whatever each heading carries. Its
/// padding comes out of that, leaving 20 for the switch, the twirl, the kicker
/// and the heading's own actions.
const double fxHeadingHeight = 24;

/// The effect enable switch's **hit target** on a heading (owner, desk test).
///
/// [HouseCheckbox] draws a 9px mark inside a 14px box, which is the right
/// size for a settings page and too small to aim at in a stack of effect
/// headings — the one control in the panel a person reaches for over and over,
/// and the one they were missing. The mark keeps its language; the *target*
/// grows to fill the stopwatch column and the whole height of the heading, so
/// anywhere in that little block switches the effect off.
const double fxEnableHitWidth = fxStopwatchColumn;
const double fxEnableHitHeight = fxHeadingHeight - 4;

/// What a click-then-drag across the enable switches is setting them **to**
/// (item 6.2). Carried as a drag payload rather than in a shared variable so
/// the switches the pointer passes over are found the way every other
/// cross-widget gesture in the application finds its target: a [Draggable] on
/// the switch the drag starts from, a [DragTarget] on each of the others.
///
/// Its own type, so the heading's own `Draggable<int>` reorder — which this
/// gesture sits inside — cannot see it and does not budge.
@immutable
class FxEnablePaint {
  /// The state the FIRST switch took, which every switch the pointer meets
  /// takes too. Not a flip: a run of mixed switches comes out even, and
  /// dragging back over one already set does nothing.
  final bool to;
  const FxEnablePaint(this.to);
}

/// **The enable switch's face**, on its own: the checkbox at
/// [fxEnableMarkScale] and nothing around it.
///
/// Shared because a second surface wears the same control. A node card in the
/// Graph panel carries an enable tick left of its name, and it is *this* tick —
/// the same mark at the same size, answering the same bypass — rather than a
/// lookalike drawn again on a canvas. The hit target and the paint-drag differ
/// between the two (a stack of headings has neighbours to paint; a canvas of
/// boxes does not), so only the face is shared.
Widget fxEnableMark({
  Key? key,
  required bool on,
  required ValueChanged<bool> onChanged,
}) =>
    HouseCheckbox(key: key, value: on, onChanged: onChanged);

/// One effect's enable switch, with the drag that paints its neighbours
/// (item 6.2, owner's desk test for the hit area).
///
/// The mark keeps its language at [fxEnableMarkScale]; the target is the
/// whole stopwatch column for the whole height of the heading. A click toggles
/// this one; a drag off it sets every switch it crosses to whatever this one
/// just became.
Widget fxEnableSwitch({
  required String id,
  required bool on,
  required ValueChanged<bool> onChanged,
}) =>
    DragTarget<FxEnablePaint>(
      // Answered on the way in and only on the way in, which is once per
      // switch the pointer crosses. False either way: nothing is being
      // dropped here — the crossing IS the act — and a target that accepted
      // would draw itself as a landing place.
      onWillAcceptWithDetails: (details) {
        if (details.data.to != on) onChanged(details.data.to);
        return false;
      },
      builder: (context, _, __) => Draggable<FxEnablePaint>(
        data: FxEnablePaint(!on),
        // Nothing rides under the pointer: this drag paints switches, it does
        // not carry anything to a destination.
        feedback: const SizedBox.shrink(),
        onDragStarted: () => onChanged(!on),
        child: GestureDetector(
          key: ValueKey<String>('fx-enabled-hit-$id'),
          behavior: HitTestBehavior.opaque,
          onTap: () => onChanged(!on),
          child: SizedBox(
            width: fxEnableHitWidth,
            height: fxEnableHitHeight,
            child: Center(
              child: fxEnableMark(
                key: ValueKey<String>('fx-enabled-$id'),
                on: on,
                onChanged: onChanged,
              ),
            ),
          ),
        ),
      ),
    );

/// How thick the line is that says where a dragged effect will land. Two
/// pixels, in the accent — the same weight and colour every other drop in the
/// application draws its feedback in (the Timeline's and the Project panel's
/// outlines), so a drop indicator is recognisably one.
const double fxDropLineWidth = 2;

typedef EffectDrag = ({String layer, String effect});

void fxMoveEffect(LayerReference layer, List<BridgeEffectInstance> stack,
    String from, String onto, bool after) {
  final it = stack.indexWhere((e) => '${e.id()}' == from);
  final at = stack.indexWhere((e) => '${e.id()}' == onto);
  if (it < 0 || at < 0) return;
  final slot = at + (after ? 1 : 0);
  final to = slot > it ? slot - 1 : slot;
  if (to == it) return;
  try {
    layer.reorderEffect(effect: stack[it], newIndex: to);
  } catch (_) {}
}

class FxDropZone<T extends Object> extends StatefulWidget {
  final bool Function(T data) accepts;
  final void Function(T data, bool after) onDropped;
  final Widget child;

  const FxDropZone({
    super.key,
    required this.accepts,
    required this.onDropped,
    required this.child,
  });

  @override
  State<FxDropZone<T>> createState() => _FxDropZoneState<T>();
}

class _FxDropZoneState<T extends Object> extends State<FxDropZone<T>> {
  bool? _after;

  void _aim(bool? after) {
    if (after != _after && mounted) setState(() => _after = after);
  }

  bool _below(Offset at) {
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.hasSize) return false;
    return box.globalToLocal(at).dy > box.size.height / 2;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DragTarget<T>(
      onWillAcceptWithDetails: (d) => widget.accepts(d.data),
      onMove: (d) => _aim(_below(d.offset)),
      onLeave: (_) => _aim(null),
      onAcceptWithDetails: (d) {
        final after = _below(d.offset);
        _aim(null);
        widget.onDropped(d.data, after);
      },
      builder: (context, over, _) => Stack(
        fit: StackFit.passthrough,
        children: [
          widget.child,
          if (over.isNotEmpty && _after != null)
            Positioned(
              key: const ValueKey('fx-drop-line'),
              left: 0,
              right: 0,
              top: _after! ? null : 0,
              bottom: _after! ? 0 : null,
              height: fxDropLineWidth,
              child: IgnorePointer(child: ColoredBox(color: t.m.drop)),
            ),
        ],
      ),
    );
  }
}

/// What every surface that lights an effect draws its pick from: the layer the
/// picked effects are on, and the instances themselves in stack order.
///
/// Published as one value, the way the Timeline publishes its row selection,
/// because the layer is half the answer — an instance id on its own says
/// nothing about whose stack it sits in.
@immutable
class FxSelection {
  const FxSelection({this.layer, this.effects = const []});

  /// The layer the picked effects are on, as its id in string form — what a
  /// row is keyed by on both sides of the Timeline's table.
  final String? layer;

  final List<UuidValue> effects;

  bool holds(String layer, UuidValue effect) =>
      this.layer == layer && effects.contains(effect);
}

/// Which effect a section is, against the selection it should follow — what a
/// heading needs to light itself.
///
/// The selection travels as a listenable rather than as a flag handed down the
/// build, because a flag can only be changed by rebuilding the card that hands
/// it down: picking an effect redrew the whole card, every parameter row in it
/// and every button on them to recolour one word. Null on the sections that
/// are not one of several (Source, Transform) and on the ones that take no
/// part in the selection (a layer style, a group's header effect).
@immutable
abstract interface class SectionPick {
  Listenable get selection;
  bool get picked;
}

class PropertyPick implements SectionPick {
  const PropertyPick(this.selection, this.path) : exact = null;
  const PropertyPick.rows(this.selection, List<String> paths) : exact = paths, path = '';
  final List<String>? exact;

  @override
  final ValueListenable<List<String>> selection;
  final String path;

  @override
  bool get picked => exact?.any(selection.value.contains) ??
      selection.value.any((p) => p == path || p.startsWith('$path/'));

  Widget controls(BuildContext context, ValueChanged<List<String>> onPick,
      Widget child) {
    final t = ThemeScope.of(context).theme;
    return _FxPickedFill(
      pick: this,
      box: (lit) => propertyRowSurface(t,
          selected: lit,
          onPress: () => onPick(exact ?? [path]),
          child: child),
    );
  }
}

Widget propertyRowSurface(LumitTheme t,
    {required bool selected,
    required Widget child,
    VoidCallback? onPress,
    bool contains = false,
    Color? background,
    double leftInset = 0}) {
  final surface = Container(
    margin: EdgeInsets.only(left: leftInset),
    decoration: BoxDecoration(
      color: selected ? t.m.fill : contains ? t.m.wash : background,
      borderRadius: t.tokens.roomed ? BorderRadius.circular(t.m.rSm) : null,
    ),
    child: child,
  );
  if (onPress == null) return surface;
  return Listener(
    behavior: HitTestBehavior.opaque,
    onPointerDown: (event) {
      if (event.buttons == 1) onPress();
    },
    child: GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: () {},
      child: surface,
    ),
  );
}

class FxPick implements SectionPick {
  const FxPick({
    required this.selection,
    required this.layer,
    required this.effect,
  });

  @override
  final ValueListenable<FxSelection> selection;

  final String layer;
  final UuidValue effect;

  @override
  bool get picked => selection.value.holds(layer, effect);
}

class ReadOnlyRows extends InheritedWidget {
  const ReadOnlyRows({super.key, required this.locked, required super.child});

  final bool locked;

  static bool of(BuildContext context) =>
      context
          .dependOnInheritedWidgetOfExactType<ReadOnlyRows>()
          ?.locked ??
      false;

  @override
  bool updateShouldNotify(ReadOnlyRows old) => locked != old.locked;
}

Widget readOnlyRow(Widget child) => AbsorbPointer(
      child: ExcludeFocus(
        child: Opacity(
          opacity: 0.5,
          child: ReadOnlyRows(locked: false, child: child),
        ),
      ),
    );

abstract interface class FoldsItsOwnRows {}

Widget lockedRow(bool locked, Widget row) {
  final inner = row is SharedRow ? row.child : row;
  return locked && inner is! FoldsItsOwnRows ? readOnlyRow(row) : row;
}

class FxSection extends StatelessWidget {
  final Widget? leading;
  final String title;
  final bool open;
  final VoidCallback onToggle;

  /// What stands in the value column at all times, aligned with the controls
  /// below: a solved camera's link badge, a plug-in's own page.
  final List<Widget> actions;

  /// Hard right, in the place [hoverActions] come up: what the section has to
  /// say while the pointer is elsewhere, an effect's cost in the last frame.
  final Widget? status;

  /// What acts on the section, hard right, up while the pointer is on the
  /// heading: Reset, the close mark. Each is in the heading's menu as well.
  final List<Widget> hoverActions;

  /// A right-click on the heading, with the pointer's global position — where
  /// the actions that are not worth a permanent button live (an effect's
  /// reordering). Null leaves the secondary click unclaimed.
  final void Function(Offset at)? onContextMenu;

  /// A click on the heading's name **picks this section** — an effect
  /// is a thing that can be selected, copied and cut, and the click that says
  /// which one is the one on its name. Null (Source, Transform: sections that
  /// are not one of several) leaves the name doing what the twirl does, which
  /// is what the whole heading did before.
  final VoidCallback? onSelect;

  /// Drawn picked: the heading takes the selection fill, as a Timeline row
  /// does, so one effect chosen in either place reads the same in both.
  ///
  /// The selection is followed here rather than read off a flag, so a pick
  /// recolours the heading and rebuilds nothing above it.
  final SectionPick? pick;

  /// The colours of the other people in a shared project who have this
  /// section picked, or a row inside it in hand. The heading carries a bar
  /// of them. Empty whenever nobody has. A section that names its own rows
  /// passes it. One that gives a [scope] has it worked out.
  final List<int> theirs;

  /// What this section's rows are called in a shared project, for a section
  /// whose rows have no names of their own: each is `scope/#n`, by its place
  /// in [rows]. Where the Timeline has a group for the same rows this is its
  /// path, so someone working in that group there marks this heading. Null
  /// for a section that names each row itself, or takes no part.
  final String? scope;

  /// The twirl mark's own key — it is the only thing that folds a selectable
  /// section, so it is worth being able to point at.
  final Key? twirlKey;

  /// Which thing in its list this section is, when the heading may be
  /// **dragged** to another place in it (docs/07 §6's drag-to-reorder) — an
  /// effect's own id. Null — Source, Transform, anything that does not sit in
  /// a reorderable stack — leaves the heading undraggable and accepting
  /// nothing.
  ///
  /// The thing rather than its position, because a card outlives the
  /// positions around it: removing an effect above this one moves it down the
  /// stack without the heading being rebuilt.
  final String? dragKey;

  /// A heading dropped on this card: the [dragKey] it came from, and whether
  /// it lands after this one. Called only when [dragKey] is set and the two
  /// differ.
  final void Function(String from, bool after)? onDropped;

  final List<Widget> rows;

  /// While true the heading's name is an inline editor instead of a label —
  /// how an effect is renamed (`Enter` on the selected effect).
  /// Sections that cannot be renamed (Source, Transform) never set it.
  final bool renaming;

  /// The rename's commit: the typed name, empty to clear back to the
  /// effect's own label. Called on Enter and on clicking away, the same
  /// contract every inline rename in the application has.
  final ValueChanged<String>? onRenamed;

  final VoidCallback? onRenameCancelled;

  /// False while the effect is **bypassed**. The heading takes a dashed
  /// outline and the rows below dim with it, still readable and still live,
  /// so what it was set to can be read and changed. Sections that cannot be
  /// switched off leave it true.
  final bool enabled;

  /// Every key under this heading, for the keyframe strip's summary lane on
  /// the heading while the section is shut. Empty on a section with none, or
  /// one that does not say.
  final List<BridgeKeyframe> summaryKeys;

  final bool inList;
  final bool sliver;
  final Widget? headline;

  const FxSection({
    super.key,
    required this.title,
    required this.open,
    required this.onToggle,
    required this.rows,
    this.leading,
    this.actions = const [],
    this.status,
    this.hoverActions = const [],
    this.onContextMenu,
    this.onSelect,
    this.pick,
    this.theirs = const [],
    this.scope,
    this.twirlKey,
    this.dragKey,
    this.onDropped,
    this.renaming = false,
    this.onRenamed,
    this.onRenameCancelled,
    this.enabled = true,
    this.summaryKeys = const [],
    this.inList = false,
    this.sliver = false,
    this.headline,
  }) : assert(!sliver || dragKey == null);

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final locked = ReadOnlyRows.of(context);
    final inset = t.m.rowInset;
    final heading = Padding(
      padding: EdgeInsets.fromLTRB(inset, inset, inset, 0),
      child: enabled
          ? _draggableHeading(t, locked)
          : DashedOutline(child: _draggableHeading(t, locked)),
    );
    // Asked for only by a section whose rows go by their place in it, so
    // every other section builds without looking.
    final share = scope == null ? null : ShareRows.maybeOf(context);
    final named = share != null && share.active ? share : null;
    final holders = named == null ? theirs : named.under(scope!);
    final head = holders.isEmpty
        ? heading
        : DecoratedBox(
            position: DecorationPosition.foreground,
            decoration: TheirBar(
              [for (final c in holders) t.personColour(c)],
              tint: 0.12,
            ),
            child: heading,
          );
    Widget line(int i) {
      final child = named == null ? rows[i] : named.row('$scope/#$i', rows[i]);
      return Padding(
        padding: const EdgeInsets.fromLTRB(10, 2, 10, 3),
        child: Opacity(
            opacity: enabled ? 1 : 0.5, child: lockedRow(locked, child)),
      );
    }
    if (sliver) {
      return SliverList.builder(
        itemCount: rows.length + 1,
        itemBuilder: (_, i) =>
            i == 0 ? head : OpenReveal(open: open, child: line(i - 1)),
      );
    }
    final card = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        head,
        OpenReveal(
          open: open,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: List.generate(rows.length, line),
          ),
        ),
      ],
    );
    final key = dragKey;
    final dropped = onDropped;
    if (key == null || dropped == null || locked) return card;
    return FxDropZone<String>(
      accepts: (from) => from != key,
      onDropped: dropped,
      child: card,
    );
  }

  /// The heading, wrapped in the drag that reorders the stack when this
  /// section has a place in one. Dragging the *name* is how a stack is
  /// reordered everywhere else in the application (layers in the Timeline,
  /// items in the Project panel), so an effect stack reorders the same way.
  Widget _draggableHeading(LumitTheme t, bool locked) {
    final key = dragKey;
    if (key == null || onDropped == null || locked) return _heading(t, locked);
    return Draggable<String>(
      data: key,
      dragAnchorStrategy: pointerDragAnchorStrategy,
      // The pointer carries the effect's name and nothing else: a
      // full-width card under the cursor hides the stack it is being
      // placed into.
      feedback: fxDragChip(t, title),
      childWhenDragging: Opacity(opacity: 0.4, child: _heading(t, locked)),
      child: _heading(t, locked),
    );
  }

  Widget _heading(LumitTheme t, bool locked) {
    final hoverActions = locked ? const <Widget>[] : this.hoverActions;
    // Built once, above the fill and passed through it: recolouring a heading
    // that has just been picked must not rebuild what is inside it.
    final names = Row(
      children: [
        // Enable switch, twirl, name: what the effect *is doing* before what
        // the heading does to the list under it. The switch sits centred in
        // the stopwatch column so the two glyphs share an axis down the panel.
        if (leading case final widget?) ...[
          SizedBox(
            width: fxStopwatchColumn,
            child: Center(child: locked ? readOnlyRow(widget) : widget),
          ),
          const SizedBox(width: 4),
        ],
        if (!inList)
        TwirlSweep(
          open: open,
          onToggle: onToggle,
          child: GestureDetector(
          key: twirlKey,
          behavior: HitTestBehavior.opaque,
          onTap: onToggle,
          child: HoverMark(
            onPressed: onToggle,
            ringInside: true,
            builder: (context, lit) => Padding(
              // Room to aim at, now that it is the only way in.
              padding: const EdgeInsets.symmetric(horizontal: 2),
              child: TwirlTurn(
                open: open,
                child: lumitIcon(
                  open ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                  size: iconSize,
                  color: open
                      ? t.textPrimary
                      : Color.lerp(t.textMuted, t.textPrimary, lit)!,
                ),
              ),
            ),
          ),
        )),
        const SizedBox(width: 2),
        Expanded(
          // **The section's name is a kicker** (§7.1): every container label
          // is, and a properties section header is one. The capitals are the
          // style rather than the string, so a renamed effect keeps what was
          // typed.
          child: renaming && onRenamed != null
              ? FxRenameField(
                  initial: title,
                  onDone: onRenamed!,
                  onCancel: onRenameCancelled ?? () {},
                )
              : Text(t.kickerCase(title),
                  style: enabled ? t.kickerOn : t.kicker,
                  overflow: TextOverflow.ellipsis),
        ),
      ],
    );
    final end = status != null || hoverActions.isNotEmpty
        ? _FxHeadingEnd(status: status, actions: hoverActions)
        : null;
    final content = Row(
      children: [
        if (headline case final headline?)
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) => _withHeadline(context, t, box.maxWidth,
                  names, locked ? readOnlyRow(headline) : headline, end),
            ),
          )
        else if (actions.isEmpty)
          Expanded(child: names)
        else
          // The actions start where the rows' controls do, at every width.
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) => Row(children: [
                SizedBox(
                    width: fxKeyColumnWidth + 4 + fxLabelWidthFor(box.maxWidth),
                    child: names),
                // The 6 a row leaves between its name and its control.
                const SizedBox(width: 6),
                Expanded(
                    child: locked
                        ? readOnlyRow(Row(children: actions))
                        : Row(children: actions)),
              ]),
            ),
          ),
        // The status and the actions share one place, and swap at once: the
        // name keeps its room, and nothing beside them moves.
        if (headline == null && end != null) end,
        // The keyframe strip's column, kept on the heading too so the close
        // mark stands clear of it. Shut, it carries the section's keys.
        Builder(
          builder: (context) {
            final strip = FxKeyStripScope.widthOf(context);
            if (strip <= 0) return const SizedBox.shrink();
            return SizedBox(
              width: strip,
              height: fxHeadingHeight - 4,
              child: open ? null : FxKeySummaryLane(keys: summaryKeys),
            );
          },
        ),
      ],
    );
    final picked = pick;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      // **The name picks the effect; only the twirl folds it**. A
      // click that both picked and collapsed took the parameters away at the
      // moment you said which effect you meant, which is the opposite of what
      // selecting one is for. A section that cannot be picked (Source,
      // Transform) twirls on its name as it always did.
      onTap: onSelect ?? onToggle,
      onSecondaryTapUp: onContextMenu == null
          ? null
          : (details) => onContextMenu!(details.globalPosition),
      // The heading lifts a step under the pointer: it is the thing to press
      // to pick the effect, and looked like a title.
      child: FxRowHoverRegion(
        child: HoverMark(
          builder: (context, hover) => picked == null
              ? _headingBox(t, false, content, hover)
              : _FxPickedFill(
                  pick: picked,
                  box: (lit) => _headingBox(t, lit, content, hover),
                ),
        ),
      ),
    );
  }

  Widget _withHeadline(BuildContext context, LumitTheme t, double width,
      Widget names, Widget headline, Widget? end) {
    final column = fxKeyColumnWidth + 4 + fxLabelWidthFor(width);
    final well =
        monoSlotWidth(t.mono.copyWith(fontSize: wellTextSize), 6) + 14;
    final spare = math.min(width - column - 6 - well - 6, 96.0);
    final words = TextPainter(
      text: TextSpan(text: t.kickerCase(title), style: t.kickerOn),
      textDirection: Directionality.of(context),
      textScaler: MediaQuery.textScalerOf(context),
      maxLines: 1,
    )..layout();
    final name = (leading == null ? 0 : fxStopwatchColumn + 4) +
        iconSize +
        6 +
        words.width;
    words.dispose();
    final held = spare >= 2 * 18;
    return Row(children: [
      if (held && name <= column) ...[
        SizedBox(width: column, child: names),
        const SizedBox(width: 6),
        Expanded(
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: Opacity(opacity: enabled ? 1 : 0.5, child: headline),
          ),
        ),
        const SizedBox(width: 6),
      ] else
        Expanded(child: names),
      if (end != null) held ? SizedBox(width: spare, child: end) : end,
    ]);
  }

  Widget _headingBox(LumitTheme t, bool lit, Widget content, double hover) =>
      Builder(
        builder: (context) => Container(
          height: fxHeadingHeight,
          decoration: t.m.sectionBox(context,
              picked: lit, quiet: !enabled, lit: hover),
          foregroundDecoration: t.m.sectionRule(),
          padding: EdgeInsets.fromLTRB(
              10 - t.m.rowInset, 2, 10 - t.m.rowInset, 2),
          child: content,
        ),
      );
}

class _FxHeadingEnd extends StatefulWidget {
  final Widget? status;
  final List<Widget> actions;
  const _FxHeadingEnd({required this.status, required this.actions});

  @override
  State<_FxHeadingEnd> createState() => _FxHeadingEndState();
}

class _FxHeadingEndState extends State<_FxHeadingEnd> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) => Focus(
        canRequestFocus: false,
        skipTraversal: true,
        onFocusChange: (on) => setState(() => _focused = on),
        child: Stack(
          alignment: AlignmentDirectional.centerEnd,
          children: [
            if (widget.actions.isNotEmpty)
              FxQuiet(
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: widget.actions,
                ),
              ),
            if (widget.status case final status?)
              _FxRestOnly(hidden: _focused, child: status),
          ],
        ),
      );
}

class _FxRestOnly extends StatelessWidget {
  final bool hidden;
  final Widget child;
  const _FxRestOnly({required this.hidden, required this.child});

  @override
  Widget build(BuildContext context) {
    final over = context.dependOnInheritedWidgetOfExactType<FxRowHover>()?.over;
    final reading = IgnorePointer(child: child);
    if (over == null) return reading;
    return ValueListenableBuilder<bool>(
      valueListenable: over,
      child: reading,
      builder: (context, lit, child) =>
          Opacity(opacity: lit || hidden ? 0 : 1, child: child),
    );
  }
}

/// The heading's fill, and the only thing a pick redraws.
class _FxPickedFill extends StatefulWidget {
  const _FxPickedFill({required this.pick, required this.box});

  final SectionPick pick;

  final Widget Function(bool lit) box;

  @override
  State<_FxPickedFill> createState() => _FxPickedFillState();
}

class _FxPickedFillState extends State<_FxPickedFill> {
  late bool _lit = widget.pick.picked;

  @override
  void initState() {
    super.initState();
    widget.pick.selection.addListener(_follow);
  }

  @override
  void didUpdateWidget(covariant _FxPickedFill old) {
    super.didUpdateWidget(old);
    if (old.pick.selection != widget.pick.selection) {
      old.pick.selection.removeListener(_follow);
      widget.pick.selection.addListener(_follow);
    }
    // The section at this place in the stack may be a different effect now —
    // an undo, a reorder, a delete — so the answer is taken afresh while the
    // panel is rebuilding anyway.
    _lit = widget.pick.picked;
  }

  @override
  void dispose() {
    widget.pick.selection.removeListener(_follow);
    super.dispose();
  }

  void _follow() {
    final next = widget.pick.picked;
    if (next == _lit) return;
    setState(() => _lit = next);
  }

  @override
  Widget build(BuildContext context) => widget.box(_lit);
}

/// The heading's inline rename editor: opens with the current name
/// selected — a name is retyped far more often than amended — commits on
/// Enter or on clicking away, like every inline rename, and throws the
/// edit away on Escape.
class FxRenameField extends StatefulWidget {
  final String initial;
  final ValueChanged<String> onDone;
  final VoidCallback onCancel;

  /// How wide the field is; the name column's width when not given.
  final double? width;
  const FxRenameField(
      {super.key,
      required this.initial,
      required this.onDone,
      required this.onCancel,
      this.width});

  @override
  State<FxRenameField> createState() => _FxRenameFieldState();
}

class _FxRenameFieldState extends State<FxRenameField> {
  late final TextEditingController _controller = TextEditingController(
    text: widget.initial,
  )..selection = TextSelection(
      baseOffset: 0,
      extentOffset: widget.initial.length,
    );

  /// Its own focus, asked for once it is on screen. `autofocus` alone is not
  /// enough: it does nothing while another panel (the Node graph, say) holds
  /// the focus, and the typing then went there.
  final FocusNode _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !_focus.hasFocus) _focus.requestFocus();
    });
  }

  @override
  void dispose() {
    _controller.dispose();
    _focus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => HouseTextField(
        key: const ValueKey('fx-rename-field'),
        controller: _controller,
        focusNode: _focus,
        width: widget.width ?? fxNameColumnWidth - 40,
        autofocus: true,
        submitOnLostFocus: true,
        onSubmitted: (text) => text == widget.initial
            ? widget.onCancel()
            : widget.onDone(text),
        onCancelled: widget.onCancel,
      );
}

/// One property row on the panel's fixed columns: the stopwatch, the [name],
/// and the [control], each starting at the same x on every row.
///
/// [keyframeControls] sits in a slot of [fxKeyColumnWidth] whose space is
/// reserved even when there are none, so a row that cannot animate lines up
/// with one that can. A keyed row's navigator takes the far end of the row, past
/// the control, so nothing on it moves when its stopwatch is switched on.
///
/// [name] is a widget rather than a string because a name is not only text: it
/// is the row's handle for the graph editor (docs/07 §4.3) — tappable, tinted to
/// its curve's colour while selected, and carrying a dot per axis on a
/// multi-axis property. The row that owns the property builds it once and hands
/// the same widget to whichever layout it draws, so the two cannot drift.
///
/// [grows] lets the row be taller than one line, for a control that drops
/// part of itself onto a second line when the panel is narrow.
///
/// [lane] is the row's lane in the keyframe strip ([FxKeyLane]), drawn in the
/// column every row reserves at its right edge while the strip is shown. A
/// row with nothing to key leaves the column empty, so the rows above and
/// below still line up on it.
///
/// [rowEnd] stands where a navigator would, on a row with none.
///
/// [compactControl] is how wide a small control is, a checkbox, on a row
/// whose label may then take what the control column has spare.
///
/// [controlNeeds] is how wide the control has to stay for its number to read
/// whole. The marks past it give way first: the link mark, then the key
/// steps either side of the diamond, then the diamond.
Color fxNameRest(BuildContext context, LumitTheme t, {bool quiet = false}) =>
    quiet || FxKeyStripScope.quietNames(context) ? t.textMuted : t.body.color!;

Widget fxTwoColumnRow({
  required BuildContext context,
  required Widget name,
  Widget? keyframeControls,
  required Widget control,
  bool grows = false,
  Widget? lane,
  Widget? rowEnd,
  Widget? trailing,
  double? compactControl,
  double? controlNeeds,
}) {
  final t = ThemeScope.of(context).theme;
  final height = fxRowHeight(t);
  final strip = FxKeyStripScope.widthOf(context);
  if (name is Text &&
      name.style?.color == t.body.color &&
      fxNameRest(context, t) != t.body.color) {
    final words = name;
    name = HoverMark(
      builder: (context, lit) => Text(words.data ?? '',
          style: words.style!
              .copyWith(color: Color.lerp(t.textMuted, t.textPrimary, lit)),
          maxLines: words.maxLines,
          overflow: words.overflow),
    );
  }
  final under = FxKeyStripScope.stackedLane(context, lane);
  // A value edit on a row with keys picked in the strip moves them all.
  final picks = FxKeyStripScope.maybeOf(context);
  if (lane is FxKeyLane && picks != null && picks.width > 0) {
    final around = context.getInheritedWidgetOfExactType<ValueEditScope>();
    control = ValueEditScope(
      shares: around?.shares,
      run: (typed, edit) {
        void keys() => editPickedKeys(picks.pickedOn(lane.rowKey), typed, edit);
        around == null ? keys() : around.run(typed, keys);
      },
      child: control,
    );
  }
  final keys = keyframeControls;
  final keyed = keys is KeyframeControlsFrb && keys.animated ? keys : null;
  final row = ConstrainedBox(
    constraints: grows
        ? BoxConstraints(minHeight: height)
        : BoxConstraints.tightFor(height: height),
    child: Row(
      children: [
        Expanded(
          child: LayoutBuilder(builder: (context, constraints) {
            final spare = controlNeeds == null
                ? double.infinity
                : constraints.maxWidth -
                    fxKeyColumnWidth -
                    10 -
                    fxLabelWidthFor(constraints.maxWidth) -
                    controlNeeds;
            final steps = keyed == null ? 0.0 : 3 * fxStopwatchColumn;
            final mark =
                spare >= steps + fxLinkMarkWidth ? trailing : null;
            final end = keyed == null
                ? rowEnd
                : spare >= steps
                    ? keyed.navigator()
                    : spare >= fxStopwatchColumn
                        ? keyed.navigator(steps: false)
                        : null;
            return Row(
              children: [
                SizedBox(
                  width: fxKeyColumnWidth,
                  child: keyframeControls == null
                      ? null
                      : Align(
                          alignment: AlignmentDirectional.centerStart,
                          child: keyframeControls),
                ),
                const SizedBox(width: 4),
                RowGround(child: _labelBox(constraints.maxWidth,
                    FxLabelAction.beside(context, name), compactControl)),
                // A long name ends short of its value rather than against it.
                Expanded(
                  child: Padding(
                    padding: const EdgeInsetsDirectional.only(start: 6),
                    child: Align(
                        alignment: AlignmentDirectional.centerStart,
                        child: control),
                  ),
                ),
                if (end != null) end,
                // The row's last thing, after the key navigator: the link
                // mark, laid out always and shown on hover.
                if (mark != null) mark,
              ],
            );
          }),
        ),
        if (strip > 0) SizedBox(width: strip, height: height, child: lane),
      ],
    ),
  );
  final hovered = FxRowHoverRegion(child: row);
  if (under == null) return hovered;
  return Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [hovered, under],
  );
}

/// A parameter group's own twirl inside a section (P4): the sub-heading
/// an effect tucks its advanced controls behind — Bokeh's Depth map, Shake's
/// Per-axis wobble, Matte key's Screen matte.
///
/// **Why it is a row and not a nested section.** The panel is one list
/// (docs/07 §6), and a group is a fold *within* a section, not a section of its
/// own: it keeps the same hairline, the same name column and the same padding
/// as the rows around it, and differs only by a twirl and a heavier label. A
/// nested [FxSection] would bring its own heading bar and — in round mode — its
/// own card, which would read as an effect inside an effect.
///
/// Its twirl sits in the stopwatch column and its label starts at the label
/// column's x, so the fold reads as belonging to the rows beneath it and the
/// panel keeps one straight label edge from top to bottom. The label is
/// a kicker, as every container label is (§7.1).
///
/// [summary] is what a shut fold says about the rows inside it, drawn muted
/// in the value column. Without one the label has the whole row to itself.
Widget fxGroupHeaderRow(
  BuildContext context, {
  required String label,
  required bool open,
  required VoidCallback onToggle,
  String? summary,
  Key? key,
  void Function(Offset at)? onContextMenu,
}) {
  final t = ThemeScope.of(context).theme;
  return GestureDetector(
    key: key,
    behavior: HitTestBehavior.opaque,
    onTap: onToggle,
    onSecondaryTapUp:
        onContextMenu == null ? null : (d) => onContextMenu(d.globalPosition),
    child: HoverMark(onPressed: onToggle, builder: (context, lit) {
      final ink = open
          ? t.textPrimary
          : Color.lerp(t.textMuted, t.textPrimary, lit)!;
      // Written as the Timeline writes the same heading: a property's name,
      // never a container label in capitals.
      final name = Text(
        t.propertyCase(label),
        style: t.body.copyWith(
            color: open
                ? t.textPrimary
                : Color.lerp(t.body.color, t.textPrimary, lit)),
        overflow: TextOverflow.ellipsis,
      );
      // The keyframe strip's column is kept clear here too, so the rows
      // under this fold line up with the ones above it.
      final strip = FxKeyStripScope.widthOf(context);
      return Container(
        height: fxRowHeight(t),
        margin: EdgeInsetsDirectional.only(end: strip),
        child: LayoutBuilder(
          builder: (context, constraints) => Row(
            children: [
              SizedBox(
                width: fxKeyColumnWidth,
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: Padding(
                    padding: const EdgeInsetsDirectional.only(start: 1),
                    child: TwirlSweep(
                      open: open,
                      onToggle: onToggle,
                      child: TwirlTurn(
                      open: open,
                      child: lumitIcon(
                        open ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                        size: iconSize,
                        color: ink,
                      ),
                    )),
                  ),
                ),
              ),
              const SizedBox(width: 4),
              if (summary == null)
                Expanded(child: name)
              else ...[
                SizedBox(
                    width: fxLabelWidthFor(constraints.maxWidth),
                    child: name),
                const SizedBox(width: 6),
                Expanded(
                  child: Text(
                    summary,
                    style: t.small.copyWith(color: t.textMuted),
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ],
            ],
          ),
        ),
      );
    }),
  );
}

/// A section heading's text action — Reset. Sits in the value column, so it
/// reads as an action *on* the values rather than on the panel.
Widget fxTextAction(
  BuildContext context, {
  required String label,
  required String tip,
  required String keyName,
  required VoidCallback? onPressed,
}) {
  final t = ThemeScope.of(context).theme;
  return LumitTooltip(
    message: tip,
    child: HouseButton(
      key: ValueKey<String>(keyName),
      frameless: true,
      small: true,
      padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
      onPressed: onPressed,
      // A little word beside a value is plain mono, not body text (§7.1).
      child:
          Text(t.propertyCase(label),
              style: t.mono.copyWith(fontSize: 10, color: t.textMuted)),
    ),
  );
}

Widget fxDragChip(LumitTheme t, String title) => Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(
        color: t.m.raised,
        borderRadius: BorderRadius.circular(t.m.rSm),
        boxShadow: t.m.popShadow,
      ),
      child: Text(title, style: t.small),
    );

class AxisLinkButton extends StatelessWidget {
  final bool linked;
  final VoidCallback onToggle;

  const AxisLinkButton({super.key, required this.linked, required this.onToggle});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: linked ? l10n.tipUnlinkPair : l10n.tipLinkPair,
      child: HoverMark(
        swells: true,
        builder: (context, lit) => GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onToggle,
          child: SizedBox.square(
            dimension: 18,
            child: Center(
              child: ToggleGlyph(LumitIcons.link,
                  on: linked,
                  size: iconSize,
                  colour: linked
                      ? t.textPrimary
                      : Color.lerp(t.textMuted, t.textPrimary, lit)),
            ),
          ),
        ),
      ),
    );
  }
}
