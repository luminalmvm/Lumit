import 'animation_lanes.dart';
// The stopwatch and keyframe navigator, shared by the Transform rows and the
// effect parameter rows.
//
// One widget rather than two because the two rows differ only in *where* the
// value lives — a transform property or an effect parameter — and not at all in
// what keying it means. Each caller hands over the scalar and a way to write a
// new one; everything else is the same on both sides, which is what stops the
// two drifting into slightly different ideas of what the diamond does.
//
// **What the controls do** (docs/07 §5, matching After Effects):
//
// - **Stopwatch** turns animation on and off. Turning it on plants one key at
//   the playhead holding the value that is already there, so nothing moves.
//   Turning it off keeps the value the curve reads *at the playhead* rather than
//   snapping to the first key.
//   It is `animated` amber while the property is keyed and muted otherwise
//   (docs/15 §3.1), and square under Sharp (§12A.3).
// - **Previous key / next key** jump to the neighbouring keys, moving the
//   playhead.
// - **Add key** adds a key at the playhead, or removes the one already there.
//   Amber when the playhead sits on a key, muted when it does not — the set has
//   one weight and no filled variants (§5), so the state is said in colour.
//
// All four are drawn from Lumit's own icon set; the arrowheads used to
// be bare Unicode characters, which §5 forbids outright.
//
// Every one of these is a single write of the whole animation, so each is one
// undo step — the reason the frb API takes a whole `BridgeScalar` rather than
// v0's granular add/remove/shift ops, where a key drag that moved time *and*
// value cost two.

import 'dart:async';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart' show iconSize;
import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/group_clock.dart' show ClockedComp;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'fx_section.dart' show FxLabelAction, FxQuiet, FxRowHover, fxStopwatchColumn;
import 'graph_maths.dart' show rationalSeconds, keyframeAmong, keysWithKeyOnCurve;

/// The zone value [editPickedKeys] sets: the picked keys' indices, and
/// whether the number was typed.
const _picked = #pickedKeys;

/// Run [edit] as an edit of the [picked] keys on its row, when the playhead
/// sits on one of them. A drag moves each of them by as much as the value
/// moved, and a typed number sets each of them to it. Fewer than two picked,
/// or the playhead anywhere else, is the ordinary edit.
void editPickedKeys(Set<int> picked, bool typed, VoidCallback edit) =>
    picked.length < 2
        ? edit()
        : runZoned(edit, zoneValues: {_picked: (keys: picked, typed: typed)});

class RowPlayhead extends InheritedWidget {
  final ValueNotifier<int> frame;
  const RowPlayhead({super.key, required this.frame, required super.child});

  @override
  bool updateShouldNotify(RowPlayhead old) => false;
}

ValueNotifier<int> rowPlayhead(BuildContext context) =>
    context.getInheritedWidgetOfExactType<RowPlayhead>()?.frame ??
    Provider.of<LumitUiState>(context, listen: false).playheadFrame;

int _firstFrom(
    CompositionReference comp, List<BridgeKeyframe> keys, int frame) {
  if (keys.isEmpty) return 0;
  final at = rationalSeconds(timeOfFrame(comp, frame));
  var low = 0;
  var high = keys.length;
  while (low < high) {
    final mid = (low + high) >> 1;
    if (rationalSeconds(keys[mid].time) < at) {
      low = mid + 1;
    } else {
      high = mid;
    }
  }
  return low;
}

List<int> keysOnFrame(
    CompositionReference comp, List<BridgeKeyframe> keys, int frame) {
  if (comp is ClockedComp) {
    return [
      for (final (i, k) in keys.indexed)
        if (comp.frameAtTime(time: k.time) == frame) i,
    ];
  }
  final end = _firstFrom(comp, keys, frame + 1);
  return [for (var i = _firstFrom(comp, keys, frame); i < end; i++) i];
}

/// The scalar with `value` written at `frame`: the key already there is
/// updated, or a new linear key is inserted in order. This is what typing or
/// dragging an *animated* value in the outline means (docs/07 §4.3) — on a
/// keyframe it edits that keyframe; between keyframes it plants one, exactly
/// as After Effects does. A static scalar just becomes the new value.
///
/// Inside [editPickedKeys], with the playhead on a picked key, it edits the
/// picked keys instead. Their times and their easing stay as they are.
BridgeScalar scalarWithValueAt(
  BridgeScalar scalar,
  double value,
  CompositionReference comp,
  int frame,
) {
  if (scalar is BridgeScalar_Layered) return scalar.replaceBase(scalarWithValueAt(scalar.field0,value,comp,frame));
  // Under an expression the value goes into the keys, and the expression stays.
  if (scalar case BridgeScalar_Expression(:final field2?) when field2.isNotEmpty) {
    final under =
        scalarWithValueAt(BridgeScalar.keyframed(field2), value, comp, frame);
    return withKeys(
        scalar, under is BridgeScalar_Keyframed ? under.field0 : const [], value);
  }
  if (scalar is BridgeScalar_Expression) return scalar;
  if (scalar is! BridgeScalar_Keyframed) return BridgeScalar.static_(value);
  final keys = scalar.field0;
  final on = keysOnFrame(comp, keys, frame);
  if (Zone.current[_picked] case (keys: Set<int> picked, typed: bool typed)) {
    final here = on.firstOrNull;
    if (here != null && picked.contains(here)) {
      final by = value - keys[here].value;
      return BridgeScalar.keyframed([
        for (var i = 0; i < keys.length; i++)
          if (picked.contains(i))
            BridgeKeyframe(
              time: keys[i].time,
              value: typed ? value : keys[i].value + by,
              interpIn: keys[i].interpIn,
              interpOut: keys[i].interpOut,
            )
          else
            keys[i],
      ]);
    }
  }
  final next = [...keys];
  for (final i in on) {
    next[i] = BridgeKeyframe(
      time: keys[i].time,
      value: value,
      interpIn: keys[i].interpIn,
      interpOut: keys[i].interpOut,
    );
  }
  if (on.isEmpty) {
    next
      ..add(keyframeAmong(keys, comp.timeOfFrame(frame: frame), value))
      ..sort((a, b) =>
          rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
  }
  return BridgeScalar.keyframed(next);
}

/// The scalar with **every** value multiplied by `k`, curve shape held.
///
/// This is what scaling a chained pair's other half means: each key
/// keeps its time and its interpolation, and the whole curve is the same shape
/// drawn against a stretched value axis. A bezier side's `speed` is in value
/// units per second, so it goes with the values; influences and times are the
/// other axis and are left alone. An Auto side's remembered ease is not
/// evaluated, and an expression computes its own number — both are untouched.
///
/// The same arithmetic as `scale_property` in `crates/lumit-core/src/fx/
/// builtins.rs`, which is how an earlier migration rescaled a keyed property.
BridgeScalar scaledScalar(BridgeScalar scalar, double k) => switch (scalar) {
      BridgeScalar_Layered(:final field0,:final field1) => BridgeScalar.layered(
        scaledScalar(field0,k), [for(final lane in field1)
          lane.blend==BridgeLaneBlend.multiply ? lane : lane.change(value:scaledScalar(lane.value,k))]),
      BridgeScalar_Static(:final field0) => BridgeScalar.static_(field0 * k),
      BridgeScalar_Keyframed(:final field0) => BridgeScalar.keyframed([
          for (final key in field0)
            BridgeKeyframe(
              time: key.time,
              value: key.value * k,
              interpIn: _scaledSide(key.interpIn, k),
              interpOut: _scaledSide(key.interpOut, k),
            ),
        ]),
      BridgeScalar_Expression() => scalar,
    };

BridgeSideInterp _scaledSide(BridgeSideInterp side, double k) => switch (side) {
      BridgeSideInterp_Bezier(:final field0) => BridgeSideInterp.bezier(
          BridgeBezierSide(
              speed: field0.speed * k, influence: field0.influence)),
      _ => side,
    };

Widget keyMark(LumitTheme t, {required bool on}) => Builder(builder: (context) {
      final over =
          context.dependOnInheritedWidgetOfExactType<FxRowHover>()?.over;
      Widget mark(bool lit) => ToggleGlyph(LumitIcons.stopwatch,
          on: on,
          size: iconSize,
          colour: on
              ? t.animated
              : lit
                  ? t.textSecondary
                  : t.textDisabled);
      if (over == null) return mark(false);
      return ValueListenableBuilder<bool>(
        valueListenable: over,
        builder: (context, lit, _) => mark(lit),
      );
    });

Widget propertyLabel(LumitTheme t, String? group, Widget name) => Flexible(
  child: Builder(builder: (context) => FxLabelAction.beside(context,
    group == null ? name : LayoutBuilder(
    builder: (context, box) {
      if (box.maxWidth < 60) return name;
      return Row(mainAxisSize: MainAxisSize.min, children: [
        ConstrainedBox(
          constraints: BoxConstraints(maxWidth: box.maxWidth * 0.6),
          child: name,
        ),
        Text(' · ', style: t.small.copyWith(color: t.textDisabled)),
        Flexible(child: Text(group, style: t.small.copyWith(color: t.textMuted),
            overflow: TextOverflow.ellipsis)),
      ]);
    },
  ))),
);

/// A value field for a scalar that is **keyframed**: it shows the value under
/// the playhead and an edit writes the key sitting there (docs/07 §4.3).
///
/// The drag is staged in Dart and committed exactly once, on release — which
/// is the whole point of it existing. [DragValueField] falls back to
/// `onChanged` for every tick when no `onChangeLive` is given, so a keyframed
/// drag was writing one op per pixel: the undo stack filled with a step per
/// tick and a single undo moved the value back by one hair instead of undoing
/// the gesture. A drag that plants a *new* key was worse — it planted one per
/// tick.
class KeyedValueField extends StatefulWidget {
  final Key fieldKey;

  final double value;
  final double min;
  final double max;
  final double speed;
  final int decimals;
  final String? suffix;

  final String Function(num value)? reading;

  final double? resetTo;

  /// The finished edit: a released drag, or a typed value. Called once.
  final ValueChanged<double> onCommit;

  /// Each tick of a drag, if the caller wants to show it. A keyed drag stages
  /// in Dart and commits once, which left the picture standing still
  /// until the release — the same complaint the graph editor's drags drew, for
  /// the same reason. Optional: a caller with nothing to preview passes
  /// nothing and behaves exactly as before.
  final ValueChanged<double>? onLive;
  final VoidCallback? onCancel;

  /// The gesture beginning, before any value has moved. A caller that keys on
  /// drag-start uses it: the property is animated, the playhead is
  /// between keys, and the drag is about to edit *something* — so a key holding
  /// the value already there is planted, and nothing moves until the pointer
  /// does. Returns whether it planted one.
  final bool Function()? onStart;

  final VoidCallback? onEnd;

  final ValueChanged<double>? onStage;

  const KeyedValueField({
    super.key,
    required this.fieldKey,
    required this.value,
    required this.onCommit,
    this.onLive,
    this.onCancel,
    this.onStart,
    this.onEnd,
    this.onStage,
    this.min = -1000000,
    this.max = 1000000,
    this.speed = 1,
    this.decimals = 2,
    this.suffix,
    this.reading,
    this.resetTo,
  });

  @override
  State<KeyedValueField> createState() => _KeyedValueFieldState();
}

class _KeyedValueFieldState extends State<KeyedValueField> {
  double? _staged;

  /// Whether this drag planted the key it is editing. That makes it the
  /// ordinary edit throughout, as the plant has shifted the picked keys along.
  bool _planted = false;

  void _ordinary(VoidCallback edit) =>
      _planted ? runZoned(edit, zoneValues: {_picked: null}) : edit();

  void _commit(num value) {
    setState(() => _staged = null);
    widget.onEnd?.call();
    try {
      _ordinary(() => widget.onCommit(value.toDouble()));
    } finally {
      _planted = false;
    }
  }

  @override
  Widget build(BuildContext context) => DragValueField(
        key: widget.fieldKey,
        value: _staged ?? widget.value,
        keyed: true,
        min: widget.min,
        max: widget.max,
        speed: widget.speed,
        decimals: widget.decimals,
        suffix: widget.suffix,
        reading: widget.reading,
        resetTo: widget.resetTo,
        // Typed, reset and pasted values are already one-shot edits.
        onChanged: _commit,
        onChangeStart: () {
          setState(() => _staged = widget.value);
          _planted = widget.onStart?.call() ?? false;
        },
        onChangeLive: (v) {
          setState(() => _staged = v.toDouble());
          _ordinary(() => widget.onLive?.call(v.toDouble()));
        },
        onChangeEnd: _commit,
        onStage: (v) =>
            _ordinary(() => (widget.onStage ?? widget.onCommit)(v.toDouble())),
        onDragCancel: () {
          setState(() => _staged = null);
          (widget.onCancel ?? widget.onEnd)?.call();
          if (_planted) {
            Provider.of<LumitState>(context, listen: false)
                .project
                ?.abandonUndoGroup();
            Provider.of<LumitUiState>(context, listen: false).model.refresh();
          }
          _planted = false;
          widget.onCancel?.call();
        },
      );
}

/// A [KeyedValueField] for one scalar that follows the playhead for itself.
///
/// The Timeline does not rebuild when the playhead moves, so a row that reads
/// the frame it was built with shows the wrong value and writes its edit onto
/// the key it last stood on.
class PlayheadKeyedField extends StatelessWidget {
  final Key fieldKey;
  final BridgeScalar scalar;
  final CompositionReference comp;
  final double min;
  final double max;
  final int decimals;
  final String? suffix;
  final double? resetTo;
  final double scale;

  final ValueChanged<BridgeScalar> onWrite;
  final ValueListenable<int>? playheadOverride;
  final ValueChanged<double>? onLive;
  final VoidCallback? onEnd;

  const PlayheadKeyedField({
    super.key,
    required this.fieldKey,
    required this.scalar,
    required this.comp,
    required this.min,
    required this.max,
    required this.onWrite,
    this.playheadOverride,
    this.onLive,
    this.onEnd,
    this.decimals = 1,
    this.suffix,
    this.resetTo,
    this.scale = 1,
  });

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
        valueListenable: playheadOverride ??
            Provider.of<LumitUiState>(context, listen: false).playheadFrame,
        builder: (context, frame, _) => KeyedValueField(
          fieldKey: fieldKey,
          value: sampledScalar(scalar, timeOfFrame(comp, frame)) * scale,
          min: min,
          max: max,
          decimals: decimals,
          suffix: suffix,
          resetTo: resetTo,
          onLive: switch (onLive) {
            final live? => (v) => live(v / scale),
            null => null,
          },
          onEnd: onEnd,
          onCommit: (v) =>
              onWrite(scalarWithValueAt(scalar, v / scale, comp, frame)),
        ),
      );
}

abstract interface class RowKeys {
  bool get animated;
  bool hasKeyAt(int frame);
  void toggleKeyAt(int frame);
  void toggleAnimatedAt(int frame);

  Widget? get trailingNavigator;
}

class KeyframeControlsFrb extends StatelessWidget implements RowKeys {
  /// The animations this control covers — one for a single value, several for a
  /// row that spans axes (Position's x and y).
  ///
  /// A multi-axis row keys its axes *together*: they are separate properties in
  /// the model, which is what makes a per-axis curve possible, but one stopwatch
  /// covering them has to act on all of them or it is lying about what it
  /// controls.
  final List<BridgeScalar> scalars;

  /// Commit a new animation for each — in ONE undo step. A caller spanning
  /// several properties must batch them; two ops for one click is what the
  /// whole-value shape exists to avoid.
  final ValueChanged<List<BridgeScalar>> onWrite;

  final CompositionReference comp;

  final ValueChanged<int> onSeek;
  final ValueListenable<int>? playheadOverride;

  final String rowKey;

  /// Lay the controls out on the Effect controls panel's **fixed columns**:
  /// the stopwatch alone in a column of [fxStopwatchColumn], with the row asking
  /// for its navigator separately ([navigator]), so that switching the stopwatch
  /// on moves nothing.
  ///
  /// The Timeline's fold-out passes false, the default: its lanes answer to the
  /// render-switch column group, and it draws the two side by side.
  final bool fixedColumns;

  final bool navigatorOnly;

  /// The Timeline's fold: the stopwatch alone, and the navigator from
  /// [trailingNavigator] at the end of the name, so a keyed row's name starts
  /// where every other row's does.
  final bool navigatorApart;

  /// What the row shows at a time, when that is not each axis read off its own
  /// curve: an Orientation's angles turn as one. Null for no answer.
  final List<double>? Function(BridgeRational time)? valuesAt;

  final bool blended;

  /// The navigator's steps either side of the diamond. A row short of room
  /// keeps the diamond alone.
  final bool steps;

  /// Alt+click on the stopwatch: open this row's expression, as Add expression
  /// or Edit expression in its menu does. Null where the row cannot hold one,
  /// and the click is then an ordinary one.
  final VoidCallback? onExpression;

  const KeyframeControlsFrb({
    super.key,
    required this.scalars,
    required this.onWrite,
    required this.comp,
    required this.onSeek,
    this.playheadOverride,
    required this.rowKey,
    this.fixedColumns = false,
    this.navigatorOnly = false,
    this.navigatorApart = false,
    this.valuesAt,
    this.blended = false,
    this.steps = true,
    this.onExpression,
  });

  KeyframeControlsFrb navigator({bool fold = false, bool steps = true}) =>
      KeyframeControlsFrb(
        scalars: scalars,
        onWrite: onWrite,
        comp: comp,
        onSeek: onSeek,
        playheadOverride: playheadOverride,
        rowKey: rowKey,
        fixedColumns: !fold,
        navigatorOnly: true,
        valuesAt: valuesAt,
        blended: blended,
        steps: steps,
      );

  @override
  Widget? get trailingNavigator => _animated ? navigator(fold: true) : null;

  @override
  bool get animated => _animated;

  /// Whether a key sits exactly on `frame`.
  ///
  /// Compared by *frame*, not by rational equality: a key placed at frame 24
  /// and the playhead at frame 24 are the same key to the user even if some
  /// other route stored an unreduced time.
  @override
  bool hasKeyAt(int frame) =>
      scalars.any((s) => keysOnFrame(comp, _keysOf(s), frame).isNotEmpty);

  @override
  void toggleKeyAt(int frame) => _toggleKeyHere(frame);

  @override
  void toggleAnimatedAt(int frame) => _toggleAnimated(frame);

  List<double> valuesAtFrame(int frame) => _valuesNow(frame);

  void writeValuesAt(List<double> values, int frame) => onWrite([
        for (final (i, scalar) in scalars.indexed)
          scalarWithValueAt(scalar, values[i], comp, frame),
      ]);

  List<BridgeKeyframe> _keysOf(BridgeScalar scalar) => switch (scalar) {
        BridgeScalar_Layered(:final field0) => _keysOf(field0),
        BridgeScalar_Keyframed(:final field0) => field0,
        BridgeScalar_Static() => const [],
        // Keys kept under an expression are the row's keys too.
        BridgeScalar_Expression(:final field2) => field2 ?? const [],
      };

  /// True when *any* axis is animated. A row half-animated by the graph editor
  /// still shows its stopwatch lit, because turning it off is then the useful
  /// action.
  bool get _animated => scalars.any((s) => _keysOf(s).isNotEmpty);

  /// What each axis reads at `frame` — what a new key on it takes, so adding
  /// one never moves anything.
  List<double> _valuesNow(int frame) {
    final time = timeOfFrame(comp, frame);
    return valuesAt?.call(time) ??
        [
          for (final s in scalars)
            // Under an expression a key holds what the keys say, not what the
            // expression makes of them.
            switch (s.baseCurve) {
              BridgeScalar_Expression(:final field2?) when field2.isNotEmpty =>
                sampledScalar(BridgeScalar.keyframed(field2), time),
              _ => sampledScalar(s.baseCurve, time),
            }
        ];
  }

  @override
  Widget build(BuildContext context) {
    // The live playhead, not the one captured when the panel last drew: the
    // diamond fills exactly while the playhead sits on a key, and hollows the
    // moment it scrubs away (docs/07 §4.3).
    final playhead = playheadOverride ??
        Provider.of<LumitUiState>(context, listen: false).playheadFrame;
    // **A still row does not listen.** With no keys there is no diamond to
    // fill, no neighbour to step to and no curve to sample, so every frame
    // draws the same controls — and a row that rebuilt them anyway was the bulk
    // of what a scrub cost in Effect controls. The handlers below still read
    // the *live* playhead, because pressing the stopwatch keys where the
    // playhead is now, not where it was when this row last drew.
    return !_animated
        ? _build(context, playhead.value, playhead)
        : ValueListenableBuilder<int>(
            valueListenable: playhead,
            builder: (context, frame, _) => _build(context, frame, playhead),
          );
  }

  Widget _build(
      BuildContext context, int frame, ValueListenable<int> playhead) {
    final t = ThemeScope.of(context).theme;
    late final onKey = hasKeyAt(frame);
    late final previous = _neighbour(frame, before: true);
    late final next = _neighbour(frame, before: false);

    final stopwatch = LumitTooltip(
      message: _animated ? l10n.tipStopAnimating : l10n.tipAnimate,
      child: _button(
        keyName: 'kf-stopwatch-$rowKey',
        child: keyMark(t, on: _animated),
        onPressed: () {
          if (onExpression != null && HardwareKeyboard.instance.isAltPressed) {
            onExpression!();
            return;
          }
          _toggleAnimated(playhead.value);
        },
      ),
    );

    late final navigator = <Widget>[
      LumitTooltip(
        message: l10n.keyPreviousKeyframe,
        child: _button(
          keyName: 'kf-prev-$rowKey',
          enabled: previous != null,
          child: LumitIcon(LumitIcons.previousKey,
              size: iconSize,
              colour: previous == null ? t.textDisabled : t.textMuted),
          onPressed: () => _seekTo(previous),
        ),
      ),
      LumitTooltip(
        message: onKey ? l10n.tipRemoveKeyframe : l10n.tipAddKeyframe,
        child: _button(
          keyName: 'kf-toggle-$rowKey',
          child: ToggleGlyph(LumitIcons.addKey,
              on: onKey,
              size: iconSize,
              colour: onKey ? t.animated : t.textMuted),
          onPressed: () => _toggleKeyHere(playhead.value),
        ),
      ),
      LumitTooltip(
        message: l10n.keyNextKeyframe,
        child: _button(
          keyName: 'kf-next-$rowKey',
          enabled: next != null,
          child: LumitIcon(LumitIcons.nextKey,
              size: iconSize,
              colour: next == null ? t.textDisabled : t.textMuted),
          onPressed: () => _seekTo(next),
        ),
      ),
    ];

    if (navigatorOnly) {
      if (!steps) return navigator[1];
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          FxQuiet(child: navigator[0]),
          navigator[1],
          FxQuiet(child: navigator[2]),
        ],
      );
    }

    if (!fixedColumns) {
      return Row(
        mainAxisSize: MainAxisSize.min,
        children: [stopwatch, if (_animated && !navigatorApart) ...navigator],
      );
    }

    return SizedBox(
      width: fxStopwatchColumn,
      child: stopwatch,
    );
  }

  Widget _button({
    required String keyName,
    required Widget child,
    required VoidCallback onPressed,
    bool enabled = true,
  }) =>
      HouseButton(
        key: ValueKey<String>(keyName),
        frameless: true,
        small: true,
        // No vertical padding: the icon is 16 px and an Effect controls row
        // gives its controls 18 (`fxRowHeight`), which the border then fills.
        // Padding on top of that spilled the icon out of the row.
        //
        // Horizontally the two layouts differ. On the fixed columns it is
        // nothing at all: the button's own always-reserved 1px edge already
        // brings a 16px glyph to the 18px those columns are measured in, and
        // any more would burst them. The Timeline's fold-out is not measured in
        // those columns, so it keeps the 3px it always had — losing it shrank
        // its buttons and made them harder to hit.
        padding: EdgeInsets.symmetric(horizontal: fixedColumns ? 0 : 3),
        onPressed: enabled ? onPressed : null,
        child: child,
      );

  /// Animation on: one key at the playhead holding what is already there.
  /// Animation off: the value the curve reads at the playhead, so turning it off
  /// leaves the picture where it is rather than jumping to the first key.
  void _toggleAnimated(int frame) {
    final values = _valuesNow(frame);
    if (_animated) {
      onWrite([
        for (final (i, s) in scalars.indexed) withKeys(s, const [], values[i])
      ]);
      return;
    }
    onWrite([
      for (final (i, s) in scalars.indexed)
        withKeys(s, [_newKeyAt(const [], frame, values[i])], values[i])
    ]);
  }

  /// Add a key at the playhead, or remove the one there.
  ///
  /// Removing the last key does not leave an empty curve — an animation with no
  /// keys is not a curve anything can evaluate — so it falls back to a static
  /// value holding what that key held.
  void _toggleKeyHere(int frame) {
    final removing = hasKeyAt(frame);
    final values = _valuesNow(frame);
    final next = <BridgeScalar>[];

    for (var axis = 0; axis < scalars.length; axis++) {
      final keys = _keysOf(scalars[axis]);
      if (removing) {
        final here = keysOnFrame(comp, keys, frame);
        final rest = [
          for (final (i, k) in keys.indexed)
            if (!here.contains(i)) k,
        ];
        // A curve with no keys is not something the engine can evaluate, so the
        // last one removed leaves a static value holding what it held.
        next.add(withKeys(scalars[axis], rest, values[axis]));
        continue;
      }
      // A key on a curve cuts the span in two and leaves the curve as it was
      // (the value is what the curve reads here). Keys must stay strictly
      // ascending in time — the engine enforces it on the way in.
      var added = keys.isEmpty
          ? [_newKeyAt(keys, frame, values[axis])]
          : keysWithKeyOnCurve(keys, comp.timeOfFrame(frame: frame));
      if (blended && valuesAt != null) {
        final here = keysOnFrame(comp, added, frame);
        added = [
          for (final (i, k) in added.indexed)
            here.contains(i)
                ? BridgeKeyframe(
                    time: k.time,
                    value: values[axis],
                    interpIn: k.interpIn,
                    interpOut: k.interpOut)
                : k,
        ];
      }
      next.add(withKeys(scalars[axis], added, values[axis]));
    }
    onWrite(next);
  }

  /// A key planted here takes after the keys it lands between (M19), so a
  /// stopwatch pressed inside a held run does not quietly turn it linear.
  BridgeKeyframe _newKeyAt(List<BridgeKeyframe> keys, int frame, double value) =>
      keyframeAmong(keys, comp.timeOfFrame(frame: frame), value);

  int Function()? _neighbour(int frame, {required bool before}) =>
      _nearestKey(comp, [for (final s in scalars) _keysOf(s)], frame,
          before: before);

  void _seekTo(int Function()? frame) {
    if (frame != null) onSeek(frame());
  }
}

int Function()? _nearestKey(
    CompositionReference comp, List<List<BridgeKeyframe>> axes, int frame,
    {required bool before}) {
  if (comp is ClockedComp) {
    int? best;
    for (final key in axes.expand((keys) => keys)) {
      for (final at in comp.framesShowing(key.time, besides: frame)) {
        if (before ? at >= frame : at <= frame) continue;
        if (best == null || (before ? at > best : at < best)) best = at;
      }
    }
    final found = best;
    return found == null ? null : () => found;
  }
  BridgeRational? best;
  for (final keys in axes) {
    final i = before
        ? _firstFrom(comp, keys, frame) - 1
        : _firstFrom(comp, keys, frame + 1);
    if (i < 0 || i >= keys.length) continue;
    final time = keys[i].time;
    final to = rationalSeconds(time);
    if (best == null ||
        (before ? to > rationalSeconds(best) : to < rationalSeconds(best))) {
      best = time;
    }
  }
  final found = best;
  return found == null ? null : () => frameAtTime(comp, found);
}

/// The stopwatch and ◄ ◆ ► for a mask's **shape**.
///
/// The same controls as [KeyframeControlsFrb] and deliberately in the same
/// file, so the two cannot drift into different ideas of what a diamond does.
/// What differs is only what a key *holds*: a whole path rather than a number,
/// which is why this one writes through the engine's own path-key ops instead
/// of sending an animation. There is no value to plot, so the lane shows
/// diamonds and no curve, and the row has no field.
class PathKeyframesFrb extends StatelessWidget implements RowKeys {
  final List<BridgeKeyframe> keys;

  final void Function(BridgeRational time) onToggleKey;

  final void Function(BridgeRational time) onClear;

  final String rowKey;

  final CompositionReference comp;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final bool navigatorApart;
  final bool navigatorOnly;
  final ValueListenable<int>? playheadOverride;

  const PathKeyframesFrb({
    super.key,
    required this.keys,
    required this.onToggleKey,
    required this.onClear,
    required this.rowKey,
    required this.comp,
    required this.onSeek,
    required this.onChanged,
    this.navigatorApart = false,
    this.navigatorOnly = false,
    this.playheadOverride,
  });

  @override
  Widget? get trailingNavigator => !_animated
      ? null
      : PathKeyframesFrb(
          keys: keys,
          onToggleKey: onToggleKey,
          onClear: onClear,
          rowKey: rowKey,
          comp: comp,
          onSeek: onSeek,
          onChanged: onChanged,
          playheadOverride: playheadOverride,
          navigatorOnly: true,
        );

  bool get _animated => keys.isNotEmpty;

  @override
  bool get animated => _animated;

  @override
  bool hasKeyAt(int frame) => keysOnFrame(comp, keys, frame).isNotEmpty;

  @override
  void toggleKeyAt(int frame) => _toggleKeyHere(frame);

  @override
  void toggleAnimatedAt(int frame) => _toggleAnimated(frame);

  int Function()? _neighbour(int frame, {required bool before}) =>
      _nearestKey(comp, [keys], frame, before: before);

  void _toggleKeyHere(int frame) {
    try {
      onToggleKey(comp.timeOfFrame(frame: frame));
      onChanged();
    } catch (_) {
      // The mask or the item went away between the draw and the click.
    }
  }

  /// On: one key at the playhead holding the shape already showing, so nothing
  /// moves. Off: the shape the playhead is over is kept as the static path.
  void _toggleAnimated(int frame) {
    try {
      final time = comp.timeOfFrame(frame: frame);
      if (_animated) {
        onClear(time);
      } else {
        onToggleKey(time);
      }
      onChanged();
    } catch (_) {
    }
  }

  @override
  Widget build(BuildContext context) {
    final playhead = playheadOverride ??
        Provider.of<LumitUiState>(context, listen: false).playheadFrame;
    return !_animated
        ? _build(context, playhead.value, playhead)
        : ValueListenableBuilder<int>(
            valueListenable: playhead,
            builder: (context, frame, _) => _build(context, frame, playhead),
          );
  }

  Widget _build(
      BuildContext context, int frame, ValueListenable<int> playhead) {
    final t = ThemeScope.of(context).theme;
    late final onKey = hasKeyAt(frame);
    Widget button({
      required String keyName,
      required Widget child,
      required VoidCallback onPressed,
      bool enabled = true,
    }) =>
        HouseButton(
          key: ValueKey<String>(keyName),
          frameless: true,
          small: true,
          padding: const EdgeInsets.symmetric(horizontal: 3, vertical: 2),
          onPressed: enabled ? onPressed : null,
          child: child,
        );

    late final previous = _neighbour(frame, before: true);
    late final next = _neighbour(frame, before: false);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (!navigatorOnly)
          LumitTooltip(
            message: _animated ? l10n.tipStopAnimating : l10n.tipAnimate,
            child: button(
              keyName: 'kf-stopwatch-$rowKey',
              child: keyMark(t, on: _animated),
              onPressed: () => _toggleAnimated(playhead.value),
            ),
          ),
        if (_animated && (navigatorOnly || !navigatorApart)) ...[
          LumitTooltip(
            message: l10n.keyPreviousKeyframe,
            child: button(
              keyName: 'kf-prev-$rowKey',
              enabled: previous != null,
              child: LumitIcon(LumitIcons.previousKey,
                  size: iconSize,
                  colour: previous == null ? t.textDisabled : t.textMuted),
              onPressed: () => onSeek(previous!()),
            ),
          ),
          LumitTooltip(
            message: onKey ? l10n.tipRemoveKeyframe : l10n.tipAddKeyframe,
            child: button(
              keyName: 'kf-toggle-$rowKey',
              child: ToggleGlyph(LumitIcons.addKey,
                  on: onKey,
                  size: iconSize,
                  colour: onKey ? t.animated : t.textMuted),
              onPressed: () => _toggleKeyHere(playhead.value),
            ),
          ),
          LumitTooltip(
            message: l10n.keyNextKeyframe,
            child: button(
              keyName: 'kf-next-$rowKey',
              enabled: next != null,
              child: LumitIcon(LumitIcons.nextKey,
                  size: iconSize,
                  colour: next == null ? t.textDisabled : t.textMuted),
              onPressed: () => onSeek(next!()),
            ),
          ),
        ],
      ],
    );
  }
}

/// [was] with its keys now [keys]: the keys under an expression when [was] is
/// one, which stays; otherwise a keyed curve, or [value] held still when no
/// key is left.
BridgeScalar withKeys(BridgeScalar was, List<BridgeKeyframe> keys, double value) =>
    switch (was) {
      BridgeScalar_Layered(:final field0) => was.replaceBase(withKeys(field0,keys,value)),
      BridgeScalar_Expression(:final field0, :final field1) =>
        BridgeScalar.expression(field0, field1, keys),
      _ => keys.isEmpty ? BridgeScalar.static_(value) : BridgeScalar.keyframed(keys),
    };

/// The keys of [scalar]: its curve's, or those kept under its expression.
/// Null when it has none.
List<BridgeKeyframe>? keysOfScalar(BridgeScalar scalar) => switch (scalar) {
      BridgeScalar_Layered(:final field0) => keysOfScalar(field0),
      BridgeScalar_Keyframed(:final field0) => field0,
      BridgeScalar_Expression(:final field2?) when field2.isNotEmpty => field2,
      _ => null,
    };

/// [scalar] as the curve its keys draw: an expression with keys under it
/// reads as those keys, for the lanes that draw diamonds.
BridgeScalar asKeyed(BridgeScalar scalar) => scalar is BridgeScalar_Layered ? asKeyed(scalar.field0) : switch (keysOfScalar(scalar)) {
      final keys? when scalar is BridgeScalar_Expression =>
        BridgeScalar.keyframed(keys),
      _ => scalar,
    };
