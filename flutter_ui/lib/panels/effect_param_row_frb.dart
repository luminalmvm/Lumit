import 'animation_lane_controls.dart';
import 'animation_lanes.dart';
// One effect parameter as an editable row — shared by the Effect controls panel
// and the Timeline's fold-out, so a parameter behaves the same wherever it is
// shown.
//
// **What a row is.** The stopwatch and ◄ ◆ ► navigator for the kinds that can
// animate, the parameter's label, and whatever control its kind asks for: a
// scrub-draggable number, a colour swatch, a choice list, a seed, a layer
// picker, or a file name.
//
// **Why the writes go out through callbacks.** A `BridgeEffectInstance` is an
// opaque Rust handle, and the call that takes a whole stack — `setEffects`,
// staged or committed — takes it *by value*: frb moves it and disposes the
// Dart side. A row must therefore never write into the instance it was built
// from and hand that same instance on; it says what it wants written and the
// owner of the stack mints fresh handles for the one call that consumes them.
// Getting this wrong is what stopped effect parameters being draggable at all:
// the first preview tick killed the handles and the rest of the gesture threw.

import '../state/camera_rows.dart';
import '../state/preview_throttle.dart';
import '../shell/model_settings_dialog.dart' show modelLightNames;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeColourRgba;
import 'package:lumit_flutter/src/rust/api/colour.dart'
    show BridgeColourItem, BridgeColourSummary;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/src/rust/api/shape.dart' show BridgeGradientStop;
import 'package:lumit_flutter/src/rust/api/template.dart' show BridgeRowRef;
import 'package:lumit_flutter/src/rust/api/track.dart' show fireEffectAction;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect_colour_pairs.dart';
import 'package:lumit_flutter/src/rust/api/colour_expression.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart'
    show BridgeInputRef, BridgeNodeRef, BridgeOutputRef_Driver;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import 'package:flutter/services.dart' show HardwareKeyboard, rootBundle;

import '../icons/icons.dart' show iconSize;
import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../state/dock.dart' show Panel;
import '../state/staged_edit.dart';
import 'drive_chain.dart'
    show driveRange, graphNodeWithId, reactionAt, wiredInto;
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../state/comp_model.dart';
import '../state/comp_time.dart';
import '../state/dropper.dart';
import '../state/expression_language.dart';
import '../state/effect_target.dart';
import '../state/file_dialogs.dart';
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/angle_dial.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/curve_editor.dart';
import '../widgets/layer_picker.dart';
import '../state/template_controls.dart' show ControlRow;
import 'control_rows.dart' show ControlMark;
import 'expression_editor.dart';
import 'film_path_menu.dart';
import 'fx_key_strip.dart';
import 'gradient_ramp.dart';
import 'gradient_stops_popover.dart';
import 'layer_fold_frb.dart' show stillColour;
import 'fx_section.dart';
import 'graph_editor_frb.dart';
import 'graph_panel.dart' show DrivenParam, portInk;
import 'keyframe_controls_frb.dart';
import 'layer_fold_frb.dart' show effectPath;
import 'reaction_marks.dart' show ReactionMark;
import 'reaction_window.dart';
import 'param_row_menu.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'property_link.dart';
import 'package:syntax_highlight/syntax_highlight.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import '../state/colour_links.dart';

/// Where a **logarithmic** slider's thumb sits, and what it is worth there.
///
/// Travel `t` runs 0 to 1 across the track and the value at it is
/// `min × (max/min)^t`, so each equal step of the thumb is an equal *ratio* of
/// the value: a 20 Hz to 20 kHz row spends half its travel below 632 Hz,
/// which is where every setting anybody wants lives
/// (docs/impl/audio-effects.md §2).
///
/// A range that touches or crosses zero has no ratio to raise, so both fall
/// back to the linear reading rather than answering with a NaN.
bool logSliderUsable(double min, double max) => min > 0 && max > min;

double logSliderValue(double t, double min, double max) {
  final travel = t.clamp(0.0, 1.0).toDouble();
  return logSliderUsable(min, max)
      ? min * math.pow(max / min, travel).toDouble()
      : min + (max - min) * travel;
}

double logSliderTravel(double value, double min, double max) {
  if (!logSliderUsable(min, max)) {
    if (max <= min) return 0;
    return ((value - min) / (max - min)).clamp(0.0, 1.0).toDouble();
  }
  final at = value.clamp(min, max).toDouble();
  return (math.log(at / min) / math.log(max / min)).clamp(0.0, 1.0).toDouble();
}


const double colourSwatchWidth = 28;
const double colourSwatchGap = 6;
const double dropperWidth = 18;

/// How many characters a choice's option can hold and still read whole in the
/// ordinary dropdown. A longer one takes the column.
const int _longChoice = 15;

const double effectRiderGap = 6;

/// What a parameter's declared unit reads as beside its value (§12A.3),
/// or `null` for a number that genuinely has none.
///
/// Read off the *declaration*, never off the parameter's id: `centre_x` is a
/// per cent of the frame on Radial blur and pixels at composition size on a
/// dozen other effects, which is precisely what the id-keyed table this
/// replaced could not tell apart.
String? unitRiderText(BridgeUnit unit) => switch (unit) {
      BridgeUnit.px => l10n.unitSymbolPx,
      BridgeUnit.percent => l10n.unitSymbolPercent,
      BridgeUnit.degrees => l10n.unitSymbolDegrees,
      BridgeUnit.seconds => l10n.unitSymbolSeconds,
      BridgeUnit.frames => l10n.unitSymbolFrames,
      BridgeUnit.perSecond => l10n.unitSymbolPerSecond,
      BridgeUnit.raw => null,
    };

/// How the rider is set: plain mono at 10, muted, no tracking (§12A.3's own
/// computed style). It is a fact about the number beside it, not a label
/// naming anything, so it is deliberately not a kicker.
TextStyle unitRiderStyle(LumitTheme t) =>
    t.mono.copyWith(fontSize: 10, color: t.textMuted);

double unitRiderWidth(LumitTheme t, BridgeUnit unit) {
  final text = unitRiderText(unit);
  if (text == null) return 0;
  final painter = TextPainter(
    text: TextSpan(text: text, style: unitRiderStyle(t)),
    textDirection: TextDirection.ltr,
  )..layout();
  final width = painter.width;
  painter.dispose();
  return effectRiderGap + width.ceilToDouble();
}

Widget withUnitRider(LumitTheme t, BridgeUnit unit, Widget control) {
  final text = unitRiderText(unit);
  if (text == null) return control;
  return Row(
    mainAxisSize: MainAxisSize.min,
    children: [
      // Flexible so a narrow panel shrinks the well rather than overflowing
      // the row — the rider is three characters and the well is the part with
      // room to give.
      Flexible(child: control),
      const SizedBox(width: effectRiderGap),
      Text(text, style: unitRiderStyle(t)),
    ],
  );
}

/// The name a point's two rows share, from the label of the row across:
/// "Light x" and "Light y" are "Light", and "Scale x %" is "Scale", the unit
/// being the rider after the wells.
String pointStem(String label) {
  var stem = label;
  if (stem.endsWith(' %')) stem = stem.substring(0, stem.length - 2);
  if (stem.toLowerCase().endsWith(' x')) {
    stem = stem.substring(0, stem.length - 2);
  }
  return stem;
}

/// One parameter: its label, and the control its kind asks for.
///
/// Takes the effect's *id* and this parameter's *value* rather than the opaque
/// instance handle: every read through a handle is a bridge crossing, and the
/// owner already fetched everything in one `getInfo`.
class EffectParamRowFrb extends StatelessWidget {
  final ValueListenable<int>? playheadOverride;
  final UuidValue effectId;
  final BridgeParamInfo param;

  /// This parameter's current value, from the owner's one `getInfo` read —
  /// staged value during a drag. Null when the instance does not carry the
  /// parameter (a schema newer than the saved document); the row then draws
  /// nothing rather than a misleading zero.
  final BridgeEffectValue? value;
  final CompositionReference comp;
  final int playheadFrame;
  final ValueChanged<int> onSeek;

  /// A typed value, or the release of a drag: commit it as one op.
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onWrite;

  /// A drag tick: preview it without committing.
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onLive;
  final VoidCallback? onCancelLive;

  final void Function(UuidValue effect, Map<String, BridgeEffectValue> values)?
      onWritePair;

  /// When set (the Timeline's fold-out), the control sits inside this fixed
  /// span so it lines up under the render-switch column group (docs/07 §4.3).
  final ValueColumn? valueColumn;
  final bool compactKeys;

  /// Padding inside the row. The Timeline's fold-out passes zero: its rows are
  /// exactly one lane tall, and padding on top of that clipped the fields
  /// (the Effect controls card has the room, so it keeps its breathing space).
  final EdgeInsets rowPadding;

  /// Lay the row out as the Effect controls panel's two columns — name left,
  /// control left-aligned in the rest — rather than pushing the control to the
  /// row's right edge. Ignored when [valueColumn] is set: the Timeline's rows
  /// answer to the render-switch column group instead.
  final bool twoColumn;

  /// The layer this effect sits on, and every layer in the comp — what a
  /// layer-valued parameter picks from. The owner is offered too:
  /// picking it means "this layer", the effect's own input. Both
  /// ride in from the read model, so the closed picker costs nothing.
  final UuidValue ownerLayerId;
  final List<BridgeLayerEntry> ownerLayers;

  /// Whether this row is editable, per the effect's conditional-enablement
  /// rules (`EnabledWhen` in the schema, `listParamLayout` across the bridge).
  ///
  /// A greyed row still draws its value — you can read what focus distance
  /// *would* be — but takes no gesture, because while Use focus point is ticked
  /// the number decides nothing and offering it to drag would be a lie about
  /// what is in charge.
  final bool enabled;

  final String? offBecause;

  /// Clicking the parameter's *name* selects it for the graph editor
  /// (docs/07 §4.3) — the name, not the whole row.
  final VoidCallback? onLabelTap;

  final Color? graphColour;

  /// An Int row of nought or one drawn as a tick until it is keyed.
  final bool asTick;

  /// What the reset arrow does in place of writing the declared default: a
  /// 3D model's material row goes back to its file's value.
  final VoidCallback? onReset;
  final VoidCallback? onEditTexture;
  final VoidCallback? onChooseTexture;

  /// The group this row came out of, drawn before its name on a **flat
  /// sheet**: the dope sheet lists `Glow · Intensity`, where the
  /// fold-out draws `Intensity` under the effect's own heading. Null wherever
  /// the row sits inside that heading.
  final String? nameGroup;

  /// The rest of this effect's parameter values, by id — what a control needs
  /// when its behaviour depends on a *sibling*. The depth-of-field focal point
  /// is the case that asks for it: its dropper reads the layer named by the
  /// effect's own `depth` parameter, and inverts what it reads when
  /// `depth_invert` is set, so it cannot be built from this parameter alone.
  /// Empty is a fair default — the row then simply offers no dropper.
  final Map<String, BridgeEffectValue> siblings;
  final BridgeEffectInstanceInfo? pairSource;

  /// Parameters that ride beside this row's control on the **same row**, in
  /// drawing order, each with its current value (staged drag included): the
  /// Matte row's Channel choice and Invert switch, the Mix
  /// row's Blend choice. Empty on every other row.
  ///
  /// The matte row is one row everywhere — picker, then what to read from it
  /// and whether to flip it — so it is one widget rather than rows that
  /// happen to be adjacent. A rider keeps its own parameter id, so the key it
  /// draws under and the value it writes are the ones a separate row would
  /// have used; only the layout is shared. A null value draws a switch off
  /// and a choice at its first option, the reading an absent parameter gets
  /// everywhere else (a project saved before the rider simply has none).
  final List<(BridgeParamInfo, BridgeEffectValue?)> riders;

  /// An **Action** row's press: a button, so an event rather than a
  /// value. Null leaves the button drawn but dead, which is what a row shown
  /// somewhere that cannot fire one (the Timeline's twirl-down) should do.
  final void Function(UuidValue effect, String param)? onAction;

  /// A **driver** is wired to this parameter in the Graph panel: the
  /// name it draws under, and what its wire carries.
  ///
  /// **The mark sits on the left, where the stopwatch was**. A driven
  /// parameter has no keyframes of its own to step between or key — the wire
  /// decides the value — so the stopwatch and the key navigator are meaningless
  /// on it, and their column is exactly the room the *driven* mark needs. The
  /// value column keeps drawing the number so you can still read what the row
  /// holds, but takes no gesture: a spinner you could drag would be a lie about
  /// what is in charge, the same reasoning `enabled` follows.
  ///
  /// `noStream` is the hazard mark: the box at the other end reads a
  /// points stream and has none wired into it, so what arrives along this wire
  /// is the documented empty-stream answer rather than anything the picture
  /// contains. It is a fact about the *wiring*, not a value — the panel never
  /// asks for a driven number, which is what keeps this off the rebuild path.
  final DrivenParam? driven;

  /// Whether a closed range draws its track beside the number. The Timeline's
  /// fold-out passes false: its value column is one well wide, and the track
  /// ran on past it under the columns to its right.
  final bool sliderTrack;

  final String? disabledReason;

  final String? Function(int option)? optionNote;

  /// Why a Choice option cannot be picked, or null where it can: the option
  /// stays in the list, greyed, with the reason on it.
  final String? Function(int option)? optionReason;

  /// This row's path in the Timeline's selection, where it is not on the
  /// layer's own stack: a style, a material, a clip's or a group's effect.
  final String? rowPath;

  /// This row as a control of the composition's graphics template can name
  /// it, for Add to controls and the mark. Null where the engine cannot.
  final BridgeRowRef? controlRow;

  const EffectParamRowFrb({
    super.key,
    required this.effectId,
    required this.param,
    required this.value,
    required this.comp,
    required this.playheadFrame,
    this.playheadOverride,
    required this.onSeek,
    required this.onWrite,
    required this.onLive,
    this.onCancelLive,
    this.onWritePair,
    required this.ownerLayerId,
    required this.ownerLayers,
    this.valueColumn,
    this.compactKeys = false,
    this.rowPadding = const EdgeInsets.symmetric(vertical: 2),
    this.onLabelTap,
    this.graphColour,
    this.onReset,
    this.onEditTexture,
    this.onChooseTexture,
    this.asTick = false,
    this.twoColumn = false,
    this.siblings = const {},
    this.pairSource,
    this.enabled = true,
    this.offBecause,
    this.riders = const [],
    this.onAction,
    this.driven,
    this.nameGroup,
    this.sliderTrack = true,
    this.disabledReason,
    this.optionNote,
    this.optionReason,
    this.rowPath,
    this.controlRow,
  });

  @override
  Widget build(BuildContext context) {
    final playhead = playheadOverride ?? rowPlayhead(context);
    // **A still row does not.** With every channel static there is no curve to
    // sample and no key to sit on, so the row draws the same at every frame —
    // and `scalarWithValueAt` ignores the frame when it writes one. Most rows in
    // most stacks are still, so this is most of what a scrub used to cost here.
    final child=_still ? _build(context, playhead.value) : ValueListenableBuilder<int>(
      valueListenable: playhead,
      builder: (context, frame, _) => _build(context, frame),
    );
    if(!twoColumn || valueColumn!=null || !enabled || _held!=null) return child;
    final axes=_animatableScalarsOf(value);
    if(axes==null || axes.isEmpty)return child;
    final path=rowPath ?? ParamRowPath.of(context) ?? '${effectPath('$ownerLayerId','$effectId')}/${param.id}';
    return effectAnimationRows(context,child,path,comp,axes,onSeek,
      ()=>context.read<LumitUiState>().model.refreshIfMoved(),
      colour:value is BridgeEffectValue_Colour);
  }

  DrivenParam? get _held => driven?.adds ?? false ? null : driven;

  bool get _still {
    if (_held != null) return false;
    // A Curve's plot draws the shape its keyed Ease out / Ease in make of it
    // at the playhead (Stagger's), so it moves while the curve itself is still.
    if (param.kind is BridgeParamKind_Curve &&
        ['ease_out', 'ease_in'].any((row) => switch (siblings[row]) {
              BridgeEffectValue_Float(:final field0) =>
                field0 is! BridgeScalar_Static,
              _ => false,
            })) {
      return false;
    }
    if ((param.kind, value)
        case (
          BridgeParamKind_Gradient(:final from, :final to),
          BridgeEffectValue_Gradient(:final stops)
        )) {
      return [
        for (final row in [from, to])
          if (siblings[row] case BridgeEffectValue_Colour(:final field0)) ...[
            field0.r,
            field0.g,
            field0.b,
          ],
        for (final s in stops) ...scalarsOf(s),
      ].every((s) => s is BridgeScalar_Static);
    }
    final scalars = _animatableScalarsOf(value);
    return scalars == null || scalars.every((s) => s is BridgeScalar_Static);
  }

  Widget _build(BuildContext context, int frame) {
    final t = ThemeScope.of(context).theme;
    final id = effectId;
    final scalars = _animatableScalarsOf(value);
    // Only the interpolatable kinds animate; a choice or a file has nothing to
    // blend between, so those rows carry no stopwatch at all. **A driven row
    // has none either**: the wire decides its value, so there is no key
    // to add and no neighbour to step to, and the mark takes the column.
    final fixed = twoColumn && valueColumn == null;
    final keyframes = _held != null
        ? _drivenMark(t, id, alone: fixed)
        : scalars == null
            ? null
            : KeyframeControlsFrb(
                scalars: scalars,
                comp: comp,
                onSeek: onSeek,
                rowKey: '$id-${param.id}',
                fixedColumns: fixed,
                navigatorApart: valueColumn != null,
                // Alt+click: the expression editor over the row.
                onExpression: _seed
                    ? null
                    : () => _altExpression(context, scalars),
                onWrite: (next) => _set(_valueOfScalars(next)),
                valuesAt: _keyedColourAt(scalars),
                blended: scalars.length == 4,
              );

    // The driven mark is not greyed with the rest of the row: it is the one
    // thing on it that is *in* charge, and it carries the driver's name in a
    // tooltip an [IgnorePointer] would swallow.
    final keyframeSlot = keyframes == null
        ? null
        : (_held != null ? keyframes : _greyed(keyframes));

    // The name is the row's handle for the graph editor, so it is built once
    // and drawn by whichever layout the row takes. A greyed row's name is
    // muted with it: half a row going quiet reads as a rendering fault rather
    // than as "this control is not the one in charge".
    final labelStyle = _off
        ? t.body.copyWith(color: t.textDisabled)
        : (graphColour == null ? t.body : t.body.copyWith(color: graphColour));
    Widget labelText(double lit) {
      final text = Text(
        t.propertyCase(engineLabel(param.label)),
        style: _off || graphColour != null
            ? labelStyle
            : t.body.copyWith(
                color: Color.lerp(
                    fxNameRest(context, t, quiet: valueColumn != null),
                    t.textPrimary,
                    lit)),
        overflow: TextOverflow.ellipsis,
      );
      final why = disabledReason;
      return !enabled && _held == null && why != null
          ? LumitTooltip(message: why, child: text)
          : text;
    }
    Widget name(double lit) => GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onLabelTap,
          child: nameGroup == null &&
                  controlRow == null &&
                  valueColumn == null &&
                  !(driven?.reacts ?? false)
              ? labelText(lit)
              : Row(mainAxisSize: MainAxisSize.min, children: [
                  propertyLabel(t, nameGroup, labelText(lit)),
                  ControlMark(controlRow),
                  if ((driven?.reacts ?? false) && currentLayer != null)
                    ReactionMark(
                      key: ValueKey<String>('fx-reacts-$effectId-${param.id}'),
                      layer: currentLayer!,
                      effect: effectId,
                      params: [param.id],
                    ),
                ]),
        );
    final label = onLabelTap == null
        ? name(0)
        : HoverMark(builder: (context, lit) => name(lit));

    // The unit goes on the control itself, inside the riders: `100 %` then the
    // Blend dropdown, never `100` then Blend then `%`. The reset arrow comes
    // last, after everything the row writes.
    // An Angle prints its own degrees, so its rider would repeat them.
    final menu = _menu(context, keyframes is KeyframeControlsFrb ? keyframes : null);
    final drawn = _control(context, t, id, _baseValue, frame);
    final noRider = param.kind is BridgeParamKind_Angle;
    final greyed = _greyed(_withReset(context, t, id, _withRiders(t, id,
        noRider ? drawn : withUnitRider(t, param.unit, drawn))));
    final control =
        _held == null ? greyed : Opacity(opacity: 0.5, child: greyed);

    // **An Action is a button, and a button says its own name**. Drawn
    // in the value column with the name column left empty, rather than as a
    // label beside a button repeating it: the row is one statement, and the
    // house style is that a control carrying words does not need them twice.
    final action =
        param.kind is BridgeParamKind_Action && param.id != newPathParam;
    if (action && twoColumn && valueColumn == null) {
      return fxTwoColumnRow(
        context: context,
        name: const SizedBox.shrink(),
        keyframeControls: null,
        control: control,
      );
    }

    if (twoColumn && valueColumn == null) {
      // No padding of its own: the Effect controls panel gives every row the
      // same fixed height ([fxRowHeight]), and padding on top of that would
      // eat into the room the controls sit in. A row with riders may grow, so
      // they have a second line to drop onto when the panel is narrow.
      return LinkDrop(
        ref: _linkRef,
        child: ParamRowMenu(
        menu: menu,
        child: fxTwoColumnRow(
          context: context,
          name: label,
          keyframeControls: keyframeSlot,
          control: control,
          grows: riders.isNotEmpty,
          rowEnd: _held == null ? null : _drivenWord(t, id),
          trailing: _linkMark(scalars),
          compactControl: param.kind is BridgeParamKind_Bool ? 40 : null,
          controlNeeds: _needs(t),
          // The keyframe strip's lane: the same channels and write the
          // stopwatch has, so a key moved there is committed as one added here.
          lane: scalars == null || _held != null
              ? null
              : FxKeyLane(
                  rowKey: '$id-${param.id}',
                  scalars: scalars,
                  onWrite: (next) => _set(_valueOfScalars(next)),
                ),
        ),
        ),
      );
    }

    final mark = valueColumn == null || action ? null : _linkMark(scalars);
    final row = Padding(
      padding: rowPadding,
      child: Row(
        children: [
          if (keyframeSlot != null) keyframeSlot,
          const SizedBox(width: 4),
          Expanded(child: action ? const SizedBox.shrink() : label),
          if (valueColumn != null && keyframes is KeyframeControlsFrb && keyframes.animated)
            _greyed(keyframes.navigator(fold: true, steps: !compactKeys)),
          if (mark != null) mark,
          if (valueColumn case final col?) ...[
            SizedBox(
              width: col.width,
              child: Align(
                alignment: AlignmentDirectional.centerStart,
                child: control,
              ),
            ),
            SizedBox(width: col.rightInset),
          ] else ...[
            const SizedBox(width: 10),
            control,
          ],
        ],
      ),
    );
    if (action) return row;
    final menued = ParamRowMenu(menu: menu, child: row);
    if (valueColumn == null) return menued;
    return LinkDrop(ref: _linkRef, child: FxRowHoverRegion(child: menued));
  }

  /// The scalar behind this row when the kind is one that can animate, else
  /// null. Float, Int and Slider are the single-scalar animatable kinds the
  /// schema declares — all three store a float, differing only in the control
  /// drawn over it; a colour animates per channel, which the swatch has no
  /// room to key.
  /// Draw `child` as a quiet row when another parameter has taken it over.
  ///
  /// Deaf and [Dimmed]: a control that still answers a drag while looking
  /// disabled is worse than one that never changed. The value stays legible,
  /// so you can read what Focus distance *would* be.
  /// **A driven row is off for the same reason**: the wire decides the
  /// value, so the field draws what the row holds and answers nothing.
  bool get _off => !enabled || _held != null;

  Widget _greyed(Widget child) {
    if (!_off) return child;
    final why = enabled ? null : offBecause ?? disabledReason;
    final deaf = Inert(
        inert: true,
        child: enabled || driven != null ? child : Dimmed(child: child));
    return why == null ? deaf : LumitTooltip(message: why, child: deaf);
  }

  /// What a driven row shows **in the stopwatch's column**: a hollow
  /// ring in the wire's own colour with the word *driven* beside it, and the
  /// driver's name in its tooltip.
  ///
  /// The ring is hollow because the value is not held here — it arrives along
  /// a wire, and a filled mark is what a socket uses to say a wire has landed.
  /// The name is a tooltip rather than a well because the column is 72 pixels
  /// wide and a box's name is whatever the user called it; the mark itself has
  /// to fit on a Timeline lane as well as in a panel.
  ///
  /// [alone] is the panel's fixed columns, where the column holds the ring and
  /// the word stands at the far end of the row ([_drivenWord]).
  Widget _drivenMark(LumitTheme t, UuidValue id, {bool alone = false}) {
    final it = _held!;
    // The wire is honest about its type until it is dry: a source with no
    // stream behind it draws in the warning family, because what this row is
    // following is a no-op and not a measurement.
    final colour = _drivenInk(t);
    return LumitTooltip(
      message: l10n.tipDrivenBy(it.driver),
      // Bounded to the column it stands in, so the word shortens rather than
      // running under the label — and so the mark is safe in the Timeline's
      // gutter, which hands its children unbounded width.
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 72),
        child: Row(
          key: ValueKey<String>('fx-driven-$id-${param.id}'),
          mainAxisSize: MainAxisSize.min,
          children: [
            Container(
              width: 10,
              height: 10,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                border: Border.all(color: colour),
              ),
            ),
            if (!alone) ...[
              const SizedBox(width: 4),
              Flexible(child: _drivenWord(t, id)),
            ],
          ],
        ),
      ),
    );
  }

  /// The word is the state. A wire whose source has no stream is not *driven*
  /// by anything, it is following a documented no-op, so the row says which of
  /// the two it is.
  Widget _drivenWord(LumitTheme t, UuidValue id) {
    final it = _held!;
    final ink = _drivenInk(t);
    return Builder(
      builder: (context) => HoverMark(
        cursor: SystemMouseCursors.click,
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('fx-driven-word-$id-${param.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: () => _showDriver(context),
          child: Padding(
            padding: const EdgeInsetsDirectional.only(start: 6),
            child: Text(
              it.noStream ? l10n.graphNoStream : l10n.graphDriven,
              key: it.noStream
                  ? ValueKey<String>('fx-no-stream-$id-${param.id}')
                  : null,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: t.kicker.copyWith(
                  letterSpacing: 0.54,
                  color: Color.lerp(ink, t.textPrimary, lit)),
            ),
          ),
        ),
      ),
    );
  }

  Color _drivenInk(LumitTheme t) =>
      t.readable(_held!.noStream ? t.warning : portInk(t, _held!.type));

  void _showDriver(BuildContext context) {
    final layer = currentLayer;
    if (layer == null) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (reactionAt(layer, effectId, param.id, ui.playheadFrame.value) != null) {
      showReactionWindow(context,
          layer: layer, effect: effectId, param: param.id);
      return;
    }
    try {
      final graph = layer.getGraph();
      final node = graphNodeWithId(graph, effectId);
      if (node == null) return;
      final from =
          wiredInto(graph, BridgeInputRef.param(node: node, port: param.id));
      if (from case BridgeOutputRef_Driver(node: final driver)) {
        Provider.of<LumitUiState>(context, listen: false)
            .showNodeIn(Panel.node, layer, BridgeNodeRef.driver(driver));
      }
    } catch (_) {
    }
  }

  /// Alt+click on the stopwatch: the expression editor over the row. A new
  /// expression opens holding the number showing, its keys kept under it, and
  /// is written only when the editor is closed with a change.
  void _altExpression(BuildContext context, List<BridgeScalar> scalars) {
    scalars = [for (final s in scalars) s.baseCurve];
    final owner = currentLayer;
    final colour = param.kind is BridgeParamKind_Colour;
    if (owner == null || scalars.length != (colour ? 4 : 1)) return;
    final box = context.findRenderObject();
    if (box is! RenderBox || !box.attached) return;
    final held = scalars.firstWhere((s) => s is BridgeScalar_Expression,
        orElse: () => scalars.first);
    final fresh = held is! BridgeScalar_Expression;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final playhead = playheadOverride ?? rowPlayhead(context);
    final time = timeOfFrame(comp, playhead.value);
    BridgeEffectValue valueOf(BridgeScalar next) =>
        colour ? _colourOf(scalars, next) : BridgeEffectValue.float(next);
    showExpressionEditor(
      context: context,
      over: box.localToGlobal(Offset.zero) & box.size,
      value: held is BridgeScalar_Expression
          ? held
          : BridgeScalar_Expression(
              colour
                  ? '[${[for (final s in scalars) sampledScalar(s, time)].join(', ')}]'
                  : sampledScalar(held, time).toString(),
              newExpressionLanguage(context)),
      fresh: fresh,
      held: held,
      comp: comp,
      layer: owner,
      row: BridgeExpressionRow.effect(effect: effectId, param: param.id),
      decimals: param.kind is BridgeParamKind_Int ? 0 : 2,
      // A new one is not previewed: a cancel would write it back.
      onLive: fresh ? null : (draft) => _setLive(valueOf(draft)),
      onCommit: (next) => _set(valueOf(next)),
      onRemove: colour
          ? () => _set(_colourTakenOff(owner, scalars, time))
          : !fresh ? () => _removeExpression(playhead) : null,
      onConvert: colour
          ? (draft) {
              if (_colourAsKeys(ui, owner, _colourOf(scalars, draft))
                  case final keys?) {
                _set(keys);
              }
            }
          : !fresh ? (draft) => _convertExpression(ui, draft) : null,
    );
  }

  BridgeColour _colourFrom(List<BridgeScalar> s) =>
      BridgeColour(r: s[0], g: s[1], b: s[2], a: s[3]);

  BridgeEffectValue _colourOf(List<BridgeScalar> was, BridgeScalar next) {
    BridgeScalar on(BridgeScalar channel) => switch ((next, channel)) {
          (
            BridgeScalar_Expression(:final field0, :final field1),
            BridgeScalar_Expression(:final field2)
          ) =>
            BridgeScalar.expression(field0, field1, field2),
          _ => next,
        };
    return BridgeEffectValue.colour(BridgeColour(
        r: on(was[0]), g: on(was[1]), b: on(was[2]), a: on(was[3])));
  }

  List<double> _colourWorked(
          LayerReference owner, BridgeColour colour, BridgeRational time,
          [String? id]) =>
      sampleColourWithContext(
          colour: colour,
          time: time,
          layer: owner,
          effect: effectId,
          param: id ?? param.id);

  List<double> _colourShown(BuildContext context, LayerReference owner,
      BridgeColour colour, BridgeRational time,
      [String? id]) {
    final revision =
        Provider.of<LumitUiState>(context, listen: false).model.heldRevision;
    if (_workedColoursRevision != revision || _workedColours.length >= 512) {
      _workedColours.clear();
      _workedColoursRevision = revision;
    }
    return _workedColours[(
      colour,
      owner.internallayerId,
      effectId,
      id ?? param.id,
      time
    )] ??= _colourWorked(owner, colour, time, id);
  }

  BridgeEffectValue _colourTakenOff(
      LayerReference owner, List<BridgeScalar> was, BridgeRational time) {
    final worked = _colourWorked(owner, _colourFrom(was), time);
    BridgeScalar off(int i) => was[i] is BridgeScalar_Expression
        ? expressionTakenOff(was[i], worked[i])
        : was[i];
    return BridgeEffectValue.colour(
        BridgeColour(r: off(0), g: off(1), b: off(2), a: off(3)));
  }

  BridgeEffectValue? _colourAsKeys(
      LumitUiState ui, LayerReference owner, BridgeEffectValue value) {
    final info = ui.model.byId(owner.internallayerId)?.info;
    if (info == null || value is! BridgeEffectValue_Colour) return null;
    final keys = [for (var i = 0; i < 4; i++) <BridgeKeyframe>[]];
    try {
      for (var frame = info.inFrame;
          frame <= math.max(info.inFrame, info.outFrame - 1);
          frame++) {
        final time = timeOfFrame(flatComp(comp), frame);
        final worked = _colourWorked(owner, value.field0, time);
        for (var i = 0; i < 4; i++) {
          keys[i].add(BridgeKeyframe(
            time: time,
            value: worked[i],
            interpIn: const BridgeSideInterp.linear(),
            interpOut: const BridgeSideInterp.linear(),
          ));
        }
      }
    } catch (_) {
      return null;
    }
    BridgeScalar keyed(int i) => BridgeScalar.keyframed(keys[i]);
    return BridgeEffectValue.colour(
        BridgeColour(r: keyed(0), g: keyed(1), b: keyed(2), a: keyed(3)));
  }

  ParamMenu _menu(BuildContext context, KeyframeControlsFrb? keys) {
    final fallback = defaultEffectValue(param.kind);
    final scalars = _animatableScalarsOf(value);
    final expression = switch (_baseValue) {
      BridgeEffectValue_Float(field0: final BridgeScalar_Expression e) => e,
      _ => null,
    };
    final numeric = scalars != null && expression == null && _held == null;
    final float = param.kind is! BridgeParamKind_Colour;
    final colourExpression = numeric &&
        !float &&
        scalars.any((s) => s is BridgeScalar_Expression);
    final colourHeld = colourExpression && scalars.any(_bareExpression);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final playhead = playheadOverride ?? rowPlayhead(context);
    double read(BridgeScalar s) =>
        sampledScalar(s, timeOfFrame(comp, playhead.value));
    final owner = currentLayer;
    double worked(BridgeScalar_Expression e, LayerReference layer) =>
        sampleScalarWithContext(
            scalar: e,
            time: timeOfFrame(comp, playhead.value),
            layer: layer,
            row: BridgeExpressionRow.effect(effect: effectId, param: param.id));
    return ParamMenu(
      control: switch (controlRow) {
        final row? => ControlRow(comp, row),
        null => null,
      },
      // Named as Paste link runs, so a layer or effect renamed since the copy
      // is written under its name now.
      linkTo: _seed
          ? null
          : (link) => _linkRef(link, ui.model.byId(ownerLayerId)),
      linkFrom: _link(scalars),
      keys: numeric ? keys : null,
      reset: _held != null || fallback == null
          ? null
          : onReset ?? () => _resetTo(context, fallback),
      canReset: onReset != null ||
          fallback == null ||
          !isDefaultEffectValue(value, fallback, owner: ownerLayerId),
      copy: numeric && float
          ? () => copiedAxes([read(scalars.first)])
          : expression != null && owner != null
              ? () => copiedAxes([worked(expression, owner)])
              : null,
      paste: !numeric || !float || _seed
          ? null
          : (text) {
              final n = pastedAxes(text, 1);
              if (n == null) return;
              _set(BridgeEffectValue.float(scalarWithValueAt(
                  scalars.first, n[0], comp, playhead.value)));
            },
      colour: numeric && !float
          ? () {
              final c = owner != null
                  ? _colourWorked(owner, _colourFrom(scalars),
                      timeOfFrame(comp, playhead.value))
                  : [for (final s in scalars) read(s)];
              return PickedColour(c[0], c[1], c[2]);
            }
          : null,
      pasteColour: !numeric || float || colourHeld
          ? null
          : (picked) {
              final frame = playhead.value;
              _set(BridgeEffectValue.colour(BridgeColour(
                r: scalarWithValueAt(scalars[0], picked.r, comp, frame),
                g: scalarWithValueAt(scalars[1], picked.g, comp, frame),
                b: scalarWithValueAt(scalars[2], picked.b, comp, frame),
                a: scalars[3],
              )));
            },
      colourMixing: numeric &&
              !float &&
              owner != null &&
              scalars.any((s) => s is BridgeScalar_Keyframed)
          ? (
              () => ui.model.byId(ownerLayerId)?.info.effects.any((e) => e.id == effectId) == true
                  ? owner.colourMixingOf(effect: effectId, param: param.id)
                  : null,
              (m) =>
                  owner.setColourMixing(effect: effectId, param: param.id, mixing: m),
            )
          : null,
      setExpression: !numeric || _seed || currentLayer == null
          ? null
          : float
              ? () => _seedNumber(context, playhead.value, scalars.first)
              : colourExpression
                  ? null
                  : () {
                      tookSetExpression();
                      _altExpression(context, scalars);
                    },
      removeExpression: expression == null
          ? colourExpression && owner != null
              ? () => _set(_colourTakenOff(
                  owner, scalars, timeOfFrame(comp, playhead.value)))
              : null
          : owner == null
              ? null
              : () => _removeExpression(playhead),
      editExpression: owner == null
          ? null
          : expression == null
              ? colourExpression
                  ? () => _altExpression(context, scalars)
                  : null
              : () {
              final box = context.findRenderObject();
              if (box is! RenderBox || !box.attached) return;
              showExpressionEditor(
                context: context,
                over: box.localToGlobal(Offset.zero) & box.size,
                value: expression,
                comp: comp,
                layer: owner,
                row: BridgeExpressionRow.effect(
                    effect: effectId, param: param.id),
                decimals: param.kind is BridgeParamKind_Int ? 0 : 2,
                onRemove: () => _removeExpression(playhead),
                onConvert: (draft) => _convertExpression(ui, draft),
                onLive: (draft) => _setLive(BridgeEffectValue.float(draft)),
                onCommit: (next) => _set(BridgeEffectValue.float(next)),
              );
            },
      convertExpression: owner == null
          ? null
          : expression != null
              ? () => _convertExpression(ui, expression)
              : colourExpression
                  ? () {
                      final keys = _colourAsKeys(ui, owner,
                          BridgeEffectValue.colour(_colourFrom(scalars)));
                      if (keys != null) _set(keys);
                    }
                  : null,
      graphPath: scalars == null || _seed
          ? null
          : rowPath ??
              ParamRowPath.of(context) ??
              '${effectPath('$ownerLayerId', '$effectId')}/${param.id}',
      // The row as a socket, for Drive with. The range decides how far a
      // drive moves it, and the number showing is where it starts from.
      drive: scalars == null || currentLayer == null
          ? null
          : () {
              final (low, high) = driveRange(param.kind);
              return DriveRow(
                layer: currentLayer!,
                instance: effectId,
                port: param.id,
                colour: !float,
                current: () => _seed
                    ? (low + high) / 2
                    : float && _held == null
                        ? read(scalars.first)
                        : 0,
                low: low,
                high: high,
              );
            }(),
    );
  }

  /// The animations this row's stopwatch covers, or null for a kind with
  /// nothing to interpolate.
  ///
  /// **A colour is four of them under one stopwatch**. The engine has
  /// always stored a colour as four independent properties and sampled them
  /// one by one (`EffectParams::colour_at`, "channels animate independently"),
  /// and [KeyframeControlsFrb] has always taken a list — Position's x and y are
  /// the same shape. This helper answered with a single scalar, so a colour row
  /// asked for no controls at all and the stopwatch simply was not drawn: the
  /// one thing missing between an engine that could key colours and a panel
  /// that could not.
  List<BridgeScalar>? _animatableScalarsOf(BridgeEffectValue? value) {
    // Int is a Float value with integer display (docs/08 §1.2), and a Slider is
    // a Float value inside a closed range, so both animate exactly like
    // Float — the kind is the control, not the storage.
    if (param.kind is BridgeParamKind_Float ||
        param.kind is BridgeParamKind_Int ||
        param.kind is BridgeParamKind_Slider ||
        param.kind is BridgeParamKind_Angle) {
      return switch (value) {
        BridgeEffectValue_Float(:final field0) => [field0],
        _ => null,
      };
    }
    if (param.kind is BridgeParamKind_Colour) {
      return switch (value) {
        BridgeEffectValue_Colour(:final field0) => [
            field0.r,
            field0.g,
            field0.b,
            field0.a,
          ],
        _ => null,
      };
    }
    if (value case BridgeEffectValue_Seed(:final field0) when _seed) {
      return [field0];
    }
    return null;
  }

  List<double>? Function(BridgeRational)? _keyedColourAt(
      List<BridgeScalar> scalars) {
    final owner = currentLayer;
    if (scalars.length != 4 ||
        owner == null ||
        scalars.any((s) => s is BridgeScalar_Expression)) {
      return null;
    }
    return (time) => sampledColour(
        _colourFrom([for (final s in scalars) s.baseCurve]), time, owner);
  }

  BridgeEffectValue _valueOfScalars(List<BridgeScalar> next) => next.length == 4
      ? BridgeEffectValue.colour(
          BridgeColour(r: next[0], g: next[1], b: next[2], a: next[3]))
      : _seed
          ? BridgeEffectValue.seed(next.single)
          : BridgeEffectValue.float(next.single);

  bool get _seed => param.kind is BridgeParamKind_Seed;

  /// What this row is to an expression written elsewhere: the effect on the
  /// layer's stack by its heading name, and the row by its label. A driver's
  /// row and a clip's effect have no name an expression can reach. [now] is
  /// the layer as the document holds it, when that is known.
  PropertyRef? _linkRef(PropertyLink link, [BridgeLayerEntry? now]) {
    if (link.from.contains(_linkKey)) return null;
    final entry = now ??
        ownerLayers
            .where((e) => e.layer.internallayerId == ownerLayerId)
            .firstOrNull;
    if (entry == null) return null;
    for (final fx in entry.info.effects) {
      if (fx.id == effectId) {
        // The engine's own words, which an expression finds the effect by in
        // any language the panel is drawn in.
        return PropertyRef.row(
          entry.info.name,
          fx.customName ??
              effectSchema
                  .effectsFor(fx.name)
                  .where((e) => e.name == fx.name)
                  .firstOrNull
                  ?.label ??
              fx.name,
          param.label,
          sameLayer: link.layer == ownerLayerId,
        );
      }
    }
    return null;
  }

  BridgeEffectValue? get _baseValue => switch (value) {
    BridgeEffectValue_Float(field0: final BridgeScalar_Layered s) =>
        BridgeEffectValue.float(s.baseCurve),
    BridgeEffectValue_Colour(field0: final c)
        when [c.r, c.g, c.b, c.a].any((s) => s.lanes.isNotEmpty) =>
      BridgeEffectValue.colour(BridgeColour(
          r: c.r.baseCurve,
          g: c.g.baseCurve,
          b: c.b.baseCurve,
          a: c.a.baseCurve)),
    _ => value,
  };

  String? get _partner {
    final info = pairSource;
    if (info == null || info.linkedPairs.isEmpty || onWritePair == null) return null;
    for (final pair in cachedListPairs(info.name)) {
      if (!info.linkedPairs.contains(pair.stem)) continue;
      if (pair.x == param.id) return pair.y;
      if (pair.y == param.id) return pair.x;
    }
    return null;
  }

  void _writeAxes(BridgeScalar? Function(String id, BridgeScalar held) next) {
    final values = <String, BridgeEffectValue>{};
    for (final id in [param.id, if (_partner case final other?) other]) {
      final current = id == param.id ? value : siblings[id];
      if (current is! BridgeEffectValue_Float) return;
      final scalar = next(id, current.field0.baseCurve);
      if (scalar == null) return;
      values[id] = BridgeEffectValue.float(scalar);
    }
    if (values.length > 1) return onWritePair!(effectId, values);
    onWrite(effectId, param.id, values.values.single);
  }

  void _seedNumber(BuildContext context, int frame, BridgeScalar scalar) {
    final language = newExpressionLanguage(context);
    final time = timeOfFrame(comp, frame);
    if (_partner == null) {
      return _set(BridgeEffectValue.float(BridgeScalar.expression(
          sampledScalar(scalar.baseCurve, time).toString(), language)));
    }
    _writeAxes((id, held) => BridgeScalar.expression(
        sampledScalar(held, time).toString(), language));
  }

  void _removeExpression(ValueListenable<int> playhead) {
    final time = timeOfFrame(comp, playhead.value);
    _writeAxes((id, held) => held is BridgeScalar_Expression
        ? expressionTakenOff(held, sampleScalarWithContext(
            scalar: held, time: time, layer: currentLayer!,
            row: BridgeExpressionRow.effect(effect: effectId, param: id)))
        : held);
  }

  void _convertExpression(LumitUiState ui, BridgeScalar_Expression expression) {
    final first = (_baseValue as BridgeEffectValue_Float).field0;
    _writeAxes((id, held) => axisAsKeys(held, first, expression,
        (draft) => expressionAsKeys(ui, expression: draft, held: held,
            comp: comp, layer: currentLayer!,
            row: BridgeExpressionRow.effect(effect: effectId, param: id))));
  }

  (UuidValue, UuidValue, String) get _linkKey =>
      (ownerLayerId, effectId, param.id);

  Widget? _linkMark(List<BridgeScalar>? scalars) {
    final link = _link(scalars);
    return link == null
        ? null
        : LinkMark(name: engineLabel(param.label), link: link);
  }

  PropertyLink? _link(List<BridgeScalar>? scalars) {
    if (_seed) return null;
    if (scalars == null ||
        scalars.length != 1 ||
        _held != null ||
        scalars.first is BridgeScalar_Expression ||
        param.kind is BridgeParamKind_Colour ||
        currentLayer == null) {
      return null;
    }
    return PropertyLink(
      layer: ownerLayerId,
      from: {_linkKey},
      write: (text, language) {
        noteSetExpression(select: false);
        _set(BridgeEffectValue.float(BridgeScalar.expression(text, language)));
      },
    );
  }

  /// How wide a number's field and its unit are, which the marks beside it
  /// give way to. Null for a control that fits itself to the room.
  double? _needs(LumitTheme t) => switch ((param.kind, value)) {
        (
          BridgeParamKind_Float() || BridgeParamKind_Int(),
          BridgeEffectValue_Float(field0: final s)
        )
            when s is! BridgeScalar_Expression && !asTick =>
          valueCellWidth + unitRiderWidth(t, param.unit),
        _ => null,
      };

  /// The row's reset arrow, there only while the value differs from what the
  /// schema declares: pressing it writes that default as one op. A kind with no
  /// default (an Action) draws none, and a material row, whose default is its
  /// file's, comes up with the pointer. A keyed value is never its default, so
  /// a keyed row leaves the arrow to its menu and the room to its number.
  ///
  /// Always a row, with the control first, so the arrow arriving in the middle
  /// of a drag on the number leaves the number's gesture alone.
  Widget _withReset(
      BuildContext context, LumitTheme t, UuidValue id, Widget control) {
    final fallback = defaultEffectValue(param.kind);
    final keyed = _animatableScalarsOf(value)
            ?.any((s) => s is BridgeScalar_Keyframed) ??
        false;
    final button = fallback == null || keyed
        ? null
        : LumitTooltip(
            message: l10n.tipResetParameter,
            child: HouseButton(
              key: ValueKey<String>('fx-reset-$id-${param.id}'),
              frameless: true,
              small: true,
              padding: const EdgeInsets.all(1),
              onPressed: onReset ?? () => _resetTo(context, fallback),
              child: LumitIcon(LumitIcons.reset, size: 12, colour: t.textMuted),
            ),
          );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Flexible(child: control),
        if (button != null && onReset != null) ...[
          const SizedBox(width: 2),
          FxQuiet(child: button),
        ] else if (button != null &&
            !isDefaultEffectValue(value, fallback!, owner: ownerLayerId)) ...[
          const SizedBox(width: 2),
          button,
        ],
      ],
    );
  }

  /// Write this parameter. The value goes up to the panel rather than being
  /// written into an instance here: the owner of the stack mints fresh handles
  /// for the one call that consumes them.
  void _set(BridgeEffectValue value) {
    if (value case BridgeEffectValue_Float(field0: final BridgeScalar_Expression e)
        when _partner != null) {
      return _writeAxes((_, held) => BridgeScalar.expression(e.field0, e.field1));
    }
    onWrite(effectId, param.id, value);
  }

  /// Write where the row starts: where a new effect on this layer puts it when
  /// that is not the schema's default, else the default [fallback].
  void _resetTo(BuildContext context, BridgeEffectValue fallback) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final own = seededStart(ui, ownerLayerId, effectId, param.id);
    own == null
        ? ValueEditScope.through(context, true, () => _set(fallback))
        : _set(own);
  }

  /// A dropdown's pick. Picking Hold holds where the playhead is, as one write,
  /// rather than jumping to the comp's first frame.
  void _setChoice(int picked, int was, int frame) {
    final value = BridgeEffectValue.choice(picked);
    if (param.id == 'projection_time' &&
        picked == 1 &&
        was != 1 &&
        onWritePair != null) {
      onWritePair!(effectId, {
        param.id: value,
        'hold_frame':
            BridgeEffectValue.float(BridgeScalar.static_(frame.toDouble())),
      });
    } else {
      _set(value);
    }
  }

  void _setLive(BridgeEffectValue value) {
    onLive(effectId, param.id, value);
    if (_partner case final other? when drivenByExpression(value)) {
      onLive(effectId, other, value);
    }
  }

  Widget _control(BuildContext context, LumitTheme t, UuidValue id,
      BridgeEffectValue? value, int frame) {
    // Checked before the missing-value guard, because an Action row genuinely
    // has none: it carries no `EffectValue` anywhere in the model, which is
    // what makes it a press rather than a write.
    if (param.kind is BridgeParamKind_Action) {
      return ValueListenableBuilder<Map<UuidValue, Set<String>>>(
        valueListenable: actionsResting,
        builder: (context, resting, _) {
          final rests = resting[id]?.contains(param.id) ?? false;
          if (param.id == newPathParam) {
            return SizedBox(
              width: choiceCellWidth,
              child: NewPathDropdown(
                key: ValueKey<String>('fx-action-$id-${param.id}'),
                onPressed: onAction == null || !enabled
                    ? null
                    : (chosen) => onAction!(id, chosen),
              ),
            );
          }
          return HouseButton(
            key: ValueKey<String>('fx-action-$id-${param.id}'),
            small: true,
            onPressed: onAction == null || !enabled || rests
                ? null
                : () => onAction!(id, param.id),
            child: Text(
              engineLabel(param.label),
              style: _off || rests
                  ? t.body.copyWith(color: t.textMuted)
                  : t.body,
            ),
          );
        },
      );
    }
    if (value == null) return Text('—', style: t.small);

    // Driven: the field shows what the wire carries at this frame (the
    // engine samples it in the row's place), not what the row holds.
    if (_held?.noStream == false && currentLayer != null) {
      BridgeScalar carried(BridgeScalar held) =>
          BridgeScalar.static_(sampleScalarWithContext(
              scalar: held,
              time: timeOfFrame(comp, frame),
              layer: currentLayer!,
              row: BridgeExpressionRow.effect(
                  effect: effectId, param: param.id)));
      value = switch (value) {
        BridgeEffectValue_Float(:final field0) =>
          BridgeEffectValue.float(carried(field0)),
        BridgeEffectValue_Seed(:final field0) =>
          BridgeEffectValue.seed(carried(field0)),
        _ => value,
      };
    }

    // A driven parameter is a line of code, not a number to drag, so it gets
    // the editor row instead of the value field. Asked once, ahead of the
    // kinds: an angle or a whole number can hold an expression as well as a
    // Float can, and Animation ▸ Add expression or an import puts one there.
    if (value
        case BridgeEffectValue_Float(field0: BridgeScalar_Expression expr)) {
      final owner = currentLayer;
      if (owner == null) return Text('—', style: t.small);
      final readout = EffectParamRowExpression(
        key: ValueKey<String>('fx-expression-$id-${param.id}-${param.hashCode}'),
        value: expr,
        comp: comp,
        frame: frame,
        layer: owner,
        row: BridgeExpressionRow.effect(effect: effectId, param: param.id),
        decimals: param.kind is BridgeParamKind_Int ? 0 : 2,
        set: _set,
        setLive: _setLive,
        onRemove: () => _removeExpression(playheadOverride ?? rowPlayhead(context)),
        onConvert: (draft) => _convertExpression(context.read<LumitUiState>(), draft),
      );
      if (!twoColumn || valueColumn != null) return readout;
      return Container(
        width: valueCellWidth,
        padding: const EdgeInsetsDirectional.only(end: 7),
        child: readout,
      );
    }

    switch (param.kind) {
      case BridgeParamKind_Float(
          :final sliderMin,
          :final sliderMax,
          :final hardMin,
          :final hardMax
        ):
        if (value case BridgeEffectValue_Float(:final field0)) {
          final field = _scalarField(
            context,
            scalar: field0,
            setExpression: currentLayer == null
                ? null
                : () => _seedNumber(context, frame, field0),
            frame: frame,
            sliderMin: sliderMin,
            sliderMax: sliderMax,
            hardMin: hardMin,
            hardMax: hardMax,
            keyName: '$id-${param.id}',
            write: (s) => _set(BridgeEffectValue.float(s)),
          );
          final depth =
              _depthDropper(context, id, field0, frame, hardMin, hardMax);
          if (depth == null) return field;
          return Row(
            mainAxisSize: MainAxisSize.min,
            children: [field, const SizedBox(width: 4), depth],
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Int(
          :final sliderMin,
          :final sliderMax,
          :final hardMin,
          :final hardMax
        ):
        if (value case BridgeEffectValue_Float(:final field0)) {
          if (field0 case BridgeScalar_Static(field0: final on) when asTick) {
            return fxEnableSwitch(
              id: '$effectId-${param.id}',
              on: on >= 0.5,
              onChanged: (next) => _set(BridgeEffectValue.float(
                  BridgeScalar.static_(next ? 1.0 : 0.0))),
            );
          }
          return _scalarField(
            context,
            scalar: field0,
            frame: frame,
            sliderMin: sliderMin.toDouble(),
            sliderMax: sliderMax.toDouble(),
            hardMin: hardMin?.toDouble(),
            hardMax: hardMax?.toDouble(),
            keyName: '$id-${param.id}',
            integer: true,
            write: (s) => _set(BridgeEffectValue.float(s)),
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Slider(:final min, :final max, :final log):
        if (value case BridgeEffectValue_Float(:final field0)) {
          return _sliderControl(
            context,
            scalar: field0,
            frame: frame,
            min: min,
            max: max,
            log: log,
            keyName: '$id-${param.id}',
          );
        }
        return Text('—', style: t.small);

      // Answered above, before the missing-value guard — a button has no
      // value and so never reaches here. Spelled out because the switch is
      // exhaustive over the kinds, which is what makes a kind added to the
      // engine a compile error rather than a blank row.
      case BridgeParamKind_Action():
        return const SizedBox.shrink();
      case BridgeParamKind_Curve(:final default_):
        if (value case BridgeEffectValue_Curve(:final field0)) {
          // The lone-curve case. Curves' five channels fold into one tabbed
          // editor before they ever reach here (the panel's `_paramRows`),
          // exactly as an `_x`/`_y` pair folds into one point row; a schema
          // declaring a single curve gets the same plot without the tabs.
          // Ease out and Ease in beside the curve (Stagger's) bend x before
          // the curve reads it, and the plot draws what comes out.
          double? ease(String row) => switch (siblings[row]) {
                BridgeEffectValue_Float(:final field0) =>
                  scalarValueAt(field0, comp, frame),
                _ => null,
              };
          final out = ease('ease_out');
          final inn = ease('ease_in');
          final warp = out == null || inn == null
              ? null
              : (double x) => staggerEase(x, out / 100, inn / 100);
          Widget editor(double size) => CurveEditor(
                key: ValueKey<String>('fx-curve-$id-${param.id}-$size'),
                points: curvePointsOf(field0),
                rest: curvePointsOf(default_),
                size: size,
                warp: warp,
                onLive: (p) => _setLive(curveValue(p)),
                onCommit: (p) => _set(curveValue(p)),
                onCancel: EffectStackEditor.abandon,
              );
          return LayoutBuilder(builder: (context, room) {
            if (!room.hasBoundedHeight || room.maxHeight >= 110) {
              return editor(150);
            }
            final side = room.maxHeight.clamp(12.0, 40.0);
            return MouseRegion(
              cursor: SystemMouseCursors.click,
              child: GestureDetector(
                key: ValueKey<String>('fx-curve-thumb-$id-${param.id}'),
                behavior: HitTestBehavior.opaque,
                onTap: () => showCurveEditorPopup(
                  context,
                  points: curvePointsOf(field0),
                  rest: curvePointsOf(default_),
                  warp: warp,
                  onLive: (p) => _setLive(curveValue(p)),
                  onCommit: (p) => _set(curveValue(p)),
                ).whenComplete(EffectStackEditor.abandon),
                child: SizedBox(
                  width: side * 2,
                  height: side,
                  child: IgnorePointer(
                    child: FittedBox(fit: BoxFit.fill, child: editor(150)),
                  ),
                ),
              ),
            );
          });
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Shape():
        if (value case BridgeEffectValue_Shape(:final field0)) {
          return Row(mainAxisSize: MainAxisSize.min, children: [
            Text(l10n.fxShapePointCount(field0.length), style: t.small),
          ]);
        }
        return Text('—', style: t.small);

      // The ramp, from one colour row to the other through the stops this
      // row holds. A click opens it to edit the stops.
      case BridgeParamKind_Gradient(:final from, :final to, :final max):
        if (value
            case BridgeEffectValue_Gradient(
              :final start,
              :final end,
              :final midpoints,
              stops: final held
            )) {
          double at(BridgeScalar s) => scalarValueAt(s, comp, frame) ?? 0;
          BridgeColourRgba edge(String row) {
            final v = siblings[row];
            if (v is! BridgeEffectValue_Colour) {
              return const BridgeColourRgba(r: 1, g: 1, b: 1, a: 1);
            }
            final c = v.field0;
            final owner = currentLayer;
            final worked = owner != null &&
                    [c.r, c.g, c.b, c.a].any((s) => s is! BridgeScalar_Static)
                ? _colourShown(
                    context, owner, c, timeOfFrame(comp, frame), row)
                : null;
            return BridgeColourRgba(
                r: worked?[0] ?? at(c.r),
                g: worked?[1] ?? at(c.g),
                b: worked?[2] ?? at(c.b),
                a: 1);
          }
          BridgeColourRgba stopColour(BridgeColour c) {
            final owner = currentLayer;
            final v = owner == null
                ? [at(c.r), at(c.g), at(c.b), at(c.a)]
                : sampledColour(c, timeOfFrame(comp, frame), owner);
            return BridgeColourRgba(r: v[0], g: v[1], b: v[2], a: v[3]);
          }

          final mixing = switch (siblings['colour_mixing']) {
            BridgeEffectValue_Choice(:final field0) => field0.toInt(),
            _ => null,
          };
          final owner = currentLayer;
          final shared = owner == null
              ? null
              : rampMixing(
                  Provider.of<LumitUiState>(context, listen: false), owner);
          RampStop side(String row, int i, double place) {
            final colour = edge(row);
            final midpoint = midpoints.elementAtOrNull(i) ?? 50.0;
            return RampStop(
              position: place,
              colour: colour,
              midpoint: midpoint,
              stored: BridgeGradientStop(
                position: BridgeScalar.static_(place),
                colour: switch (siblings[row]) {
                  BridgeEffectValue_Colour(:final field0) => field0,
                  _ => stillColour(colour),
                },
                opacity: const BridgeScalar.static_(100),
                midpoint: midpoint,
              ),
            );
          }

          final ramp = GradientRamp(
            start: side(from, 0, start),
            end: side(to, 1, end),
            between: [
              for (final s in held)
                RampStop(
                    stored: s,
                    position: at(s.position),
                    colour: stopColour(s.colour),
                    opacity: at(s.opacity),
                    midpoint: s.midpoint),
            ],
            choice: mixing ?? 0,
            project: shared?.project ?? oklabMixing,
          );
          Map<String, BridgeEffectValue> written(GradientRamp r) {
            BridgeScalar key(BridgeScalar was, double to) =>
                scalarWithValueAt(was, to, comp, frame);
            return {
              param.id: BridgeEffectValue.gradient(
                start: r.start.position,
                end: r.end.position,
                midpoints:
                    Float64List.fromList([r.start.midpoint, r.end.midpoint]),
                stops: [for (final s in r.between) s.written(key)],
              ),
              for (final (row, stop) in [(from, r.start), (to, r.end)])
                if (siblings.containsKey(row))
                  row: BridgeEffectValue.colour(stop.written(key).colour),
              if (mixing != null)
                'colour_mixing': BridgeEffectValue.choice(r.choice),
            };
          }

          return RampChip(
            key: ValueKey<String>('fx-gradient-$id-${param.id}'),
            ramp: ramp,
            solidEnds: true,
            rowMenu: true,
            max: max,
            edits: RampEdits(
              onPreview: (r) => written(r)
                  .forEach((row, value) => onLive(effectId, row, value)),
              onCommit: (r) {
                final values = written(r);
                if (onWritePair case final write?) {
                  write(effectId, values);
                } else {
                  values.forEach((row, value) => onWrite(effectId, row, value));
                }
              },
              onCancel: EffectStackEditor.abandon,
            ),
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Angle(:final dialStep):
        if (value case BridgeEffectValue_Float(:final field0)) {
          return _angleControl(
            context,
            scalar: field0,
            frame: frame,
            step: dialStep,
            keyName: '$id-${param.id}',
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Colour(:final min, :final max):
        if (value case BridgeEffectValue_Colour(:final field0)) {
          return _colourSwatch(context, id, field0, min, max, frame);
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Bool():
        if (value case BridgeEffectValue_Bool(:final field0)) {
          return SizedBox(
            width: valueCellWidth,
            child: Align(
              alignment: AlignmentDirectional.centerStart,
              child: HouseCheckbox(
                key: ValueKey<String>('fx-bool-$id-${param.id}'),
                value: field0,
                onChanged: (on) => ValueEditScope.through(
                    context, true, () => _set(BridgeEffectValue.bool(on))),
              ),
            ),
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Choice(:final options):
        if (value case BridgeEffectValue_Choice(:final field0)) {
          final index = field0 < options.length ? field0.toInt() : 0;
          // A long list gets the searchable, lazily-built picker: a
          // plain dropdown builds every row eagerly, and at 1299 options
          // (the lens library) that took the app down in layout.
          // No shipped list is that long since the lists were curated, but
          // the guard stays for the next one.
          final picker = options.length >= searchableOptionThreshold
              ? BareSearchDropdown(
                  key: ValueKey<String>('fx-choice-$id-${param.id}'),
                  value: index,
                  options: options,
                  group: (label) {
                    final i = label.indexOf(' · ');
                    return i > 0 ? label.substring(0, i) : null;
                  },
                  hint: l10n.searchFor(engineLabel(param.label).toLowerCase()),
                  onChanged: (i) => ValueEditScope.through(
                      context, true, () => _setChoice(i, index, frame)),
                )
              : BareDropdown<int>(
                  key: ValueKey<String>('fx-choice-$id-${param.id}'),
                  value: index,
                  options: [for (var i = 0; i < options.length; i++) i],
                  // A plugin can leave a list it relists empty, and the
                  // value still asks for its label.
                  label: (i) =>
                      i < options.length ? engineLabel(options[i]) : '',
                  disabledReason: optionReason,
                  note: optionNote,
                  onChanged: (i) => ValueEditScope.through(
                      context, true, () => _setChoice(i, index, frame)),
                );
          if (!options.any((o) => engineLabel(o).length > _longChoice)) {
            return SizedBox(width: choiceCellWidth, child: picker);
          }
          return LayoutBuilder(
            builder: (context, box) => SizedBox(
              width: box.maxWidth.isFinite
                  ? math.min(box.maxWidth, valueCellWidth * 4)
                  : choiceCellWidth,
              child: picker,
            ),
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Seed():
        if (value case BridgeEffectValue_Seed(:final field0)) {
          return SizedBox(
            width: valueCellWidth,
            child: DragValueField(
              key: ValueKey<String>('fx-seed-$id-${param.id}'),
              value: scalarValueAt(field0, comp, frame)?.round() ?? 0,
              min: 0,
              max: 0xFFFFFFFF,
              speed: 1,
              resetTo: 0,
              onChanged: (v) => _set(BridgeEffectValue.seed(scalarWithValueAt(
                  field0,
                  v.toInt().clamp(0, 0xFFFFFFFF).toDouble(),
                  comp,
                  frame))),
            ),
          );
        }
        return Text('—', style: t.small);

      // An owner with **no layers** is a node graph's box, where this row is a
      // socket rather than a dropdown (docs/impl/node-graph-comp.md §4.3): it
      // draws the dash, not a picker with nothing in it.
      case BridgeParamKind_Layer():
        if (value case BridgeEffectValue_Layer(:final field0)
            when ownerLayers.isNotEmpty) {
          final picker = _layerPicker(context, id, field0);
          if (onEditTexture == null) return picker;
          return Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(child: picker),
              const SizedBox(width: 6),
              LumitTooltip(
                message: l10n.editTexture,
                child: HouseButton(
                  key: ValueKey<String>('fx-edit-texture-$id'),
                  small: true,
                  onPressed: onEditTexture,
                  child: Text(l10n.editTextureShort, softWrap: false),
                ),
              ),
              LumitTooltip(
                message: l10n.chooseTexture,
                child: HouseButton(
                  key: ValueKey<String>('fx-choose-texture-$id'),
                  small: true,
                  frameless: true,
                  padding: const EdgeInsets.symmetric(horizontal: 4),
                  onPressed: enabled ? onChooseTexture : null,
                  child: LumitIcon(LumitIcons.still,
                      size: 12, colour: t.textMuted),
                ),
              ),
            ],
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Clip():
        if (value case BridgeEffectValue_Clip(:final field0)) {
          return _clipPicker(context, id, field0);
        }
        return Text('—', style: t.small);

      case BridgeParamKind_MaskPath(:final unset):
        if (value case BridgeEffectValue_MaskPath(:final field0)
            when ownerLayers.isNotEmpty) {
          return _maskPicker(context, id, field0, unset);
        }
        return Text('—', style: t.small);

      case BridgeParamKind_ColourName(:final role):
        if (value case BridgeEffectValue_Text(:final field0)) {
          return _colourNamePicker(context, id, role, field0);
        }
        return Text('—', style: t.small);

      case BridgeParamKind_Text():
        if (value case BridgeEffectValue_Text(:final field0)
            when param.id == 'parts') {
          return _partsPicker(context, id, field0);
        }
        if (value case BridgeEffectValue_Text(:final field0)) {
          return SizedBox(
            width: choiceCellWidth,
            child: _EffectTextField(
              key: ValueKey<String>('fx-text-$id-${param.id}'),
              text: field0,
              onCommit: (text) => _set(BridgeEffectValue.text(text)),
            ),
          );
        }
        return Text('—', style: t.small);

      case BridgeParamKind_File(:final filter, :final filterName):
        if (value case BridgeEffectValue_File(:final field0)) {
          final paths = field0.paths;
          // The row is the picker: click to choose a file through
          // the schema's own filter, and an unset row says so. It was a
          // bare label for a while — the parameter existed and nothing
          // in the panel could set it, which the owner found within the
          // hour. A set row grows a clear button, because a File value's
          // neutral state is "none" and there was no way back to it.
          return SizedBox(
            width: choiceCellWidth,
            child: Row(
              children: [
                Flexible(
                  child: LumitTooltip(
                    message:
                        paths.isEmpty ? l10n.chooseA(filterName) : paths.first,
                    child: HouseButton(
                      key: ValueKey<String>('fx-file-$id-${param.id}'),
                      onPressed: () async {
                        final path = filter.isEmpty
                            ? await pickFolder()
                            : await pickEffectInputFile(filter, filterName);
                        if (path == null) return;
                        _set(BridgeEffectValue.file(BridgeFileParam(
                          paths: [path],
                          index: const BridgeScalar.static_(0),
                        )));
                      },
                      child: Text(
                        paths.isEmpty
                            ? l10n.chooseEllipsis
                            : _basename(paths.first),
                        style: t.small,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                  ),
                ),
                if (paths.isNotEmpty)
                  LumitTooltip(
                    message: l10n.clear,
                    child: HouseButton(
                      key: ValueKey<String>('fx-file-clear-$id-${param.id}'),
                      onPressed: () => _set(BridgeEffectValue.file(
                          const BridgeFileParam(
                              paths: [], index: BridgeScalar.static_(0)))),
                      child: Text('×', style: t.small),
                    ),
                  ),
              ],
            ),
          );
        }
        return Text('—', style: t.small);
    }
  }

  /// A name from the project's OCIO config (docs/impl/ocio.md §6.6). The
  /// lists come from the summary `LumitUiState` already holds - refreshed on
  /// a document change, never asked for here - so the row costs no call. A
  /// name the loaded config no longer has stays listed, chosen, exactly as
  /// the Project panel's colour-space submenu keeps one: it is the user's
  /// statement about the layer, and a moved config must not silently edit it.
  Widget _colourNamePicker(BuildContext context, UuidValue id,
      BridgeColourNameRole role, String current) {
    final summary =
        Provider.of<LumitUiState>(context, listen: false).colourSummary;
    if (role == BridgeColourNameRole.config) {
      final t = ThemeScope.of(context).theme;
      return Text(
        summary.loaded && summary.name.isNotEmpty ? summary.name : l10n.fxNone,
        key: ValueKey<String>('fx-colour-name-$id-${param.id}'),
        style: t.small,
        overflow: TextOverflow.ellipsis,
      );
    }
    final names = switch (role) {
      BridgeColourNameRole.space => summary.spaces,
      BridgeColourNameRole.display => [
          for (final d in summary.displays) d.name
        ],
      BridgeColourNameRole.view => _viewsOffered(summary),
      BridgeColourNameRole.look => summary.looks,
      BridgeColourNameRole.config => const <String>[],
    };
    final options = <String>[
      '',
      ...names,
      if (current.isNotEmpty && !names.contains(current)) current,
    ];
    final unset =
        role == BridgeColourNameRole.space ? l10n.fxWorkingSpace : l10n.fxNone;
    // A name the config cannot make is listed and quiet, with its reason on
    // hover. A space is asked about as an input or as an output, whichever
    // this row is; a view is asked about under its display.
    final sibling = switch (siblings['display']) {
      BridgeEffectValue_Text(:final field0) => field0,
      _ => '',
    };
    String? refused(String name) => switch (role) {
          BridgeColourNameRole.space => colourItemProblem(
              summary,
              param.id.startsWith('output')
                  ? BridgeColourItem.output
                  : BridgeColourItem.input,
              name),
          BridgeColourNameRole.view when sibling.isNotEmpty =>
            colourItemProblem(summary, BridgeColourItem.view, name,
                display: sibling),
          BridgeColourNameRole.look =>
            colourItemProblem(summary, BridgeColourItem.look, name),
          _ => null,
        };
    return SizedBox(
      width: choiceCellWidth,
      child: BareDropdown<String>(
        key: ValueKey<String>('fx-colour-name-$id-${param.id}'),
        value: current,
        options: options,
        label: (name) => name.isEmpty ? unset : name,
        onChanged: (name) => _set(BridgeEffectValue.text(name)),
        disabledReason: (name) => name.isEmpty ? null : refused(name),
      ),
    );
  }

  List<String> _viewsOffered(BridgeColourSummary summary) {
    final display = switch (siblings['display']) {
      BridgeEffectValue_Text(:final field0) => field0,
      _ => '',
    };
    final out = <String>[];
    for (final d in summary.displays) {
      if (display.isNotEmpty && d.name != display) continue;
      for (final v in d.views) {
        if (!out.contains(v)) out.add(v);
      }
    }
    return out;
  }

  /// The layer this row's effect sits on, or null where it sits on no layer.
  ///
  /// An expression is evaluated about a particular layer — `time`, `cut_in`,
  /// `layer()` all mean something only relative to one — so the row has to say
  /// which, and the effect stack it was drawn from knows.
  ///
  /// **A node graph has no layers** (docs/impl/node-graph-comp.md §4.3), so a
  /// box's rows are drawn with an empty list and an owner nothing in it names.
  /// This used to throw there. Null instead, and the rows that need a layer
  /// draw the dash they already draw for a value they cannot show.
  LayerReference? get currentLayer => ownerLayers
      .where((i) => i.layer.internallayerId == ownerLayerId)
      .map((i) => i.layer)
      .firstOrNull;

  /// A number field for a scalar. A static value drags with live preview; an
  /// animated one shows the value under the playhead and a change writes it
  /// into the key sitting there — or plants one — never flattening the curve
  /// (docs/07 §4.3).
  Widget _scalarField(
    BuildContext context, {
    required BridgeScalar scalar,
    required int frame,
    required double sliderMin,
    required double sliderMax,
    required double? hardMin,
    required double? hardMax,
    required String keyName,
    required void Function(BridgeScalar) write,
    void Function()? setExpression,
    bool integer = false,
  }) {
    scalar = scalar.baseCurve;
    // The drag paces itself by the declared slider span, so a 0–1 parameter and
    // a 0–500 one both feel the same under the pointer. An integer row steps
    // whole numbers and never shows decimals (docs/08 §1.2's Int kind).
    final span = (sliderMax - sliderMin).abs();
    final speed = integer
        ? (span <= 40 ? 0.08 : span / 400)
        : (span <= 0 ? 0.5 : span / 200);
    double snap(num v) => integer ? v.roundToDouble() : v.toDouble();
    final resetTo = switch (defaultEffectValue(param.kind)) {
      BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)) =>
        field0,
      _ => null,
    };

    if (scalar case BridgeScalar_Keyframed()) {
      final sampled = sampledScalar(scalar, timeOfFrame(comp, frame));
      return SizedBox(
        width: valueCellWidth,
        child: KeyedValueField(
          fieldKey: ValueKey<String>('fx-float-$keyName'),
          resetTo: resetTo,
          value: sampled,
          min: hardMin ?? -1000000,
          max: hardMax ?? 1000000,
          speed: speed,
          onCommit: (v) =>
              write(scalarWithValueAt(scalar, snap(v), comp, frame)),
          onEnd: () => rowValueDrag.value = null,
          // A key under the playhead the moment the drag starts: it
          // holds the value already there, so nothing moves — and the drag
          // then has a key to carry in the graph.
          onStart: () {
            if (keysOfScalar(scalar)!.any((k) => comp.frameAtTime(time: k.time) == frame)) {
              return false;
            }
            write(scalarWithValueAt(scalar, sampled, comp, frame));
            return true;
          },
          // Each tick: the picture through the staged effect stack, and the
          // curve through the published drag — the same pair a
          // transform row's drag feeds.
          onLive: (v) {
            final written = scalarWithValueAt(scalar, snap(v), comp, frame);
            rowValueDrag.value = RowValueDrag(
              layer: ownerLayerId.toString(),
              effectId: effectId.toString(),
              paramId: param.id,
              frame: frame,
              value: snap(v),
              keys: (written as BridgeScalar_Keyframed).field0,
            );
          },
          onCancel: () {
            rowValueDrag.value = null;
            onCancelLive?.call();
          },
        ),
      );
    }

    return SizedBox(
      width: valueCellWidth,
      child: DragValueField(
        key: ValueKey<String>('fx-float-$keyName'),
        value: (scalar as BridgeScalar_Static).field0,
        // Typing may leave the slider's travel; only the hard bounds clamp
        // (docs/08 §1.2).
        min: hardMin ?? -1000000,
        max: hardMax ?? 1000000,
        speed: speed,
        decimals: integer ? 0 : 2,
        resetTo: resetTo,
        onChanged: (v) => write(BridgeScalar.static_(snap(v))),
        onChangeEnd: (v) => write(BridgeScalar.static_(snap(v))),
        onDragCancel: onCancelLive,
        setExpression: setExpression,
      ),
    );
  }

  Widget _partsPicker(BuildContext context, UuidValue id, String text) {
    final source = siblings['source'];
    final entry = source is BridgeEffectValue_Layer
        ? ownerLayers
            .where((l) => l.layer.internallayerId == source.field0)
            .firstOrNull
        : null;
    if (entry == null) return Text('—', style: ThemeScope.of(context).theme.small);
    return _PartsField(
      key: ValueKey<String>('fx-parts-$id-${entry.layer.internallayerId}'),
      arm: 'fx-$id-${param.id}',
      label: engineLabel(param.label),
      layer: entry.layer,
      layerName: entry.info.name,
      text: text,
      onLive: (parts) => _setLive(BridgeEffectValue.text(parts)),
      onCommit: (parts) => _set(BridgeEffectValue.text(parts)),
    );
  }

  /// The dropper beside a depth-of-field focal point, or null when this row is
  /// not one (docs/07 §6.1, docs/08 §3.22).
  ///
  /// It is offered on the `focus` parameter of an effect that carries a `depth`
  /// layer, and reads that layer **alone** — a depth pass is nearly always
  /// hidden, so what the composite shows at that pixel is not the number the
  /// effect uses. `depth_invert` is applied here, at the pick, so the value
  /// written is the one the parameter means; the caption and the committed
  /// number can never disagree.
  ///
  /// **A pick is a typed value, not a reset**. It takes `scalar` and
  /// writes through `scalarWithValueAt` for the same reason the colour swatch
  /// beside it does: a keyed Focus takes a key at the playhead, and a static one
  /// stays static. Writing a bare static here flattened the curve — every
  /// keyframe on the focal distance gone, for the gesture that was meant to set
  /// one of them.
  Widget? _depthDropper(BuildContext context, UuidValue id, BridgeScalar scalar,
      int frame, double? hardMin, double? hardMax) {
    if (param.id != 'focus') return null;
    if (siblings['depth'] case BridgeEffectValue_Layer(:final field0)
        when field0 != null) {
      final entry = ownerLayers
          .where((l) => l.layer.internallayerId == field0)
          .firstOrNull;
      if (entry == null) return null;
      final invert = switch (siblings['depth_invert']) {
        BridgeEffectValue_Bool(:final field0) => field0,
        _ => false,
      };
      // The value the pick would write, wherever the pointer is now: shared by
      // the previews and the one commit, so what is watched and what lands can
      // never be two different numbers.
      BridgeEffectValue focus(DropperSample sample) {
        final d = invert ? 1 - sample.depth : sample.depth;
        final low = hardMin ?? 0, high = hardMax ?? 1;
        return BridgeEffectValue.float(
            scalarWithValueAt(scalar, d.clamp(low, high), comp, frame));
      }

      final before = value;
      return DropperButton(
        id: 'fx-$id-${param.id}',
        tip: l10n.tipPickFocalPoint,
        arm: (ui) => ui.armDropper(DropperArm(
          id: 'fx-$id-${param.id}',
          reads: DropperReads.depth,
          label: engineLabel(param.label),
          sampleLayer: entry.layer,
          sampleLayerName: entry.info.name,
          onPreview: (sample) => _setLive(focus(sample)),
          onPick: (sample) => _set(focus(sample)),
          onRevert: () {
            if (before != null) _setLive(before);
            EffectStackEditor.abandon();
          },
        )),
      );
    }
    return null;
  }

  /// A closed range: the track and thumb, with the number beside it
  /// (docs/08 §1.2).
  ///
  /// The same shape the angle row has, and for the same reason — the track is a
  /// second grip on one value, not a second control, so it sits beside the
  /// number rather than under it. `min`/`max` are the travel *and* the hard
  /// bound, which is what makes the range closed: there is no picture either
  /// side of a wipe's Completion, so nothing may be typed past its ends either.
  Widget _sliderControl(
    BuildContext context, {
    required BridgeScalar scalar,
    required int frame,
    required double min,
    required double max,
    required String keyName,
    bool log = false,
  }) {
    final animated = scalar is! BridgeScalar_Static;
    final shown = animated
        ? sampledScalar(scalar, timeOfFrame(comp, frame))
        : scalar.field0;

    void write(double v) {
      final clamped = v.clamp(min, max).toDouble();
      _set(BridgeEffectValue.float(animated
          ? scalarWithValueAt(scalar, clamped, comp, frame)
          : BridgeScalar.static_(clamped)));
    }

    BridgeEffectValue live(double travel) {
      final v = log ? logSliderValue(travel, min, max) : travel;
      final clamped = v.clamp(min, max).toDouble();
      return BridgeEffectValue.float(animated
          ? scalarWithValueAt(scalar, clamped, comp, frame)
          : BridgeScalar.static_(clamped));
    }

    final field = _scalarField(
      context,
      scalar: scalar,
      frame: frame,
      sliderMin: min,
      sliderMax: max,
      hardMin: min,
      hardMax: max,
      keyName: keyName,
      write: (s) => _set(BridgeEffectValue.float(s)),
      setExpression: currentLayer == null
          ? null
          : () {
              final sampled = sampleScalarWithContext(
                  scalar: scalar,
                  time: timeOfFrame(comp, frame),
                  layer: currentLayer!);
              _set(BridgeEffectValue.float(BridgeScalar.expression(
                  sampled.toString(), newExpressionLanguage(context))));
            },
    );

    // The track is a setting (Settings, Interface, Range sliders): off, the
    // number stands alone and the row is as wide as every other row. Read
    // here rather than in a panel so all three hosts of this row agree; the
    // panels already rebuild their rows when the workspace notifies.
    final rangeSliders = Provider.of<LumitUiState>(context, listen: false)
        .workspace
        .interface
        .rangeSliders;
    if (!rangeSliders || !sliderTrack) return field;

    Widget both(double width) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        field,
        const SizedBox(width: 6),
        HouseSlider(
          key: ValueKey<String>('fx-slider-$keyName'),
          // A logarithmic row drags over its **travel**, 0 to 1, and the value
          // is read off the curve; the number field beside it is untouched,
          // because a frequency is still a frequency.
          value: log
              ? logSliderTravel(shown, min, max)
              : shown.clamp(min, max).toDouble(),
          min: log ? 0.0 : min,
          max: log ? 1.0 : max,
          showValue: false,
          width: width,
          commitOnRelease: true,
          onChangeLive: animated && onCancelLive == null
              ? null
              : (v) => ValueEditScope.through(
                  context, false, () => _setLive(live(v))),
          onChangeCancel: onCancelLive,
          onCancel: onCancelLive ?? EffectStackEditor.abandon,
          onChanged: (v) => ValueEditScope.through(context, false,
              () => write(log ? logSliderValue(v, min, max) : v)),
        ),
      ],
    );
    return LayoutBuilder(builder: (context, box) {
      final room = box.maxWidth - valueCellWidth - 6;
      return room < 60 ? field : both(math.min(room, 78));
    });
  }

  /// A number in degrees with the dial under it (docs/07 §6).
  ///
  /// The dial drags live and commits on release, exactly as the number does, so
  /// the two are interchangeable. It is unbounded in both: an angle animates
  /// through full turns rather than wrapping, and a keyframe pair that wrapped
  /// would spin backwards through the whole circle on the way to the next key.
  Widget _angleControl(
    BuildContext context, {
    required BridgeScalar scalar,
    required int frame,
    required double step,
    required String keyName,
  }) {
    final animated = scalar is! BridgeScalar_Static;
    final shown = animated
        ? sampledScalar(scalar, timeOfFrame(comp, frame))
        : scalar.field0;

    void write(double v) {
      final next = animated
          ? scalarWithValueAt(scalar, v, comp, frame)
          : BridgeScalar.static_(v);
      _set(BridgeEffectValue.float(next));
    }

    final setExpression = animated || currentLayer == null
        ? null
        : () => _set(BridgeEffectValue.float(BridgeScalar.expression(
            shown.toString(), newExpressionLanguage(context))));
    final fields = TurnsAndDegreesField(
      keyName: keyName,
      degrees: shown,
      enabled: !_off,
      onCommit: write,
      setExpression: setExpression,
    );
    if (!sliderTrack) return fields;
    final dial = fxRowHeight(ThemeScope.of(context).theme);
    // Turns, degrees and dial on one row. The dial is a second grip on the
    // same value, not a second control, so it sits beside the numbers rather
    // than under them: a two-storey row is taller than every other row in the
    // panel and reads as two settings. Being the second grip, it is the one
    // that goes when the column has no room for it, and narrower still the
    // turns fold into one box for the whole angle.
    return LayoutBuilder(
      builder: (context, box) => box.maxWidth < TurnsAndDegreesField.width
          ? SizedBox(
              width: valueCellWidth,
              child: DragValueField(
                key: ValueKey<String>('angle-whole-$keyName'),
                value: shown,
                min: -1000000,
                max: 1000000,
                decimals: 1,
                suffix: '°',
                onChanged: (v) => write(v.toDouble()),
                onChangeEnd: (v) => write(v.toDouble()),
                setExpression: setExpression,
              ),
            )
          // One Row whether the dial fits or not, with the numbers always its
          // first child. The first drag off the default brings in the reset
          // arrow, which can take the dial's room; swapping the Row for the
          // bare numbers then rebuilt them mid-drag and dropped the drag.
          : Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                fields,
                if (box.maxWidth >= TurnsAndDegreesField.width + 6 + dial) ...[
                  const SizedBox(width: 6),
                  AngleDial(
                    key: ValueKey<String>('fx-dial-$keyName'),
                    size: dial,
                    degrees: shown,
                    step: step,
                    enabled: !_off,
                    // A dial drag is a drag like any other: preview each
                    // tick, commit the release. On a curve there is no live
                    // preview, for the same reason the numbers have none: the
                    // value being previewed is not the one that will be
                    // stored.
                    onChanged: (v) => animated
                        ? null
                        : ValueEditScope.through(
                            context,
                            false,
                            () => _setLive(BridgeEffectValue.float(
                                BridgeScalar.static_(v)))),
                    onChangeEnd: (v) => ValueEditScope.through(
                        context, false, () => write(v)),
                    onCancel: EffectStackEditor.abandon,
                  ),
                ],
              ],
            ),
    );
  }

  /// A colour swatch. The four channels animate independently in the model, so a
  /// swatch edit writes all four statics at once; an animated channel is left
  /// alone for the same reason a scalar is.
  Widget _colourSwatch(BuildContext context, UuidValue id, BridgeColour colour,
      double min, double max, int frame) {
    // **The channel as it reads under the playhead**, keyed or not.
    // The swatch used to say the word `animated` and stand down, the way a
    // number field never did — so a colour with keys on it could be looked at
    // and not changed, which is half of "keyframe a colour" missing.
    double chan(BridgeScalar s) => sampledScalar(s, timeOfFrame(comp, frame));
    final t = ThemeScope.of(context).theme;
    final owner = currentLayer;
    final worked = owner != null &&
            [colour.r, colour.g, colour.b, colour.a]
                .any((s) => s is! BridgeScalar_Static)
        ? _colourShown(context, owner, colour, timeOfFrame(comp, frame))
        : null;
    final now = PickedColour(worked?[0] ?? chan(colour.r),
        worked?[1] ?? chan(colour.g), worked?[2] ?? chan(colour.b));
    final held = [colour.r, colour.g, colour.b, colour.a].any(_bareExpression);

    final shown = now.onScreen.clipped;
    final linked =
        owner != null && colourLinked(context, owner, id, param.id);

    // The value written for a picked colour: the three channels clamped to the
    // parameter's declared range, with alpha left alone.
    //
    // **A keyed channel takes a key at the playhead** rather than being
    // flattened back to a static — `scalarWithValueAt` is the same call an
    // animated number's field makes for the same reason, and it is what turns
    // "move the playhead and change the colour" into a second key rather than
    // into the loss of the first.
    BridgeEffectValue valueOf(PickedColour picked) {
      double clamp(double v) => v < min ? min : (v > max ? max : v);
      BridgeScalar at(BridgeScalar was, double v) =>
          scalarWithValueAt(was, clamp(v), comp, frame);
      return BridgeEffectValue.colour(BridgeColour(
        r: at(colour.r, picked.r),
        g: at(colour.g, picked.g),
        b: at(colour.b, picked.b),
        a: colour.a,
      ));
    }

    return SizedBox(
      width: valueCellWidth + 22,
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Inert(
            inert: held,
            child: ColourPickerTap(
              key: ValueKey<String>('fx-colour-$id-${param.id}'),
              initial: now,
              scale: ColourScale.unit,
              min: min,
              max: max,
              linear: true,
              onPreview: (picked) => _setLive(valueOf(picked)),
              onPicked: (picked) => _set(valueOf(picked)),
              child: HoverMark(
                swells: true,
                builder: (context, lit) => Container(
                  width: colourSwatchWidth,
                  height: 18,
                  decoration: BoxDecoration(
                    color: shown,
                    borderRadius: BorderRadius.circular(t.tokens.rSm),
                    border: Border.all(
                        color: swatchEdge(
                            ThemeScope.of(context).theme, 0.7 * lit)),
                  ),
                  child: linked ? PaletteMark(on: shown, theme: t) : null,
                ),
              ),
            ),
          ),
          const SizedBox(width: colourSwatchGap),
          // The dropper: lift this colour off the picture instead of choosing
          // it (docs/07 §6.1). **Dragging sweeps it**: the parameter
          // takes the colour under the pointer as it travels, previewed the
          // whole way, and the release is the one edit.
          Inert(
            inert: held,
            child: Builder(
              builder: (context) => DropperButton(
              id: 'fx-$id-${param.id}',
              tip: l10n.tipSampleFromViewer,
              arm: (ui) => ui.armDropper(DropperArm(
                id: 'fx-$id-${param.id}',
                reads: DropperReads.colour,
                label: engineLabel(param.label),
                onPreview: (sample) => ValueEditScope.through(
                    context,
                    true,
                    () => _setLive(valueOf(
                        PickedColour(sample.r, sample.g, sample.b)))),
                onPick: (sample) =>
                    ValueEditScope.through(
                        context,
                        true,
                        () => _set(valueOf(
                            PickedColour(sample.r, sample.g, sample.b)))),
                onRevert: () {
                  _setLive(BridgeEffectValue.colour(colour));
                  EffectStackEditor.abandon();
                },
              )),
            )),
          ),
        ],
      ),
    );
  }

  /// A picker over the comp's other layers, with None. An unset or dangling
  /// reference is a labelled no-op engine-side, never a fault, so None is a
  /// first-class choice rather than an error state.
  ///
  /// **A sound row offers every layer**. A parameter named `audio` is
  /// measuring sound, not sampling a picture, so the list is not filtered to
  /// the layers that draw: a music clip is audio-only, and the picture filter
  /// left it out of the one picker in the catalogue that exists to point at
  /// it. What an unset row *means* is the Source row's business now
  /// (docs/impl/audio-nodes.md §3), so the empty entry reads None here as it
  /// does everywhere else.
  ///
  /// **Lazy, and it has to be**: the options are built when the menu
  /// opens, so they can name every layer and ask which of them has a picture
  /// without either crossing the bridge on a rebuild or probing a
  /// container with FFmpeg while drawing a row.
  Widget _layerPicker(BuildContext context, UuidValue id, UuidValue? current) {
    final sound = param.id == 'audio';
    final owner = ownerLayers
        .where((e) => e.layer.internallayerId == ownerLayerId)
        .firstOrNull;
    final graphPicture = param.id != 'matte' &&
        owner != null &&
        (owner.info.effects.any((e) => e.id == id && e.name == 'node_graph') ||
            owner.info.clips.any((clip) =>
                clip.effects.any((e) => e.id == id && e.name == 'node_graph')));
    final media = context.read<LumitUiState>().model.media;
    return SizedBox(
      width: riders.isEmpty ? choiceCellWidth : null,
      child: LayerPicker(
        key: ValueKey<String>('fx-layer-$id-${param.id}'),
        clips: graphPicture
            ? (l) =>
                l.layer.internallayerId != ownerLayerId && media.hasPicture(l)
            : null,
        layers: ownerLayers,
        value: current,
        empty: l10n.none,
        missing: l10n.missingLayer,
        // The layer the effect is on says so, so "everything below" is
        // readable on an adjustment layer rather than an unexplained
        // self-reference.
        name: (l) => l.layer.internallayerId == ownerLayerId
            ? l10n.thisLayerSuffix(l.info.name)
            : l.info.name,
        // A layer-valued parameter samples a *picture*, so a layer with
        // none (a camera, an audio-only clip) is not offered.
        //
        // The layer the effect is ON is always offered, picture or not:
        // picking it does not re-render that layer, it reads
        // the effect's own input at its point in the stack. That is the
        // whole point on an **adjustment layer** — which has no picture
        // of its own, and whose input is the composite of everything
        // below it. A Lens flare added to one starts here.
        //
        // A row called camera is the other way about: only cameras.
        offered: (l) => switch (param.id) {
          'camera' => l.info.kind == BridgeLayerKind.camera,
          'motion_path_layer' => true,
          'hug_surface' => l.info.kind == BridgeLayerKind.model,
          _ => sound ||
              l.layer.internallayerId == ownerLayerId ||
              media.hasPicture(l),
        },
        onChanged: (picked) => ValueEditScope.through(
            context, true, () => _set(BridgeEffectValue.layer(picked))),
      ),
    );
  }


  /// The clips of the layer this effect's own Layer row names, by name and
  /// start (docs/impl/audio-nodes.md §3).
  ///
  /// A clip belongs to a layer, so the list is that layer's and no other's:
  /// a row cannot reach across and name a clip somewhere else. The clips come
  /// out of the read model the panel already holds, exactly as the mask
  /// picker's masks do, so the row costs no bridge call on a rebuild.
  ///
  /// **No layer, no clips.** While the Layer row above is unset the picker
  /// says so rather than offering an empty list, because an empty list reads
  /// as a layer that has no clips on it.
  Widget _clipPicker(BuildContext context, UuidValue id, UuidValue? current) {
    // The Layer row this one hangs under: the effect's own layer reference,
    // which on Audio level is its Audio row. A matte is skipped, being a
    // reference about the picture rather than about the sound.
    UuidValue? chosenLayer;
    for (final sibling in siblings.entries) {
      if (sibling.key == 'matte') continue;
      if (sibling.value case BridgeEffectValue_Layer(:final field0)
          when field0 != null) {
        chosenLayer = field0;
        break;
      }
    }
    final clips = chosenLayer == null
        ? const <BridgeClip>[]
        : (ownerLayers
                .where((l) => l.layer.internallayerId == chosenLayer)
                .map((l) => l.info.clips)
                .firstOrNull ??
            const <BridgeClip>[]);
    // What it plays and where it starts, so two takes of one file on the same
    // layer are still two entries. The frame is data rather than a phrase, as
    // the layer picker's own numbering is.
    String named(BridgeClip c) => '${c.sourceName} · ${c.startFrame}';
    return SizedBox(
      width: choiceCellWidth,
      child: BareLazyDropdown<UuidValue?>(
        key: ValueKey<String>('fx-clip-$id-${param.id}'),
        value: current,
        label: chosenLayer == null
            ? l10n.fxClipNoLayer
            : current == null
                ? l10n.none
                : (clips.where((c) => c.id == current).map(named).firstOrNull ??
                    l10n.missingClip),
        options: () => [
          if (chosenLayer == null)
            (null, l10n.fxClipNoLayer)
          else ...[
            (null, l10n.none),
            for (final c in clips) (c.id, named(c)),
          ],
        ],
        onChanged: (picked) => _set(BridgeEffectValue.clip(picked)),
      ),
    );
  }

  /// The masks of the layer this effect sits on, by name.
  ///
  /// An effect that walks a shape reads one of *this layer's* masks — a mask
  /// belongs to the layer it was drawn on — so the list comes from the owner's
  /// own entry in the read model the panel already holds. No call crosses the
  /// bridge to build it: this runs on every rebuild, and the budget test counts
  /// zero.
  ///
  /// What the unset entry says is the engine's answer: most rows that take a
  /// path come to the layer's first mask, and some come to nothing. A layer
  /// with no masks yet still shows it — that is the honest reading of an effect
  /// dropped on before the shape is drawn.
  Widget _maskPicker(BuildContext context, UuidValue id, UuidValue? current,
      BridgeUnsetMask unset) {
    final unsetWord = switch (unset) {
      BridgeUnsetMask.firstMask => l10n.firstMask,
      BridgeUnsetMask.firstPath => l10n.fxFirstPath,
      BridgeUnsetMask.nothing => l10n.none,
    };
    final masks = ownerLayers
            .where((l) => l.layer.internallayerId == ownerLayerId)
            .map((l) => l.info.masks)
            .firstOrNull ??
        const <BridgeMask>[];
    return SizedBox(
      width: choiceCellWidth,
      child: BareLazyDropdown<UuidValue?>(
        key: ValueKey<String>('fx-mask-$id-${param.id}'),
        value: current,
        label: current == null
            ? unsetWord
            : (masks
                    .where((m) => m.id == current)
                    .map((m) => m.name)
                    .firstOrNull ??
                l10n.missingMask),
        options: () => [
          (null, unsetWord),
          // Every mask, including one in None mode: that mode is "geometry
          // only, gates nothing", which is exactly the mask somebody draws
          // *for* an effect to walk.
          for (final m in masks) (m.id, m.name),
        ],
        onChanged: (picked) => _set(BridgeEffectValue.maskPath(picked)),
      ),
    );
  }

  /// The row's control with its [riders] beside it — the uniform Matte row
  /// (picker, Channel, Invert), which every effect has and which
  /// the two that owned the idea first (Depth of field's depth pass, the Lens
  /// flare's source matte) share, and the Mix row with its Blend.
  /// Without riders this is the control alone.
  ///
  /// A switch's word is drawn here rather than in the name column because the
  /// name column already holds this row's word. Two controls on one row need
  /// two labels, and the second one goes where the second control is. A choice
  /// says its own value, and a one-word tooltip names it.
  Widget _withRiders(LumitTheme t, UuidValue id, Widget control) {
    if (riders.isEmpty) return control;
    // Below this width the riders' words start eliding into "Nor…"; a value
    // nobody can read is worse than a second line, so the riders drop onto
    // one of their own instead (still inside the control column, so the
    // fixed label edge holds).
    const wrapBelow = 230.0;
    return LayoutBuilder(builder: (context, constraints) {
      // A second line only exists where the host can grow to hold it: the
      // Effect controls' rows size to their content, but a Timeline fold-out
      // row is a fixed lane height, and a wrapped line there is 20px of
      // invisible overflow. In a fixed row the riders stay on the one line
      // and elide instead — "Nor…" can at least be hovered; a clipped second
      // line cannot be seen at all.
      final canGrow =
          !constraints.hasBoundedHeight || constraints.maxHeight >= 44;
      // **Nothing is cut short to keep a share free.** Flex shares cap each
      // part whether or not its neighbours use theirs, which is how a row
      // with room in it came to read "Nor…", "Lu…" and "Inv…". So the parts
      // take their own widths in turn, each under a ceiling, and one part is
      // left flexible to have the rest:
      // - a switch's word, up to three tenths of the room;
      // - beside a number, the choice, with the well giving up to eleven
      //   pixels for it so "Normal" is read whole;
      // - beside a picker with a choice, the picker up to half the room,
      //   and the choice has what is left.
      // [room] is the row less its gaps and the switch's own box. Null where
      // the row has no width to measure, and the parts share as they used to.
      final room = constraints.maxWidth.isFinite
          ? math.max(
              0.0,
              constraints.maxWidth -
                  riders.fold(
                      0.0,
                      (taken, r) =>
                          taken +
                          (r.$1.kind is BridgeParamKind_Bool ? 26 : 6)))
          : null;
      final beside = riders.any((r) => r.$1.kind is BridgeParamKind_Choice);
      final picker = param.kind is BridgeParamKind_Layer && beside;
      final wrapped = constraints.maxWidth < wrapBelow && canGrow;
      // Each rider lays its own parts straight into the row: a switch keeps
      // its box at full size and only its word gives, where a nested row
      // would have shared the room evenly and starved the box first.
      final riderRow = [
        for (final (p, v) in riders) ...[
          const SizedBox(width: 6),
          ..._rider(
            t,
            id,
            p,
            v,
            wordCeiling: room == null ? null : room * 0.3,
            // Never under twenty, so at the panel's floor there is still a
            // button to press even with no room left for its word.
            choiceCeiling: room == null || picker
                ? null
                : wrapped
                    ? room
                    : math.max(20.0, room - valueCellWidth - 2),
          ),
        ],
      ];
      if (!wrapped) {
        return Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (room != null && picker)
              ConstrainedBox(
                constraints: BoxConstraints(maxWidth: room * 0.5),
                child: control,
              )
            else
              Flexible(child: control),
            ...riderRow,
          ],
        );
      }
      return Padding(
        padding: const EdgeInsets.symmetric(vertical: 2),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            control,
            const SizedBox(height: 2),
            Row(mainAxisSize: MainAxisSize.min, children: [
              ...riderRow,
            ]),
          ],
        ),
      );
    });
  }

  /// [wordCeiling] and [choiceCeiling] are how wide a switch's word and a
  /// choice may run at their own widths. Null, the part shares the row
  /// instead, which is all it can do where the row has no width to measure.
  List<Widget> _rider(
      LumitTheme t, UuidValue id, BridgeParamInfo p, BridgeEffectValue? v,
      {double? wordCeiling, double? choiceCeiling}) {
    if (p.kind is BridgeParamKind_Action) {
      return [
        ValueListenableBuilder<Set<UuidValue>>(
          valueListenable: bakesRunning,
          builder: (context, running, _) => HouseButton(
            key: ValueKey<String>('fx-action-$id-${p.id}'),
            small: true,
            onPressed: onAction == null || !running.contains(id)
                ? null
                : () => onAction!(id, p.id),
            child: Text(
              engineLabel(p.label),
              style: running.contains(id)
                  ? t.body
                  : t.body.copyWith(color: t.textDisabled),
            ),
          ),
        ),
      ];
    }
    // The key a row of its own would have drawn under: the control moved
    // house, it did not become a different control.
    switch (p.kind) {
      case BridgeParamKind_Bool():
        final on = switch (v) {
          BridgeEffectValue_Bool(:final field0) => field0,
          _ => false,
        };
        final word = Text(
          engineLabel(p.label),
          style: t.mono.copyWith(fontSize: 10, color: t.textMuted),
          overflow: TextOverflow.ellipsis,
        );
        return [
          HouseCheckbox(
            key: ValueKey<String>('fx-bool-$id-${p.id}'),
            value: on,
            onChanged: (next) =>
                onWrite(effectId, p.id, BridgeEffectValue.bool(next)),
          ),
          const SizedBox(width: 6),
          wordCeiling == null
              ? Flexible(child: word)
              : ConstrainedBox(
                  constraints: BoxConstraints(maxWidth: wordCeiling),
                  child: word,
                ),
        ];
      case BridgeParamKind_Choice(:final options):
        final index = switch (v) {
          BridgeEffectValue_Choice(:final field0)
              when field0 < options.length =>
            field0.toInt(),
          _ => 0,
        };
        final choice = LumitTooltip(
          message: engineLabel(p.label),
          child: BareDropdown<int>(
            key: ValueKey<String>('fx-choice-$id-${p.id}'),
            value: index,
            options: [for (var i = 0; i < options.length; i++) i],
            label: (i) => engineLabel(options[i]),
            onChanged: (i) =>
                onWrite(effectId, p.id, BridgeEffectValue.choice(i)),
          ),
        );
        return [
          choiceCeiling == null
              ? Flexible(child: choice)
              : ConstrainedBox(
                  constraints: BoxConstraints(maxWidth: choiceCeiling),
                  child: choice,
                ),
        ];
      default:
        return const [];
    }
  }
}

/// Two `_x`/`_y` Float parameters as ONE point row (docs/07 §6.1): the pair
/// convention the Lens flare's light and Radial blur's centre follow. One
/// label (the shared stem), one stopwatch carrying both channels — the
/// Position-row shape — two value fields, and for %-of-frame pairs a
/// position dropper that picks the point off the Viewer.
class EffectPointRowFrb extends StatelessWidget {
  final bool isPoint;
  final UuidValue effectId;
  final BridgeParamInfo xParam;
  final BridgeParamInfo yParam;
  final BridgeEffectValue? xValue;
  final BridgeEffectValue? yValue;
  final CompositionReference comp;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onWrite;
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onLive;

  /// Write several of this effect's parameters as **one op**, for the chain's
  /// proportional write: two [onWrite] calls are two undo steps, and a gesture
  /// that moved one well is one edit. Null where the caller has no stack to
  /// commit through — the Graph panel's driver boxes, which never chain.
  final void Function(UuidValue effect, Map<String, BridgeEffectValue> values)?
      onWritePair;

  final bool twoColumn;

  final bool enabled;

  /// Whether the two are **chained**: dragging or typing one scales
  /// the other by the same factor. The document holds which pairs are tied
  /// ([BridgeEffectInstanceInfo.linkedPairs]); the scaling itself is done here
  /// while the gesture is live, and deliberately not in the model.
  final bool linked;

  /// Tie or untie the pair. Null where nothing can write — the Timeline's
  /// fold-out today — which is what makes the chain absent rather than dead.
  final VoidCallback? onToggleLink;

  /// Whether a well offers Set expression. Off where the effect sits on no
  /// layer, a node graph's box, since an expression is worked out about one.
  final bool canSetExpression;

  /// The layer the effect is on, for the row's way to the graph. Null on a node
  /// graph's box, which has none.
  final UuidValue? ownerLayerId;

  /// The point as a control can name it, both rows as one. Null where the
  /// engine cannot.
  final BridgeRowRef? controlRow;

  final String? rowPath;
  const EffectPointRowFrb({
    super.key,
    this.rowPath,
    this.ownerLayerId,
    this.controlRow,
    required this.isPoint,
    required this.effectId,
    required this.xParam,
    required this.yParam,
    required this.xValue,
    required this.yValue,
    required this.comp,
    required this.playheadFrame,
    required this.onSeek,
    required this.onWrite,
    required this.onLive,
    this.onWritePair,
    this.twoColumn = false,
    this.enabled = true,
    this.linked = false,
    this.onToggleLink,
    this.canSetExpression = false,
  });

  /// Whether the pair takes the **position dropper**, and in what unit a pick
  /// writes — read off the declaration, never off the parameter's id.
  ///
  /// `null` is no dropper. `Px` writes the layer's own pixels (fraction × its
  /// frame), or comp pixels where the effect has no layer box on the picture
  /// (fraction × comp size, read at CLICK time, never in a rebuild).
  /// `Percent` writes fraction × 100, of the same frame. Every
  /// other unit gets no crosshair: a point picked off the picture is a
  /// *position*, and no arrangement of degrees or seconds is one.
  ///
  /// This replaced a Dart map from parameter id to "pixels or per cent", which
  /// could not tell Radial blur's per-cent `centre_x` from the dozen effects
  /// whose `centre_x` is px@comp — so all of them wrote per cent.
  bool? get _pickPixels => switch (xParam.unit) {
        _ when !isPoint => null,
        BridgeUnit.px => true,
        BridgeUnit.percent => false,
        _ => null,
      };

  BridgeScalar? _scalar(BridgeEffectValue? v) => switch (v) {
        BridgeEffectValue_Float(:final field0) => field0,
        _ => null,
      };

  @override
  Widget build(BuildContext context) {
    final playhead =
        rowPlayhead(context);
    // Still on both axes: nothing here follows a scrub. See the note on
    // `EffectParamRowFrb.build`.
    final x=_scalar(xValue);
    final y=_scalar(yValue);
    final child=x is BridgeScalar_Static && y is BridgeScalar_Static
        ? _build(context,playhead.value)
        : ValueListenableBuilder<int>(valueListenable:playhead,
          builder:(context,frame,_)=>_build(context,frame));
    if(!twoColumn || !enabled || ownerLayerId==null || x==null || y==null)return child;
    final path=rowPath ?? ParamRowPath.of(context) ?? "${effectPath('$ownerLayerId','$effectId')}/${xParam.id}";
    return effectAnimationRows(context,child,path,comp,[x,y],onSeek,
        ()=>context.read<LumitUiState>().model.refreshIfMoved(),
        components:linked? const {}:{path:'X',"${path.substring(0,path.lastIndexOf('/'))}/${yParam.id}":'Y'});
  }

  void _altExpression(BuildContext context, BridgeScalar sx, BridgeScalar sy) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final id = ownerLayerId;
    final owner = id == null ? null : ui.model.byId(id)?.layer;
    final box = context.findRenderObject();
    if (owner == null || box is! RenderBox || !box.attached) return;
    final over = box.localToGlobal(Offset.zero) & box.size;
    final time = timeOfFrame(comp, rowPlayhead(context).value);
    void open(BridgeParamInfo half, BridgeScalar held) {
      final fresh = held is! BridgeScalar_Expression;
      BridgeExpressionRow rowOf(BridgeParamInfo p) =>
          BridgeExpressionRow.effect(effect: effectId, param: p.id);
      BridgeScalar heldOf(BridgeParamInfo p) => p == xParam ? sx : sy;
      void write(BridgeScalar Function(BridgeParamInfo p) of,
          {bool live = false}) {
        final halves = linked ? [xParam, yParam] : [half];
        final values = {
          for (final p in halves) p.id: BridgeEffectValue.float(of(p)),
        };
        if (!live && values.length == 2 && onWritePair != null) {
          return onWritePair!(effectId, values);
        }
        values.forEach((p, v) => (live ? onLive : onWrite)(effectId, p, v));
      }

      showExpressionEditor(
        context: context,
        over: over,
        value: held is BridgeScalar_Expression
            ? held
            : BridgeScalar_Expression(
                linked
                    ? '[${sampledScalar(sx, time)}, ${sampledScalar(sy, time)}]'
                    : sampledScalar(held, time).toString(),
                newExpressionLanguage(context)),
        fresh: fresh,
        held: held,
        comp: comp,
        layer: owner,
        row: rowOf(half),
        onLive: fresh ? null : (draft) => write((_) => draft, live: true),
        onRemove: !linked
            ? null
            : () {
                if (fresh) return;
                write((p) => switch (heldOf(p)) {
                      final BridgeScalar_Expression e => expressionTakenOff(
                          e,
                          sampleScalarWithContext(
                              scalar: e,
                              time: time,
                              layer: owner,
                              row: rowOf(p))),
                      final other => other,
                    });
              },
        onConvert: !linked
            ? null
            : (draft) {
                final keys = {
                  for (final p in [xParam, yParam])
                    p: expressionAsKeys(ui,
                        expression: draft,
                        comp: comp,
                        layer: owner,
                        held: heldOf(p),
                        row: rowOf(p)),
                };
                if (keys.values.every((k) => k != null)) {
                  write((p) => keys[p]!);
                }
              },
        onCommit: (next) {
          if (fresh && next is! BridgeScalar_Expression) return;
          write((_) => next);
        },
      );
    }

    if (linked) {
      final y = sx is! BridgeScalar_Expression && sy is BridgeScalar_Expression;
      open(y ? yParam : xParam, y ? sy : sx);
      return;
    }
    showMenuAt<void>(
      context: context,
      position: over.topLeft,
      width: 110,
      rows: (close) => [
        for (final (i, (half, held)) in [(xParam, sx), (yParam, sy)].indexed)
          MenuRow(
            key: ValueKey<String>('alt-expression-$i'),
            onPressed: () {
              close(null);
              open(half, held);
            },
            child: MenuLabel(axisName(i)),
          ),
      ],
    );
  }

  Widget _build(BuildContext context, int frame) {
    final t = ThemeScope.of(context).theme;
    final id = effectId;
    final sx = _scalar(xValue)?.baseCurve;
    final sy = _scalar(yValue)?.baseCurve;
    final stem = pointStem(xParam.label);

    // Both halves as one op where the caller can commit one, so a point moved
    // is one undo step and not one per axis.
    void writeBoth(BridgeEffectValue x, BridgeEffectValue y) {
      if (onWritePair != null) {
        onWritePair!(id, {xParam.id: x, yParam.id: y});
        return;
      }
      onWrite(id, xParam.id, x);
      onWrite(id, yParam.id, y);
    }

    final keyframes = (sx == null || sy == null)
        ? null
        : KeyframeControlsFrb(
            scalars: [sx, sy],
            comp: comp,
            onSeek: onSeek,
            onExpression: canSetExpression
                ? () => _altExpression(context, sx, sy)
                : null,
            rowKey: '$id-${xParam.id}-pair',
            fixedColumns: twoColumn,
            navigatorApart: !twoColumn,
            onWrite: (next) {
              if (next.length == 2) {
                writeBoth(BridgeEffectValue.float(next[0]),
                    BridgeEffectValue.float(next[1]));
              }
            },
          );

    final words = Text(
      t.propertyCase(stem),
      style: enabled ? t.body : t.body.copyWith(color: t.textDisabled),
      overflow: TextOverflow.ellipsis,
    );
    final Widget label = controlRow == null
        ? words
        : Row(mainAxisSize: MainAxisSize.min, children: [Flexible(child: words), ControlMark(controlRow)]);

    Widget greyed(Widget child) =>
        enabled ? child : Inert(inert: true, child: Dimmed(child: child));

    // **The chain, while it is on.** Scaling the sibling is UI-time
    // arithmetic for the life of the gesture — the document's business is only
    // *which* pairs are tied, so nothing below reaches the engine
    // except the two writes it would have made anyway.
    //
    // The factor comes off the well being dragged: `next / before`, where
    // *before* is the number that well is showing — its static value, or what
    // its curve reads at the playhead. A value of **nought** has no factor at
    // all — every number is nought times something — so a pair dragged off
    // zero separates instead of staying stuck there.
    //
    // A **keyed** sibling of a static well scales whole: every keyframe's
    // value times the factor, each key keeping its time, its interpolation
    // and its eased shape, which is the same arithmetic `scale_property` does
    // engine-side ([scaledScalar]). Once the well is keyed too, its edit is a
    // key at the playhead, so the sibling takes a key there as well, at the
    // ratio the pair reads on that frame. Stretching its whole curve instead
    // left the two halves agreeing at the playhead and nowhere else.
    void writeChannel(BridgeParamInfo param, double next,
        {required bool live}) {
      final scalar = param.id == xParam.id ? sx : sy;
      final value = BridgeEffectValue.float(scalar == null
          ? BridgeScalar.static_(next)
          : scalarWithValueAt(scalar, next, comp, frame));
      final other = param.id == xParam.id ? yParam : xParam;
      final otherScalar = other.id == xParam.id ? sx : sy;
      final scaled = linked
          ? chainedSibling(
              was: scalar,
              next: next,
              sibling: otherScalar,
              comp: comp,
              frame: frame)
          : null;
      // Both halves as **one** op where the caller can commit one: two writes
      // would be two undo steps for a gesture that moved one well.
      if (!live && scaled != null && onWritePair != null) {
        onWritePair!(id, {param.id: value, other.id: scaled});
        return;
      }
      final write = live ? onLive : onWrite;
      write(id, param.id, value);
      if (scaled != null) write(id, other.id, scaled);
    }

    final playhead =
        rowPlayhead(context);
    double read(BridgeScalar s) =>
        sampledScalar(s, timeOfFrame(comp, playhead.value));
    final fallbacks = (
      defaultEffectValue(xParam.kind),
      defaultEffectValue(yParam.kind),
    );
    VoidCallback setHalf(BridgeParamInfo param, BridgeScalar scalar) => () {
          final both = linked && sx != null && sy != null;
          final value = BridgeEffectValue.float(BridgeScalar.expression(
              both ? '[${read(sx)}, ${read(sy)}]' : read(scalar).toString(),
              newExpressionLanguage(context)));
          if (!both) return onWrite(id, param.id, value);
          writeBoth(value, value);
        };

    Widget field(BridgeParamInfo param, BridgeScalar? scalar) {
      if (scalar == null) return Text('—', style: t.small);
      final kind = param.kind;
      if (kind is! BridgeParamKind_Float) return Text('—', style: t.small);
      final span = (kind.sliderMax - kind.sliderMin).abs();
      final speed = span <= 0 ? 0.5 : span / 200;
      if (scalar case BridgeScalar_Keyframed()) {
        final sampled = sampledScalar(scalar, timeOfFrame(comp, frame));
        return SizedBox(
          width: valueCellWidth,
          child: KeyedValueField(
            fieldKey: ValueKey<String>('fx-float-$id-${param.id}'),
            resetTo: kind.default_,
            value: sampled,
            min: kind.hardMin ?? -1000000,
            max: kind.hardMax ?? 1000000,
            speed: speed,
            // Through the same road a static well writes through, so a keyed
            // half drags its chained sibling exactly as a static one does.
            onCommit: (v) => writeChannel(param, v, live: false),
          ),
        );
      }
      return SizedBox(
        width: valueCellWidth,
        child: DragValueField(
          key: ValueKey<String>('fx-float-$id-${param.id}'),
          value: (scalar as BridgeScalar_Static).field0,
          min: kind.hardMin ?? -1000000,
          max: kind.hardMax ?? 1000000,
          speed: speed,
          decimals: 2,
          resetTo: kind.default_,
          // Typing keeps the ratio too, not only dragging: the chain is about
          // the two numbers, not about which gesture moved one of them.
          onChanged: (v) => writeChannel(param, v.toDouble(), live: false),
          onChangeEnd: (v) => writeChannel(param, v.toDouble(), live: false),
          setExpression: !canSetExpression
              ? null
              : setHalf(param, scalar),
        ),
      );
    }

    final pickPixels = _pickPixels;
    final needs = 2 * valueCellWidth +
        (onToggleLink == null ? effectRiderGap : 18) +
        unitRiderWidth(t, xParam.unit) +
        (pickPixels == null ? 0 : dropperWidth + effectRiderGap);
    // In the Effect controls the unit goes first when the column is too
    // narrow, then the two wells give way. The Timeline's fold-out gives the
    // row all the width it asks for.
    Widget well(Widget w) => twoColumn ? Flexible(child: w) : w;
    Widget pair({required bool roomy}) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        well(field(xParam, sx)),
        if (onToggleLink == null)
          const SizedBox(width: effectRiderGap)
        else
          AxisLinkButton(
            key: ValueKey<String>('fx-pair-link-$id-${xParam.id}'),
            linked: linked,
            onToggle: onToggleLink!,
          ),
        well(field(yParam, sy)),
        // **One rider for the pair**, after both wells, as the mockup draws
        // it: x and y are two halves of one measurement, and stating the unit
        // twice would read as two.
        if (unitRiderText(xParam.unit) case final unit? when roomy) ...[
          const SizedBox(width: effectRiderGap),
          Text(unit, style: unitRiderStyle(t)),
        ],
        if (pickPixels != null) ...[
          SizedBox(width: roomy ? effectRiderGap : 2),
          DropperButton(
            id: 'fx-$id-${xParam.id}',
            glyph: LumitIcons.pointPicker,
            tip: l10n.tipPickOnViewer,
            arm: (ui) {
              // What one unit of the fraction is worth. A `Px` pair writes
              // fraction × comp size; a `Percent` pair writes
              // fraction × 100 — which is the same sum with the comp's size
              // set to a hundred, so there is one arithmetic here and not two.
              // A pick in the layer's own pixels says its frame, and a `Px`
              // pair takes that instead.
              //
              // The size is read **once, when the tool is armed** — a tap, and
              // so an edit rather than a rebuild. It used to be read
              // at the pick, which was also once; now that a pick previews per
              // pointer move, reading it there would be a bridge call per
              // move, which the budget forbids outright.
              var spanX = 100.0, spanY = 100.0;
              if (pickPixels) {
                try {
                  final size = comp.getSize();
                  spanX = size.width.toDouble();
                  spanY = size.height.toDouble();
                } catch (_) {
                  return;
                }
              }
              double ofX(DropperSample s) =>
                  s.xFrac * (pickPixels ? (s.frame?.width ?? spanX) : spanX);
              double ofY(DropperSample s) =>
                  s.yFrac * (pickPixels ? (s.frame?.height ?? spanY) : spanY);
              // An effect runs on its layer's picture before the transform,
              // so its point is in that layer's own pixels. Only an effect in
              // the layer's own stack: one on a clip inside it is not.
              final owner = ownerLayerId;
              final pointLayer = owner != null &&
                      ui.model.layers.any((e) =>
                          e.layer.internallayerId == owner &&
                          e.info.effects.any((fx) => fx.id == id))
                  ? owner
                  : null;
              // Both halves at once, so a pick is never scaled by the chain:
              // it is a position, and a position is stated rather than nudged.
              //
              // **A pick is a typed value, not a reset**: a keyed axis
              // takes a key at the playhead through the same `scalarWithValueAt`
              // the well beside it writes through, and a static one stays
              // static. It used to state both halves as bare statics, which is
              // how picking a Centre on an animated point threw its whole path
              // away.
              BridgeEffectValue at(BridgeScalar? was, double v) =>
                  BridgeEffectValue.float(was == null
                      ? BridgeScalar.static_(v)
                      : scalarWithValueAt(was, v, comp, frame));


              ui.armDropper(DropperArm(
                id: 'fx-$id-${xParam.id}',
                reads: DropperReads.position,
                label: stem,
                pointLayer: pointLayer,
                onPreview: (sample) {
                  onLive(id, xParam.id, at(sx, ofX(sample)));
                  onLive(id, yParam.id, at(sy, ofY(sample)));
                },
                onPick: (sample) =>
                    writeBoth(at(sx, ofX(sample)), at(sy, ofY(sample))),
                onRevert: () {
                  if (sx != null && sy != null) {
                    onLive(id, xParam.id, BridgeEffectValue.float(sx));
                    onLive(id, yParam.id, BridgeEffectValue.float(sy));
                  }
                  EffectStackEditor.abandon();
                },
              ));
            },
          ),
        ],
      ],
    );
    final control = twoColumn
        ? LayoutBuilder(
            builder: (context, box) => pair(roomy: box.maxWidth >= needs))
        : pair(roomy: true);

    final menu = ParamMenu(
      control: switch (controlRow) {
        final row? => ControlRow(comp, row),
        null => null,
      },
      keys: keyframes is KeyframeControlsFrb ? keyframes : null,
      reset: fallbacks.$1 == null || fallbacks.$2 == null
          ? null
          : () {
              // A new Transform centres its anchor and position, so Reset
              // goes back there and not to 0, 0.
              final ui = Provider.of<LumitUiState>(context, listen: false);
              final x = seededStart(ui, ownerLayerId, id, xParam.id);
              final y = seededStart(ui, ownerLayerId, id, yParam.id);
              void write() =>
                  writeBoth(x ?? fallbacks.$1!, y ?? fallbacks.$2!);
              x == null && y == null
                  ? ValueEditScope.through(context, true, write)
                  : write();
            },
      canReset: fallbacks.$1 == null ||
          fallbacks.$2 == null ||
          !isDefaultEffectValue(xValue, fallbacks.$1!) ||
          !isDefaultEffectValue(yValue, fallbacks.$2!),
      copy: sx == null || sy == null
          ? null
          : () => copiedAxes([read(sx), read(sy)]),
      paste: sx == null || sy == null
          ? null
          : (text) {
              final n = pastedAxes(text, 2);
              if (n == null) return;
              final at = playhead.value;
              writeBoth(
                BridgeEffectValue.float(scalarWithValueAt(sx, n[0], comp, at)),
                BridgeEffectValue.float(scalarWithValueAt(sy, n[1], comp, at)),
              );
            },
      setExpression: linked && canSetExpression && sx != null && sy != null
          ? setHalf(xParam, sx) : null,
      axisExpressions: linked || !canSetExpression || sx == null || sy == null
          ? const []
          : [
              (axis: axisName(0), set: setHalf(xParam, sx)),
              (axis: axisName(1), set: setHalf(yParam, sy)),
            ],
      graphPath: ownerLayerId == null
          ? null
          : rowPath ?? ParamRowPath.of(context) ??
              '${effectPath('$ownerLayerId', '$id')}/${xParam.id}',
    );
    if (twoColumn) {
      return ParamRowMenu(
        menu: menu,
        child: fxTwoColumnRow(
          context: context,
          name: label,
          controlNeeds: needs,
          keyframeControls: keyframes == null ? null : greyed(keyframes),
          control: greyed(control),
          lane: sx == null || sy == null
              ? null
              : FxKeyLane(
                  rowKey: '$id-${xParam.id}-pair',
                  scalars: [sx, sy],
                  onWrite: (next) {
                    if (next.length == 2) {
                      writeBoth(BridgeEffectValue.float(next[0]),
                          BridgeEffectValue.float(next[1]));
                    }
                  },
                ),
        ),
      );
    }
    // No padding of its own: the Timeline's fold-out row is 22 and a
    // 20px value well fills all but its hairline, so two pixels either side
    // pushed the wells out of the row.
    return ParamRowMenu(
      menu: menu,
      child: Row(
        children: [
          if (keyframes != null) greyed(keyframes),
          const SizedBox(width: 4),
          Expanded(child: label),
          if (keyframes?.trailingNavigator case final nav?) greyed(nav),
          const SizedBox(width: 10),
          greyed(control),
        ],
      ),
    );
  }
}

/// Whether [value] is a number an expression works out. A point with one on
/// either half is drawn as two rows and not as an [EffectPointRowFrb], whose
/// wells hold a number and have no room for a line of code.
bool drivenByExpression(BridgeEffectValue? value) =>
    value is BridgeEffectValue_Float && value.field0.baseCurve is BridgeScalar_Expression;

double? scalarValueAt(
        BridgeScalar? scalar, CompositionReference comp, int frame) =>
    switch (scalar) {
      BridgeScalar_Static(:final field0) => field0,
      final BridgeScalar s when s is! BridgeScalar_Expression =>
        sampledScalar(s, timeOfFrame(comp, frame)),
      _ => null,
    };

/// The other half of a **chained pair**, once this half has gone from what
/// [was] reads at [frame] to [next]. Null where there is nothing to scale.
///
/// One arithmetic for every surface that draws a pair: the point row's two
/// wells, and a node box, which draws the halves as two rows of their own.
BridgeEffectValue? chainedSibling({
  required BridgeScalar? was,
  required double next,
  required BridgeScalar? sibling,
  required CompositionReference comp,
  required int frame,
}) {
  final before = scalarValueAt(was, comp, frame);
  if (before == null || before == 0 || sibling == null) return null;
  final siblingBefore = scalarValueAt(sibling, comp, frame);
  if (siblingBefore == null) return null;
  return BridgeEffectValue.float(
      was is BridgeScalar_Keyframed && sibling is BridgeScalar_Keyframed
          ? scalarWithValueAt(
              sibling, next * siblingBefore / before, comp, frame)
          : scaledScalar(sibling, next / before));
}

/// [value] written to [param], with the other half of its pair beside it when
/// [info] has the two chained. For the surfaces that draw the halves as two
/// rows of their own, a node box and the Timeline, so either row moves both.
Map<String, BridgeEffectValue> withChained(
  BridgeEffectInstanceInfo info,
  String param,
  BridgeEffectValue value,
  CompositionReference comp,
  int frame,
) {
  final out = {param: value};
  if (value is! BridgeEffectValue_Float) return out;
  for (final pair in cachedListPairs(info.name)) {
    if (pair.x != param && pair.y != param) continue;
    if (!info.linkedPairs.contains(pair.stem)) break;
    final other = pair.x == param ? pair.y : pair.x;
    BridgeScalar? held(String id) => switch (
            info.values.where((v) => v.id == id).firstOrNull?.value) {
          BridgeEffectValue_Float(:final field0) => field0,
          _ => null,
        };
    final was = held(param);
    final sibling = held(other);
    if (was == null ||
        sibling == null ||
        was is BridgeScalar_Expression ||
        sibling is BridgeScalar_Expression ||
        value.field0 is BridgeScalar_Expression) {
      break;
    }
    // A new value keeps the ratio. The stopwatch or a key taken away gives the
    // other half the same keys, so the pair stays one curve from its first key.
    final sized = switch ((was, value.field0)) {
      (BridgeScalar_Static(), BridgeScalar_Static()) => true,
      (
        BridgeScalar_Keyframed(field0: final before),
        BridgeScalar_Keyframed(field0: final after)
      ) =>
        after.length >= before.length,
      _ => false,
    };
    if (!sized) {
      out[other] = BridgeEffectValue.float(
          linkedPartnerScalar(was, sibling, value.field0));
      break;
    }
    final next = scalarValueAt(value.field0, comp, frame);
    if (next == null) break;
    final scaled = chainedSibling(
        was: was, next: next, sibling: sibling, comp: comp, frame: frame);
    if (scaled != null) out[other] = scaled;
    break;
  }
  return out;
}

/// The effect schema, fetched once per session and then answered from here.
///
/// `listEffects` serialises every effect's declaration and `listParameters`
/// one effect's worth, yet they were being re-fetched per card per rebuild —
/// the whole schema crossing the bridge to look up one display label.
/// Memoised, a rebuild costs nothing here.
///
/// Plugins are not there from the start, each one joins the catalogue as the
/// start-up scan reaches it. So while [scanned] is running a plugin's name is
/// asked for afresh every time, and nothing about it is kept.
class EffectSchemaMemo {
  EffectSchemaMemo({
    this.readEffects = listEffects,
    this.readParameters = _listParameters,
    this.readGroups = _listParameterGroups,
  });

  final List<BridgeEffectInfo> Function() readEffects;
  final List<BridgeParamInfo> Function(String effect) readParameters;
  final List<BridgeParamGroup> Function(String effect) readGroups;

  static List<BridgeParamInfo> _listParameters(String effect) =>
      listParameters(effect: effect);
  static List<BridgeParamGroup> _listParameterGroups(String effect) =>
      listParameterGroups(effect: effect);

  int generation = 0;

  List<BridgeEffectInfo>? _effects;
  final Map<String, List<BridgeParamInfo>> _parameters = {};
  final Map<String, List<BridgeParamGroup>> _groups = {};
  bool _scanning = false;

  /// Run the plugin [scan], then drop what was read before the plugins were
  /// in the catalogue.
  Future<T> scanned<T>(Future<T> Function() scan) async {
    _scanning = true;
    try {
      return await scan();
    } finally {
      _scanning = false;
      forget();
    }
  }

  /// Drop everything read, so the next question asks the engine again. An
  /// extension installed or removed changes which effects there are.
  void forget() {
    generation++;
    _effects = null;
    _parameters.clear();
    _groups.clear();
    // And the point pairs, which were read as none for a plugin the scan
    // had not reached and would stay none until Lumit was started again.
    _pairSchema.clear();
  }

  /// Whether [effect] may only be missing because the scan has not reached it.
  /// The host mints a plugin's name with a prefix (`ofx:`, `clap:`, `vst3:`),
  /// and no built-in has a colon in its own.
  bool _arriving(String effect) => _scanning && effect.contains(':');

  List<BridgeEffectInfo> get effects =>
      _scanning ? readEffects() : _effects ??= readEffects();

  List<BridgeEffectInfo> effectsFor(String effect) =>
      _arriving(effect) ? readEffects() : _effects ??= readEffects();

  List<BridgeParamInfo> parameters(String effect) => _arriving(effect)
      ? readParameters(effect)
      : _parameters[effect] ??= readParameters(effect);

  List<BridgeParamGroup> groups(String effect) => _arriving(effect)
      ? readGroups(effect)
      : _groups[effect] ??= readGroups(effect);
}

final EffectSchemaMemo effectSchema = EffectSchemaMemo();

Map<String, BridgeEffectValue> restingMesh(BridgeEffectInstanceInfo warp) => {
      for (final p in warp.derivedParams)
        if (p.kind case BridgeParamKind_Float(:final default_))
          p.id: BridgeEffectValue.float(BridgeScalar.static_(default_)),
    };

void pressEffectAction(BuildContext context, LayerReference layer,
    UuidValue effect, String param, int frame) {
  if (pressNewPath(context, layer, effect, param)) return;
  try {
    fireEffectAction(
        layer: layer, effect: effect, param: param, frame: frame);
  } catch (error) {
    final said = switch (param) {
      'pin' || 'transform_keys' => l10n.actionNeedsPinLayer,
      'analyse' || 'propagate' || 'bake' || 'learn' => l10n.actionNotStarted,
      _ => null,
    };
    if (said != null) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(said, cause: error);
    }
  }
}

final Map<String, String> _labelsRead = {};

String effectHeading(BridgeEffectInfo effect) => effect.categoryLabel.isNotEmpty
    ? engineLabel(effect.categoryLabel)
    : effect.namespace == 'audio'
        ? l10n.effectsAudioPlugins
        : l10n.effectsPlugins;

/// The order a category's effects are listed in wherever one is chosen from:
/// alphabetical by the label on the row. The engine's own order is the order
/// the effects were written in, which helps nobody find one.
int byEffectLabel(BridgeEffectInfo a, BridgeEffectInfo b) =>
    engineLabel(a.label).toLowerCase().compareTo(
        engineLabel(b.label).toLowerCase());

bool effectMatches(BridgeEffectInfo effect, String heading, String needle) => [
      engineLabel(effect.label),
      effect.label,
      heading,
      ...effect.otherNames,
    ].any((name) => name.toLowerCase().contains(needle));

/// All nine layer styles, memoised for exactly [effectSchema]'s
/// reason: a fixed table that was crossing the bridge every time a menu tree or
/// a panel heading was rebuilt.
///
/// Nine, because two questions are asked of it. [offeredStyles] is the menus'
/// answer; this one is the *naming* answer, and an imported Satin has to be
/// nameable even though nothing may add one.
List<BridgeStyleInfo>? _styleSchema;
List<BridgeStyleInfo> styleCatalogue() => _styleSchema ??= listStyles();

/// The styles a menu may offer: the ones this version renders (§8), less the
/// Drop shadow style. The Drop shadow effect is one menu away under the same
/// name, and two rows called Drop shadow that draw differently is one too
/// many. One that arrives with an import is kept and named as ever.
Iterable<BridgeStyleInfo> offeredStyles() => styleCatalogue()
    .where((s) => s.offered && s.name != 'style_drop_shadow');

List<BridgeParamInfo> cachedListParameters(String effect) =>
    effectSchema.parameters(effect);

/// Every row one instance draws: its effect's declared rows, then the rows it
/// derives, each under the name the instance gives it right now
/// ([BridgeEffectInstanceInfo.rowLabels]: Type fill's rows read as columns
/// when its Direction is Columns).
///
/// An extension's compositing rows come after its own rows: it declares them
/// before the rows its shader derives.
List<BridgeParamInfo> instanceParameters(BridgeEffectInstanceInfo info) {
  var rows = [...cachedListParameters(info.name)];
  for (final row in info.derivedParams) {
    final index = row.derived ? -1 : rows.indexWhere((p) => p.id == row.id);
    if (index < 0) {
      rows.add(row);
    } else {
      rows[index] = row;
    }
  }
  if (info.name.startsWith('lfx:')) rows = blendAfterOwnRows(rows);
  if (info.rowLabels.isEmpty) return rows;
  final names = {for (final l in info.rowLabels) l.id: l.label};
  return [
    for (final p in rows)
      if (names[p.id] case final label?)
        BridgeParamInfo(
            id: p.id,
            label: label,
            kind: p.kind,
            unit: p.unit,
            derived: p.derived)
      else
        p,
  ];
}

const compositingRowIds = [
  'mix',
  'blend',
  'matte',
  'matte_invert',
  'matte_channel',
];

/// [rows] with the compositing rows moved to the end, in
/// [compositingRowIds]' order: an extension's effect declares them before the
/// rows its shader derives.
List<BridgeParamInfo> blendAfterOwnRows(List<BridgeParamInfo> rows) {
  final rest = [
    for (final p in rows)
      if (!compositingRowIds.contains(p.id)) p,
  ];
  for (final id in compositingRowIds) {
    rest.addAll(rows.where((p) => p.id == id));
  }
  return rest;
}

/// The rows of [params] the **Compositing** fold holds: a Mix slider and a
/// Matte picker no group of the schema holds ([grouped]), each with the rows
/// the schema places right after it for it (`mix` + `blend`, `matte` +
/// `matte_invert` + `matte_channel`), in the schema's order.
///
/// One the schema keeps in a group of its own (the Lens flare's source matte)
/// stays there, and a `blend` that is not right after the Mix (the Lens
/// flare's own, before it) is that effect's own row.
List<BridgeParamInfo> compositingRowsOf(
  List<BridgeParamInfo> params,
  Set<String> grouped,
) {
  final out = <BridgeParamInfo>[];
  for (var i = 0; i < params.length; i++) {
    final host = params[i];
    if (grouped.contains(host.id)) continue;
    final names = switch (host.kind) {
      BridgeParamKind_Float() when host.id == 'mix' => const {'blend'},
      BridgeParamKind_Layer() when host.id == 'matte' => const {
          'matte_invert',
          'matte_channel'
        },
      _ => null,
    };
    if (names == null) continue;
    final beside = <BridgeParamInfo>[];
    for (var j = i + 1;
        j < params.length && names.contains(params[j].id);
        j++) {
      beside.add(params[j]);
    }
    out
      ..add(host)
      ..addAll(beside);
  }
  return out;
}

List<BridgeParamGroup> cachedListParameterGroups(String effect) =>
    effectSchema.groups(effect);

/// Whether a conditional group is showing, given the values in play. A group
/// with `visible_when` is skipped whole, members included, while the named
/// sibling Choice holds another value.
///
/// One group may answer to several modes: the Lens flare's source-colour
/// toggle belongs to Matte and Lights alike.
bool paramGroupVisible(
  BridgeParamGroup group,
  Map<String, BridgeEffectValue> values,
) {
  final on = group.visibleWhenParam;
  if (on == null || group.visibleWhenValues.isEmpty) return true;
  return switch (values[on]) {
    BridgeEffectValue_Choice(:final field0) =>
      group.visibleWhenValues.contains(field0),
    _ => false,
  };
}

/// Which of [params] ride beside [host] rather than taking a row of their own.
///
/// A Layer picker carries its Channel choice and Invert switch beside it on one
/// row, and a Bake button its Cancel. A rider is found by id convention among
/// the parameters the schema places RIGHT AFTER its host (Depth of field's
/// older `depth` + `depth_invert`, whose stored ids are kept), so no table here
/// names them, and a channel an effect declares elsewhere for itself (Depth of
/// field's `depth_channel`, three twirls down) stays the row it always was.
/// Choices come before switches so the row reads picker, Channel, Invert.
///
/// The Mix and the Matte carry nothing beside them: their Blend, Invert and
/// Channel are rows of their own in the Compositing fold
/// ([compositingRowsOf]), as the Timeline lists them.
///
/// It costs no bridge call: [params] is the cached schema the caller already
/// read.
List<BridgeParamInfo> paramRidersFor(
  List<BridgeParamInfo> params,
  BridgeParamInfo host,
) {
  final names = switch (host.kind) {
    BridgeParamKind_Layer() when host.id != 'matte' => {
        '${host.id}_invert',
        '${host.id}_channel'
      },
    BridgeParamKind_Action() when host.id == 'bake' => {'cancel'},
    _ => const <String>{},
  };
  final out = <BridgeParamInfo>[];
  for (var i = params.indexOf(host) + 1;
      i < params.length && names.contains(params[i].id);
      i++) {
    out.add(params[i]);
  }
  out.sort((a, b) =>
      (a.kind is BridgeParamKind_Bool ? 1 : 0) -
      (b.kind is BridgeParamKind_Bool ? 1 : 0));
  return out;
}

/// The effects with a bake running, which their status line keeps up to date, so
/// a Cancel beside Bake takes presses only while there is something to stop.
final ValueNotifier<Set<UuidValue>> bakesRunning = ValueNotifier(const {});

/// The Action rows an effect's status line has greyed for now, by effect and
/// row id: an Analyse while one is running, a Cancel with nothing to stop. An
/// effect not named here draws its Action rows as its schema says.
final ValueNotifier<Map<UuidValue, Set<String>>> actionsResting =
    ValueNotifier(const {});

bool _bareExpression(BridgeScalar s) =>
    s is BridgeScalar_Expression && (s.field2?.isEmpty ?? true);

final Map<(BridgeColour, UuidValue, UuidValue, String, BridgeRational),
    List<double>> _workedColours = {};
int? _workedColoursRevision;

final Map<String, List<BridgeEnabledWhen>> _enabledWhenSchema = {};

List<BridgeEnabledWhen> cachedListEnabledWhen(String effect) =>
    _enabledWhenSchema[effect] ??= listEnabledWhen(effect: effect);

final Map<String, List<BridgeParamPair>> _pairSchema = {};

/// An effect's **vector pairs** — the `_x`/`_y` runs the panel folds
/// into one point row — memoised like the rest of the schema, and for the same
/// reason: it never changes, and a fetch per card per rebuild is the traffic
/// the budget test forbids.
///
/// Read from the declaration rather than worked out from the ids here. The
/// convention is the same one either way; having the engine state it is what
/// lets the panel, the link flag on the instance and the render agree about
/// what a pair *is* without three copies of the rule.
List<BridgeParamPair> cachedListPairs(String effect) =>
    _pairSchema[effect] ??= listPairs(effect: effect);

final Map<String, List<BridgeColourPair>> _colourPairSchema = {};

List<BridgeColourPair> cachedListColourPairs(String effect) =>
    _colourPairSchema[effect] ??= listColourPairs(effect: effect);

String? pairStemOf(String effect, String xId) {
  for (final pair in cachedListPairs(effect)) {
    if (pair.x == xId) return pair.stem;
  }
  return null;
}

bool pairIsPoint(String effect, String xId) =>
    cachedListPairs(effect).any((pair) => pair.x == xId && pair.isPoint);

/// [rows] with a plugin's own lists in place of the ones its choices
/// described. A plugin refills one choice from another, a film stock from its
/// category, and the row draws the list the instance holds now.
List<BridgeParamInfo> relistedRows(
  List<BridgeParamInfo> rows,
  List<BridgeRowOptions> relisted,
) {
  if (relisted.isEmpty) return rows;
  final lists = {for (final r in relisted) r.id: r.options};
  return [
    for (final p in rows)
      switch ((p.kind, lists[p.id])) {
        (BridgeParamKind_Choice(:final default_), final options?) =>
          BridgeParamInfo(
            id: p.id,
            label: p.label,
            unit: p.unit,
            derived: p.derived,
            kind: BridgeParamKind.choice(
              options: options,
              default_: default_,
              dividersAfter: Uint32List(0),
            ),
          ),
        _ => p,
      },
  ];
}

/// Which of `effect`'s parameters are currently NOT editable, given the values
/// the panel is showing.
///
/// Mirrors `lumit_core::fx::param_enabled`, which is the authority: the rules
/// are evaluated here rather than asked for across the bridge because the panel
/// already holds every value they read, and a round trip per row per rebuild for
/// an answer it can compute is exactly the hover-hot bridge traffic the budget
/// test forbids. Several rules may name the same parameter; every one of them
/// has to be satisfied, so one unsatisfied rule greys the row.
///
/// A rule naming a parameter the instance does not carry cannot be judged, so it
/// greys nothing — an older instance that predates the deciding control stays
/// fully editable rather than locking a row it can never unlock.
Set<String> disabledParams(
  String effect,
  Map<String, BridgeEffectValue> values,
) {
  final out = <String>{};
  final groups = cachedListParameterGroups(effect);
  bool shown(String id) {
    final mine = groups.where((g) => g.params.contains(id));
    return mine.isEmpty || mine.any((g) => paramGroupVisible(g, values));
  }

  for (final rule in cachedListEnabledWhen(effect)) {
    final on = values[rule.on_];
    if (on == null || !shown(rule.on_)) continue;
    if (!_ruleHolds(rule.cond, on, values)) out.add(rule.param);
  }
  return out;
}

bool waitsForSimulate(
  String effect,
  String param,
  Map<String, BridgeEffectValue> values,
) {
  final on = values['simulate'];
  if (on is! BridgeEffectValue_Bool || on.field0) return false;
  for (final rule in cachedListEnabledWhen(effect)) {
    if (rule.param != param) continue;
    final cond = rule.cond;
    if (rule.on_ == 'simulate' && cond is BridgeEnabledCond_BoolIs) {
      if (cond.field0) return true;
    }
    if (cond is BridgeEnabledCond_Or && cond.field0 == 'simulate') return true;
  }
  return false;
}

bool _isOn(BridgeEffectValue? value) =>
    value is BridgeEffectValue_Bool && value.field0;

bool _ruleHolds(
  BridgeEnabledCond cond,
  BridgeEffectValue on,
  Map<String, BridgeEffectValue> values,
) =>
    switch ((cond, on)) {
      (BridgeEnabledCond_Or(:final field0, :final field1), _) =>
        _isOn(values[field0]) || _ruleHolds(field1, on, values),
      (
        BridgeEnabledCond_BoolIs(:final field0),
        BridgeEffectValue_Bool(field0: final v)
      ) =>
        v == field0,
      (
        BridgeEnabledCond_ChoiceIs(:final field0),
        BridgeEffectValue_Choice(field0: final v)
      ) =>
        v == field0,
      (
        BridgeEnabledCond_ChoiceIsNot(:final field0),
        BridgeEffectValue_Choice(field0: final v)
      ) =>
        v != field0,
      (
        BridgeEnabledCond_LayerSet(),
        BridgeEffectValue_Layer(field0: final v)
      ) =>
        v != null,
      (
        BridgeEnabledCond_LayerUnset(),
        BridgeEffectValue_Layer(field0: final v)
      ) =>
        v == null,
      (BridgeEnabledCond_Nought(), BridgeEffectValue_Float(field0: final v)) =>
        v is BridgeScalar_Static && v.field0 == 0,
      (
        BridgeEnabledCond_NotNought(),
        BridgeEffectValue_Float(field0: final v)
      ) =>
        v is! BridgeScalar_Static || v.field0 != 0,
      // A rule pointed at the wrong kind of parameter is a schema mistake the
      // Rust-side test fails the build for; here it leaves the row live rather
      // than locking one the owner can never reach.
      _ => true,
    };

/// Why each of `effect`'s greyed rows is greyed, by parameter, in words read
/// off the same rules [disabledParams] judges: which control decides it and
/// what it has to be. A row a plugin greys itself has no rule, and no word.
Map<String, String> disabledReasons(
  String effect,
  Map<String, BridgeEffectValue> values,
) {
  final params = {for (final p in cachedListParameters(effect)) p.id: p};
  final greyed = disabledParams(effect, values);
  final out = <String, String>{};
  for (final rule in cachedListEnabledWhen(effect)) {
    if (!greyed.contains(rule.param) || out.containsKey(rule.param)) continue;
    final value = values[rule.on_];
    if (value == null || _ruleHolds(rule.cond, value, values)) continue;
    final on = params[rule.on_];
    if (on == null) continue;
    final control = engineLabel(on.label);
    String option(int i) => switch (on.kind) {
          BridgeParamKind_Choice(:final options) when i < options.length =>
            engineLabel(options[i]),
          _ => '$i',
        };
    String why(BridgeEnabledCond cond) => switch (cond) {
      BridgeEnabledCond_Or(:final field1) => why(field1),
      BridgeEnabledCond_BoolIs(:final field0) => field0
          ? l10n.tipGreyedWhenOn(control)
          : l10n.tipGreyedWhenOff(control),
      BridgeEnabledCond_ChoiceIs(:final field0) =>
        l10n.tipGreyedWhenIs(control, option(field0.toInt())),
      BridgeEnabledCond_ChoiceIsNot(:final field0) =>
        l10n.tipGreyedUnlessIs(control, option(field0.toInt())),
      BridgeEnabledCond_LayerSet() => l10n.tipGreyedLayerSet(control),
      BridgeEnabledCond_LayerUnset() => l10n.tipGreyedLayerUnset(control),
      BridgeEnabledCond_Nought() => l10n.tipGreyedNought(control),
      BridgeEnabledCond_NotNought() => l10n.tipGreyedNotNought(control),
    };
    out[rule.param] = why(rule.cond);
  }
  return out;
}

typedef SwitchedOffRows = ({
  Map<String, BridgeEffectValue> values,
  Set<String> off,
  Map<String, String> why,
});

final _switchedOff = Expando<(Object, CameraValues, SwitchedOffRows)>();

SwitchedOffRows switchedOffRows(
    BridgeEffectInstanceInfo info, CameraValues camera) {
  if (_switchedOff[info] case (final words, final held, final rows)
      when identical(words, l10n) && identical(held, camera)) {
    return rows;
  }
  final taken = cameraTaken(info, camera);
  final values = {for (final v in info.values) v.id: v.value, ...taken};
  final rows = (
    values: values,
    off: {
      ...disabledParams(info.name, values),
      ...info.disabledRows,
      ...taken.keys,
    },
    why: disabledReasons(info.name, values),
  );
  _switchedOff[info] = (l10n, camera, rows);
  return rows;
}

String? optionNoteOf(String effect, String param, int option) =>
    switch ((effect, param, option)) {
      ('clone_deformer', 'mode', 0) => l10n.tipCloneModeRaster,
      ('clone_deformer', 'mode', 1) => l10n.tipCloneModeVector,
      _ => null,
    };

/// Why a Clone deformer at `index` in `stack` cannot read outlines, short for
/// the Vector option and in a sentence for the card, or null where it can: it wants a Clone to points above it with only Clone
/// deformers between, whose cloned layers are all Shape layers. The rule the
/// engine's builder follows (`clone_deformer_carriage`), read off the panel's
/// own model.
({String tip, String why})? cloneVectorReason(
  List<BridgeEffectInstanceInfo> stack,
  int index,
  List<BridgeLayerEntry> layers,
) {
  BridgeEffectInstanceInfo? clone;
  for (var i = index - 1; i >= 0; i--) {
    final fx = stack[i];
    if (!fx.enabled) continue;
    if (fx.name == 'clone_deformer' &&
        fx.values.any((v) =>
            v.id == 'mode' &&
            v.value is BridgeEffectValue_Choice &&
            (v.value as BridgeEffectValue_Choice).field0 == 1)) {
      continue;
    }
    if (fx.name == 'clone_to_points') clone = fx;
    break;
  }
  if (clone == null) {
    return (tip: l10n.tipVectorNeedsClones, why: l10n.whyVectorNoClone);
  }
  final cloned = [
    for (final v in clone.values)
      if (v.id.startsWith('clone_layer'))
        if (v.value case BridgeEffectValue_Layer(:final field0?)) field0,
  ];
  final shapes = cloned.isNotEmpty &&
      cloned.every((id) => layers.any(
          (l) =>
              l.layer.internallayerId == id &&
              l.info.kind == BridgeLayerKind.shape));
  return shapes
      ? null
      : (tip: l10n.tipVectorNeedsShapes, why: l10n.whyVectorNotShapes);
}

/// An effect's display label from the schema, falling back to its match name
/// for an effect this build does not know.
///
/// **The layer styles answer here too**. They are deliberately not in
/// the effect catalogue — the Add-effect menu must never offer "Drop shadow
/// (style)" beside the Drop shadow effect — but a style's card, its Timeline
/// heading and the dope sheet's flat list all ask this one question, and a
/// heading reading `style_drop_shadow` is what leaving them out looks like.
/// The engine makes the same join in `fx::def`, and for the same reason.
String effectLabelOf(String name) {
  if (name == 'model_material') return l10n.fxMaterial;
  if (name == 'custom_controls') return engineLabel('Custom controls');
  for (final info in effectSchema.effectsFor(name)) {
    if (info.name == name) {
      return engineLabel(_labelsRead[name] = info.label);
    }
  }
  if (_labelsRead[name] case final label?) return engineLabel(label);
  for (final style in styleCatalogue()) {
    if (style.name == name) return engineLabel(style.label);
  }
  return name;
}

/// What Reset writes for [param] on the effect [effect] of [owner], of a clip
/// on it or of a group: where a new effect of that kind starts it, when that is
/// not the schema's default. A Transform's anchor and position start at the
/// picture's middle. Null for anything else. Asks the engine, so call it from a gesture, never while drawing.
BridgeEffectValue? seededStart(
    LumitUiState ui, UuidValue? owner, UuidValue effect, String param) {
  final entry = owner == null ? null : ui.model.byId(owner);
  if (entry == null) return null;
  for (final seeded in entry.layer.seededDefaults(effect: effect)) {
    if (seeded.id == param) return seeded.value;
  }
  return null;
}

/// What a parameter holds before anything touches it — what Reset writes.
///
/// Read straight off the schema, which already carries every default and is
/// memoised here, so resetting an effect costs no bridge call to work out *what*
/// to write. Seed, file and layer declare none: a seed's default is zero, an
/// unset file is no paths, and an unset layer reference is None — each of which
/// is the identity the effect treats as "not configured".
/// **An Action has no value**, so it has no default either: Reset
/// walks every parameter and this answers `null` for the one kind that is a
/// button, which the caller skips.
BridgeEffectValue? defaultEffectValue(BridgeParamKind kind) => switch (kind) {
      BridgeParamKind_Action() => null,
      BridgeParamKind_Float(:final default_) =>
        BridgeEffectValue.float(BridgeScalar.static_(default_)),
      BridgeParamKind_Int(:final default_) =>
        BridgeEffectValue.float(BridgeScalar.static_(default_.toDouble())),
      BridgeParamKind_Angle(:final default_) =>
        BridgeEffectValue.float(BridgeScalar.static_(default_)),
      BridgeParamKind_Choice(:final default_) =>
        BridgeEffectValue.choice(default_),
      BridgeParamKind_Bool(:final default_) => BridgeEffectValue.bool(default_),
      BridgeParamKind_Colour(:final default_) =>
        BridgeEffectValue.colour(BridgeColour(
          r: BridgeScalar.static_(_channel(default_, 0)),
          g: BridgeScalar.static_(_channel(default_, 1)),
          b: BridgeScalar.static_(_channel(default_, 2)),
          a: BridgeScalar.static_(_channel(default_, 3, fallback: 1)),
        )),
      BridgeParamKind_Seed() =>
        const BridgeEffectValue.seed(BridgeScalar.static_(0)),
      BridgeParamKind_File() => BridgeEffectValue.file(
          const BridgeFileParam(paths: [], index: BridgeScalar.static_(0))),
      BridgeParamKind_ColourName() => const BridgeEffectValue.text(''),
      BridgeParamKind_Text(:final default_) => BridgeEffectValue.text(default_),
      BridgeParamKind_Layer() => const BridgeEffectValue.layer(),
      // Unset, as a layer reference is: the node reads the whole layer
      // until a clip is picked.
      BridgeParamKind_Clip() => const BridgeEffectValue.clip(),
      // Unset, whatever that comes to: it is the engine's answer, not a
      // value written here.
      BridgeParamKind_MaskPath() => const BridgeEffectValue.maskPath(),
      // A closed range stores an ordinary float: the kind is the
      // control, not the storage.
      BridgeParamKind_Slider(:final default_) =>
        BridgeEffectValue.float(BridgeScalar.static_(default_)),
      // The declared shape: the diagonal for a tone curve, the flat middle
      // line for a hue curve.
      BridgeParamKind_Curve(:final default_) =>
        curveValue(curvePointsOf(default_)),
      BridgeParamKind_Shape() => const BridgeEffectValue.shape([]),
      // No stops: the plain blend between the two colour rows.
      BridgeParamKind_Gradient() => BridgeEffectValue.gradient(
          start: 0,
          end: 100,
          midpoints: Float64List.fromList(const [50, 50]),
          stops: const []),
    };

/// Whether [value] is what [fallback] declares, to the precision a number field
/// shows. A keyed or expression value never is.
///
/// A seed always is: each new instance draws its own, so there is no one number
/// to be away from. A layer row may start on [owner], the layer the effect
/// landed on, which is how the engine points a `self_default` row.
bool isDefaultEffectValue(BridgeEffectValue? value, BridgeEffectValue fallback,
    {UuidValue? owner}) {
  switch (value) {
    case BridgeEffectValue_Seed():
      return true;
    case BridgeEffectValue_File(:final field0):
      return field0.paths.isEmpty;
    case BridgeEffectValue_Layer(:final field0):
      return field0 == null || field0 == owner;
    default:
  }
  if ((value, fallback)
      case (
        BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)),
        BridgeEffectValue_Float(
          field0: BridgeScalar_Static(field0: final declared)
        )
      )) {
    return (field0 - declared).abs() < 1e-5;
  }
  if ((value, fallback)
      case (
        BridgeEffectValue_Colour(field0: final a),
        BridgeEffectValue_Colour(field0: final b)
      )) {
    bool same(BridgeScalar x, BridgeScalar y) => isDefaultEffectValue(
        BridgeEffectValue.float(x), BridgeEffectValue.float(y));
    return same(a.r, b.r) && same(a.g, b.g) && same(a.b, b.b) && same(a.a, b.a);
  }
  return value == fallback;
}

/// A curve value's points as plain `[x, y]` pairs, straightened only as far as
/// the editor needs: the diagonal stands in for anything with fewer than two
/// usable points, exactly as the engine's own read does (docs/08 §3.30).
List<List<double>> curvePointsOf(List<Float32List> raw) {
  final points = <List<double>>[
    for (final p in raw)
      if (p.length >= 2) [p[0].toDouble(), p[1].toDouble()],
  ];
  return points.length >= 2 ? points : curveIdentity;
}

/// The bridge value for a point list. Written as the editor holds it — the
/// engine straightens what it reads, so a curve mid-drag is never refused for
/// being momentarily out of order (docs/17).
BridgeEffectValue curveValue(List<List<double>> points) =>
    BridgeEffectValue.curve([
      for (final p in points) Float32List.fromList([p[0], p[1]]),
    ]);

/// One channel of a declared colour default, tolerating a short list — a schema
/// that names only RGB still resets to an opaque colour rather than throwing.
double _channel(List<double> rgba, int i, {double fallback = 0}) =>
    i < rgba.length ? rgba[i] : fallback;

String _basename(String path) {
  final cut = path.lastIndexOf(RegExp(r'[/\\]'));
  return cut < 0 ? path : path.substring(cut + 1);
}

/// A placed node graph's Inputs on [layer] as a list of one, or none: the
/// shape `setEffects` takes, so a row on them commits as any effect row does.
List<BridgeEffectInstance> graphInputsOf(LayerReference layer) =>
    [if (layer.getGraphInputs() case final inputs?) inputs];

const transformCropParams = {
  'left', 'top', 'right', 'bottom', 'feather', 'radius', 'top_left', 'top_right', 'bottom_left', 'bottom_right',
};

/// The staging behind a drag on an effect parameter, and the writes that end it.
///
/// Held by whichever panel is showing the rows — the Effect controls card and
/// the Timeline's fold-out each keep one. It exists because the *handles* cannot
/// be kept: what is staged is the edit (which effect, which parameter, which
/// value), and every call that consumes a stack gets a freshly read one with
/// that edit written into it.
class EffectStackEditor {
  static Set<(UuidValue, String)> written = const {};

  bool creatingCrop = false;

  BridgeEffectInstance _newCrop(LayerReference layer, UuidValue? clip) {
    final crop = layer.stageTransformCrop(clip: clip);
    for (final entry in _staged.entries) {
      crop.setValue(id: entry.key.$2, value: entry.value);
    }
    return crop;
  }

  /// Where a **group header's** stack is read from
  /// (docs/impl/group-effects.md §6), set by whichever panel is showing a
  /// header's rows — the third place [stackWith] can look, after the layer's
  /// effects and its styles, exactly as the engine's own shared instance
  /// lookup does. Null for every ordinary editor.
  List<BridgeEffectInstance> Function()? groupStack;

  /// Whether [groupStack] is a grade group's list or a shared grade node's.
  /// The engine stages those by their ids for a preview, so their drags show
  /// as they go, as a layer's own rows do.
  bool gradeList = false;

  /// Where a **clip's** stack is read from (docs/impl/audio-timeline.md §4),
  /// set by the Audio timeline while it is showing a clip's rows - the same
  /// place in the search as [groupStack], and never set at the same time,
  /// because a row belongs to one container. Null for every ordinary editor.
  List<BridgeEffectInstance> Function()? clipStack;

  /// Where the rows of a clip that is a copy of a graphics template are read
  /// from, set by Effect controls while it shows that clip's card. Looked in
  /// by id ahead of [groupStack] and [clipStack], which are taken unasked.
  List<BridgeEffectInstance> Function()? clipInputs;

  /// Whether this editor's rows are a layer's **drivers** (the Timeline's
  /// Drivers group): the list is the layer's graph nodes, the commit routes
  /// to the graph by the same shared lookup, and a drag stages that same
  /// write, since the picture's own stack is not it.
  bool drivers = false;

  /// The parameters this gesture has staged, by effect and parameter id.
  ///
  /// **A map rather than one edit, because a gesture can move two parameters
  /// at once.** A linked pair scales its sibling as it drags, and a point
  /// picked on the Viewer moves x and y together — with a single slot the
  /// second `live` call simply erased the first, so the preview showed one half
  /// of the change moving and the other standing still. Committing is
  /// unaffected: [write] still commits the one parameter it is given.
  final Map<(UuidValue, String), BridgeEffectValue> _staged = {};

  /// The same values, published while a drag is in flight, so the Viewer's
  /// point marks move with the picture and not on release. Empty otherwise.
  static final ValueNotifier<Map<(UuidValue, String), BridgeEffectValue>>
      staging = ValueNotifier(const {});

  /// The drag's staged edit: the release's own `setEffects`, shown and heard
  /// on each tick and never written until the release commits it. The
  /// engine keeps only the newest staged picture and mix, so no tick queues
  /// work behind it.
  final PreviewThrottle _throttle = PreviewThrottle();
  (CompositionReference, UuidValue)? _audioPreview;
  final StagedEdit _tick = StagedEdit();

  static VoidCallback? onAbandon;

  static void abandon() => onAbandon?.call();

  BridgeEffectValue? stagedValue(UuidValue effect, String param) =>
      _staged[(effect, param)];

  /// The layer's stack with the drag in progress written into it, freshly read
  /// — **or its style list**, when that is where the staged parameter lives
  /// (docs/impl/layer-styles.md §5).
  ///
  /// Which one is read off the ids, here and only here, so a style row's drag,
  /// its typed value, its keyframe and its preview are the effect row's code
  /// unchanged. The second read costs nothing on the ordinary path: every
  /// staged id being in the stack is the common case and settles it.
  List<BridgeEffectInstance> stackWith(LayerReference layer) {
    final effects = drivers ? layer.getGraphDrivers() : layer.getEffects();
    final ids = {for (final instance in effects) instance.id()};
    var stack = effects;
    if (!_staged.keys.every((key) => ids.contains(key.$1))) {
      // Styles next, then - for an editor showing a group header's or a clip's
      // rows - that container's own list, and last a placed graph's Inputs:
      // the same order the engine's shared lookup searches, so the commit
      // lands on the list the id lives in.
      final styles = layer.getStyles();
      final styleIds = {for (final s in styles) s.id()};
      stack = _staged.keys.every((key) => styleIds.contains(key.$1))
          ? styles
          : (_clipInputs() ??
              (groupStack ?? clipStack)?.call() ??
              _materials(layer) ??
              _modelRows(layer) ??
              graphInputsOf(layer));
    }
    return _applyStaged(stack);
  }

  List<BridgeEffectInstance> _applyStaged(List<BridgeEffectInstance> stack) {
    for (final instance in stack) {
      final id = instance.id();
      for (final entry in _staged.entries) {
        if (entry.key.$1 == id) {
          instance.setValue(id: entry.key.$2, value: entry.value);
        }
      }
    }
    return stack;
  }

  List<BridgeEffectInstance>? _stackAt(
      LayerReference layer, UuidValue? clip, bool onCompClock) {
    if (creatingCrop) {
      final EffectTarget target = (layer: layer, clip: clip);
      final stack = target.instances(onCompClock: onCompClock, includeTransform: true);
      return [...stack]..insert(clip != null && stack.isNotEmpty && stack.first.id() == clip ? 1 : 0,
          _newCrop(layer, clip));
    }
    if (clip == null) return stackWith(layer);
    try {
      final EffectTarget target = (layer: layer, clip: clip);
      final stack = target.instances(onCompClock: onCompClock,
          includeTransform: _staged.keys.any((key) => key.$1 == clip));
      final ids = {for (final instance in stack) instance.id()};
      if (!_staged.keys.every((key) => ids.contains(key.$1))) return null;
      return _applyStaged(stack);
    } catch (_) {
      return null;
    }
  }

  List<BridgeEffectInstance>? _clipInputs() {
    final read = clipInputs;
    if (read == null) return null;
    final List<BridgeEffectInstance> rows;
    try {
      rows = read();
    } catch (_) {
      // The clip went under the panel, so the rows are somebody else's.
      return null;
    }
    final ids = {for (final r in rows) r.id()};
    return rows.isNotEmpty && _staged.keys.every((key) => ids.contains(key.$1))
        ? rows
        : null;
  }

  List<BridgeEffectInstance>? _materials(LayerReference layer) {
    final materials = layer.getMaterials();
    final ids = {for (final m in materials) m.id()};
    return _staged.keys.every((key) => ids.contains(key.$1)) ? materials : null;
  }

  List<BridgeEffectInstance>? _modelRows(LayerReference layer) {
    final rows = layer.getModelRows();
    final ids = {for (final m in rows) m.id()};
    return _staged.keys.every((key) => ids.contains(key.$1)) ? rows : null;
  }

  /// A drag tick: stage the value and render it, throttled. Nothing is
  /// committed, so the document and the undo history never see a tick.
  void live(
    CompositionReference comp,
    LayerReference layer,
    UuidValue effect,
    String param,
    BridgeEffectValue value, {
    required int frame,
    required double scale,
    UuidValue? clip,
    bool onCompClock = true,
    bool preview = true,
    (UuidValue, UuidValue)? occurrence,
    bool audio = false,
  }) {
    onAbandon = clear;
    _staged[(effect, param)] = value;
    staging.value = Map.of(_staged);
    if (audio) {
      final number = switch (value) {
        BridgeEffectValue_Float(field0: BridgeScalar_Static(:final field0)) =>
          field0,
        BridgeEffectValue_Float(:final field0) =>
          sampledScalar(field0, timeOfFrame(comp, frame)),
        BridgeEffectValue_Bool(:final field0) => field0 ? 1.0 : 0.0,
        BridgeEffectValue_Choice(:final field0) => field0.toDouble(),
        _ => null,
      };
      if (number != null) {
        final target = (comp, effect);
        if (_audioPreview != target) _finishAudio(false);
        if (comp.audioPreviewEffect(effect: effect, param: param, value: number)) {
          _audioPreview = target;
        }
      }
      return;
    }
    if (!preview || groupStack != null && !gradeList) return;
    if (drivers && layer.graphClip == null) {
      _throttle.request(() => comp.renderFrameWithDriverPreview(
            occurrence: occurrence,
            frame: frame,
            scale: scale,
            layer: layer,
            drivers: stackWith(layer),
          ));
      return;
    }
    // The stack is read *inside* the closure: a held tick must send the newest
    // staged value, not the one that was current when it was held.
    if (creatingCrop || clip!=null || occurrence!=null){
    _throttle.request(() {
      if (_stackAt(layer, clip, onCompClock) case final stack?) {
        comp.renderFrameWithPreview(
            occurrence: occurrence, frame: frame, scale: scale, layer: layer, effects: stack);
      }
    });
return;}
    _tick.tick(
        ProjectReference(internalid: layer.internalprojectId),
        () => _commit(layer, stackWith(layer)));
  }

  void _commit(LayerReference layer, List<BridgeEffectInstance> stack) =>
      drivers && layer.graphClip != null
          ? layer.setGraph(drivers: stack, wiring: layer.getGraph().wiring)
          : layer.setEffects(effects: stack, lightNames: modelLightNames());

  /// A release, or a typed value: the whole stack as one op.
  ///
  /// A stack another panel has changed under us is refused engine-side
  /// (`StaleEffectStack`); re-reading is the recovery, so the panel shows the
  /// document rather than insisting on its own copy.
  void write(
    LayerReference layer,
    UuidValue effect,
    String param,
    BridgeEffectValue value, {
    UuidValue? clip,
  }) =>
      writeAll(layer, effect, {param: value}, clip: clip);

  /// Several parameters of one effect as **one** op, and so one undo step —
  /// what a chained pair's proportional write is, where two [write]
  /// calls would undo half a gesture at a time.
  void writeAll(
    LayerReference layer,
    UuidValue effect,
    Map<String, BridgeEffectValue> values, {
    UuidValue? clip,
    bool onCompClock = true,
  }) {
    written = {for (final param in values.keys) (effect, param)};
    // A release ends the drag: a held preview tick would render provisional
    // values *after* the commit, putting the pre-commit picture back on screen.
    _throttle.cancel();
    // **These parameters and no others.** Everything the gesture previewed is
    // dropped first, so a commit writes exactly what it was handed rather than
    // folding a stale tick into someone else's op.
    _staged.clear();
    for (final entry in values.entries) {
      _staged[(effect, entry.key)] = entry.value;
    }
    var committed = false;
    try {
      if (creatingCrop) {
        layer.adoptTransformCrop(clip: clip, crop: _newCrop(layer, clip));
        committed = true;
      } else if (_stackAt(layer, clip, onCompClock) case final stack?) {
        _commit(layer, stack);
        committed = true;
      }
    } catch (_) {
      // Someone else edited the stack mid-drag. Drop ours and re-read.
    }
    _tick.cancel();
    _staged.clear();
    staging.value = const {};
    _finishAudio(committed && _audioPreview?.$2 == effect);
  }

  void _finishAudio(bool committed) {
    final target = _audioPreview;
    _audioPreview = null;
    if (target != null) {
      target.$1.audioFinishEffectPreview(effect: target.$2, committed: committed);
    }
  }

  void clear() {
    _throttle.cancel();
    _finishAudio(false);
    _tick.cancel();
    // Told once this call is over: it runs from `dispose`, where nothing may
    // be asked to rebuild.
    if (_staged.isNotEmpty) Future.microtask(() => staging.value = const {});
    _staged.clear();
  }
}

/// The little pipette beside a parameter: click to arm the dropper, click it
/// again (or press Escape, or click away from the picture) to put it away.
///
/// It lights while *this* parameter's pick is the armed one, so a dropper armed
/// from one row and forgotten is visible from across the panel.
class DropperButton extends StatefulWidget {
  final String id;
  final String tip;
  final void Function(LumitUiState ui) arm;

  /// Which glyph it wears: the pipette for a colour or a depth, the crosshair
  /// for a **point** picked on the Viewer (§12A.3 — a position parameter gets a
  /// point picker exactly as a colour parameter gets an eyedropper).
  final String glyph;

  const DropperButton(
      {super.key,
      required this.id,
      required this.tip,
      required this.arm,
      this.glyph = LumitIcons.eyedropper});

  @override
  State<DropperButton> createState() => _DropperButtonState();
}

class _DropperButtonState extends State<DropperButton> {
  @override
  void initState() {
    super.initState();
    _rearm();
  }

  @override
  void didUpdateWidget(DropperButton old) {
    super.didUpdateWidget(old);
    _rearm();
  }

  void _rearm() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    bool stale() => ui.dropper.value?.id == widget.id && !ui.dropperPicking;
    if (!stale()) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && stale()) widget.arm(ui);
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ValueListenableBuilder<DropperArm?>(
      valueListenable: ui.dropper,
      builder: (context, armed, _) {
        final lit = armed?.id == widget.id;
        return LumitTooltip(
          message: widget.tip,
          child: GestureDetector(
            key: ValueKey<String>('dropper-${widget.id}'),
            behavior: HitTestBehavior.opaque,
            onTap: () => lit ? ui.disarmDropper() : widget.arm(ui),
            child: HoverMark(
              swells: true,
              builder: (context, over) => SizedBox(
                width: dropperWidth,
                height: 18,
                child: Center(
                  child: ToggleGlyph(
                    widget.glyph,
                    on: lit,
                    size: iconSize,
                    colour: lit
                        ? t.textPrimary
                        : Color.lerp(t.textSecondary, t.textPrimary, over),
                  ),
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}

/// A Part matte's parts, by name: a list to tick them in, for the parts a pointer
/// can't reach, and the dropper that picks them. A pick replaces what it keeps,
/// Shift adds to it or takes a part back out, and a pick of nothing lets them
/// all go. The names come from the engine when the row appears and after an
/// edit, never in a rebuild of its own.
class _PartsField extends StatefulWidget {
  final String arm;
  final String label;
  final LayerReference layer;
  final String layerName;
  final String text;
  final ValueChanged<String> onLive;
  final ValueChanged<String> onCommit;

  const _PartsField({
    super.key,
    required this.arm,
    required this.label,
    required this.layer,
    required this.layerName,
    required this.text,
    required this.onLive,
    required this.onCommit,
  });

  @override
  State<_PartsField> createState() => _PartsFieldState();
}

class _PartsFieldState extends State<_PartsField> {
  /// Each part's name by its number, null until the engine answers, or when
  /// the source can't hand any over.
  Map<int, String>? _names;

  int? _readAt;

  /// The newest read asked for, so an older answer can't land over it.
  int _asked = 0;

  /// The last value a pick previewed, so a slide across one part sends it once.
  String? _previewed;

  /// The comp's model, which says when the document moves. A relink changes
  /// nothing this row is built from, so it isn't rebuilt for one and has to
  /// listen for itself.
  late final CompModel _model =
      Provider.of<LumitUiState>(context, listen: false).model;

  @override
  void initState() {
    super.initState();
    _model.addListener(_readIfEdited);
    _readAt = _model.heldRevision;
    _read();
  }

  @override
  void dispose() {
    _model.removeListener(_readIfEdited);
    super.dispose();
  }

  /// A source's model can change under this row, so its names are read again
  /// once per edit.
  void _readIfEdited() {
    final revision = _model.heldRevision;
    if (_readAt == revision) return;
    _readAt = revision;
    _read();
  }

  Future<void> _read() async {
    final asked = ++_asked;
    final parts = await widget.layer.sceneParts();
    if (!mounted || asked != _asked) return;
    setState(() => _names =
        parts == null ? null : {for (final p in parts) p.id: p.name});
  }

  List<int> _kept(String text) => [
        for (final word in text.split(' '))
          if (int.tryParse(word) case final id?) id
      ];

  String _picked(int part, String from) {
    final known = _names?.containsKey(part) ?? false;
    if (!HardwareKeyboard.instance.isShiftPressed) {
      return known ? '$part' : '';
    }
    return known ? _toggled(part, from) : from;
  }

  String _toggled(int part, String from) {
    final kept = _kept(from);
    if (!kept.remove(part)) kept.add(part);
    return kept.join(' ');
  }

  void _arm(LumitUiState ui) {
    var before = widget.text;
    _previewed = null;
    ui.armDropper(DropperArm(
      id: widget.arm,
      reads: DropperReads.part,
      label: widget.label,
      sampleLayer: widget.layer,
      sampleLayerName: widget.layerName,
      partName: (part) => _names?[part],
      onPreview: (sample) {
        final next = _picked(sample.part, before);
        if (next == _previewed) return;
        _previewed = next;
        widget.onLive(next);
      },
      onPick: (sample) {
        before = _picked(sample.part, before);
        _previewed = before;
        widget.onCommit(before);
      },
      onRevert: () {
        _previewed = null;
        widget.onLive(before);
        EffectStackEditor.abandon();
      },
    ));
  }

  /// The tick list, under the row: every part the source has. It stays up, as
  /// each tick shows in the Viewer at once.
  void _openList(BuildContext context, Map<int, String> names) {
    final box = context.findRenderObject() as RenderBox?;
    if (box == null) return;
    var kept = widget.text;
    showLumitPopup<void>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height)),
      builder: (close) => FloatSurface(
        width: 240,
        onLeaveAfterOption: () => close(null),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxHeight: 360),
          child: SingleChildScrollView(
            child: StatefulBuilder(
              builder: (context, setList) => Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final part in names.entries)
                    MenuRow.option(
                      key: ValueKey<String>('fx-part-${part.key}'),
                      onPressed: () {
                        setList(() => kept = _toggled(part.key, kept));
                        widget.onCommit(kept);
                      },
                      child: Row(
                        children: [
                          MenuTick(_kept(kept).contains(part.key)),
                          const SizedBox(width: 4),
                          Expanded(
                            child: Text(part.value,
                                maxLines: 1, overflow: TextOverflow.ellipsis),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final names = _names;
    if (names == null) return Text('—', style: t.small);
    final kept = _kept(widget.text);
    final shown = [
      for (final id in kept)
        if (names[id] case final name?) name
    ];
    final lost = kept.length - shown.length;
    final face = switch ((shown.isEmpty, lost)) {
      (true, 0) => l10n.none,
      (true, _) => l10n.fxPartsMissing,
      (false, 0) => shown.join(', '),
      _ => l10n.fxPartsSomeMissing(shown.join(', '), lost),
    };
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        SizedBox(
          width: choiceCellWidth,
          child: Builder(
            builder: (context) => dropdownButton(
              t: t,
              dense: true,
              onPressed: () => _openList(context, names),
              face: dropdownFace(
                t,
                face,
                face: Flexible(
                  child: Text(
                    face,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                        color: lost > 0
                            ? t.warning
                            : kept.isEmpty
                                ? t.textMuted
                                : null),
                  ),
                ),
              ),
            ),
          ),
        ),
        const SizedBox(width: effectRiderGap),
        DropperButton(
          id: widget.arm,
          tip: l10n.tipPickParts,
          arm: _arm,
        ),
      ],
    );
  }
}

/// A text row's field: one line, committed on Enter or on losing focus, and
/// put back to the stored text on Escape.
class _EffectTextField extends StatefulWidget {
  final String text;
  final ValueChanged<String> onCommit;
  const _EffectTextField(
      {super.key, required this.text, required this.onCommit});

  @override
  State<_EffectTextField> createState() => _EffectTextFieldState();
}

class _EffectTextFieldState extends State<_EffectTextField> {
  late final TextEditingController _controller =
      TextEditingController(text: widget.text);
  late final FocusNode _focus = FocusNode()..addListener(_focusChanged);

  /// The text last committed. Enter commits and then gives up the focus, and
  /// this is what keeps that to one undo step.
  late String _sent = widget.text;

  void _focusChanged() {
    if (!_focus.hasFocus) _commit();
  }

  void _commit() {
    final text = _controller.text;
    if (text == _sent) return;
    _sent = text;
    widget.onCommit(text);
  }

  @override
  void didUpdateWidget(covariant _EffectTextField old) {
    super.didUpdateWidget(old);
    // Show what is stored after an undo, a reset, or the engine cutting a
    // long text short. Typing in progress is left alone.
    if (widget.text != old.text || !_focus.hasFocus) {
      _sent = widget.text;
      if (_controller.text != widget.text) _controller.text = widget.text;
    }
  }

  @override
  void dispose() {
    _focus.dispose();
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => HouseTextField(
        controller: _controller,
        focusNode: _focus,
        width: double.infinity,
        onSubmitted: (_) => _commit(),
        onCancelled: () {
          _controller.text = widget.text;
          _focus.unfocus();
        },
      );
}

BridgeExpressionLanguage newExpressionLanguage(BuildContext context) =>
    Provider.of<LumitUiState>(context, listen: false)
        .workspace
        .defaultExpressionLanguage;

class EffectParamRowExpression extends StatefulWidget {
  const EffectParamRowExpression(
      {required this.value,
      required this.set,
      required this.comp,
      required this.frame,
      required this.setLive,
      required this.layer,
      this.row,
      this.decimals = 2,
      this.onRemove,
      this.onConvert,
      super.key});
  final BridgeScalar_Expression value;
  final VoidCallback? onRemove;
  final void Function(BridgeScalar_Expression draft)? onConvert;
  final CompositionReference comp;
  final int frame;
  final void Function(BridgeEffectValue value) set;
  final void Function(BridgeEffectValue value) setLive;
  final LayerReference layer;

  /// The row the expression sits on, so it reads its own number of a point.
  final BridgeExpressionRow? row;

  final int decimals;

  @override
  State<EffectParamRowExpression> createState() =>
      _EffectParamRowExpressionState();
}

const _defaultLightThemeFiles = [
  'packages/syntax_highlight/themes/light_vs.json',
  'packages/syntax_highlight/themes/light_plus.json',
];

const _defaultDarkThemeFiles = [
  'packages/syntax_highlight/themes/dark_vs.json',
  'packages/syntax_highlight/themes/dark_plus.json',
];


class ExpressionTextEditingController extends TextEditingController {
  static HighlighterTheme? darkTheme;
  static HighlighterTheme? lightTheme;

  /// The grammar the text is coloured with: `rhai` or `javascript` for an
  /// expression ([expressionGrammar]), `wgsl` for a shader. An editor that
  /// lets its language change sets this as it rebuilds.
  String language;

  static Future<void> initSyntaxHighlighting() async {
    await Highlighter.initialize(["javascript"]);

    /// YOINK: https://github.com/PolyMeilex/vscode-wgsl/blob/master/syntaxes/wgsl.tmLanguage.json
    Highlighter.addLanguage("wgsl", await rootBundle.loadString("assets/data/grammar/wgsl.json"));
    // The highlighter ships no Rhai grammar, so Lumit carries a small one.
    Highlighter.addLanguage("rhai", await rootBundle.loadString("assets/data/grammar/rhai.json"));

    darkTheme = await HighlighterTheme.loadFromAssets(
        _defaultDarkThemeFiles, LumitTheme.dark().mono);

    lightTheme = await HighlighterTheme.loadFromAssets(
        _defaultLightThemeFiles, LumitTheme.light().mono);
  }

  ExpressionTextEditingController({super.text, this.language = "rhai"});

  static TextSpan spanOf(BuildContext context, String text, String language,
      {TextStyle? style}) {
    final scope = ThemeScope.of(context);
    final theme = scope.dimmed
        ? null
        : scope.theme.mode == ThemeMode2.dark
            ? darkTheme
            : lightTheme;

    // Highlighting is loaded asynchronously at startup by
    // `initSyntaxHighlighting`, so there is a window in which it is not there
    // yet — and a widget test never runs that startup at all. Draw the line
    // plainly until it is ready rather than throwing, which is the same choice
    // the completion list already makes when the engine has not answered.
    if (theme == null) {
      return TextSpan(
          text: text, style: style ?? ThemeScope.of(context).theme.mono);
    }

    return Highlighter(language: language, theme: theme).highlight(text);
  }

  @override
  TextSpan buildTextSpan(
          {required BuildContext context,
          TextStyle? style,
          required bool withComposing}) =>
      spanOf(context, text, language, style: style);
}

Widget contentExpressionField(BridgeScalar_Expression scalar,
        {required LayerReference layer,
        required CompositionReference comp,
        required int frame,
        required ValueChanged<BridgeScalar> onWrite,
        int decimals = 1}) =>
    EffectParamRowExpression(
      value: scalar,
      layer: layer,
      comp: comp,
      frame: frame,
      decimals: decimals,
      set: (v) => onWrite((v as BridgeEffectValue_Float).field0),
      setLive: (_) {},
    );

class _EffectParamRowExpressionState extends State<EffectParamRowExpression> {
  late ValueListenable<int> playhead;

  String? _fault;

  String? _faultNow() => expressionFault(
      expression: widget.value.field0,
      language: widget.value.field1,
      time: timeOfFrame(widget.comp, playhead.value),
      layer: widget.layer,
      row: widget.row);

  @override
  void didUpdateWidget(covariant EffectParamRowExpression oldWidget) {
    super.didUpdateWidget(oldWidget);
    final now = rowPlayhead(context);
    if (now != playhead) {
      playhead.removeListener(_redraw);
      playhead = now..addListener(_redraw);
    }
    if (oldWidget.value != widget.value) _fault = _faultNow();
  }

  @override
  void initState() {
    super.initState();
    playhead = rowPlayhead(context);
    playhead.addListener(_redraw);
    _fault = _faultNow();
    if (tookSetExpression()) {
      // A seeded number opens selected; a dropped reference keeps the caret
      // after it.
      final select = setExpressionSelects;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _edit(fresh: select);
      });
    }
  }

  @override
  void dispose() {
    playhead.removeListener(_redraw);
    super.dispose();
  }

  void _redraw() {
    final String? fault;
    try {
      fault = _faultNow();
    } on BridgeError {
      return;
    }
    setState(() => _fault = fault);
  }

  // Held per time and document, so a rebuild at the same frame asks nothing.
  double get _value => sampledExpression(
      widget.value,
      timeOfFrame(widget.comp, playhead.value),
      widget.layer,
      Provider.of<LumitUiState>(context, listen: false).model.heldRevision,
      row: widget.row);

  /// Open the editor over the row. The row itself may be rebuilt away while
  /// it is up, so what it writes through is taken now.
  void _edit({bool fresh = false}) {
    final box = context.findRenderObject() as RenderBox;
    final set = widget.set;
    final setLive = widget.setLive;
    showExpressionEditor(
      context: context,
      over: box.localToGlobal(Offset.zero) & box.size,
      value: widget.value,
      comp: widget.comp,
      layer: widget.layer,
      row: widget.row,
      decimals: widget.decimals,
      fresh: fresh,
      onLive: (draft) => setLive(BridgeEffectValue.float(draft)),
      onRemove: widget.onRemove,
      onConvert: widget.onConvert,
      onCommit: (next) => set(BridgeEffectValue.float(next)),
    );
  }

  BridgeExpressionLanguage get _language => widget.value.field1;

  void _setLanguage(BridgeExpressionLanguage language) {
    if (language == _language) return;
    widget.set(BridgeEffectValue.float(
        BridgeScalar.expression(widget.value.field0, language)));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final fault = _fault;
    final Widget readout = Text(
      fixedText(_value, widget.decimals),
      style: t.mono.copyWith(color: fault == null ? t.textMuted : t.error),
      softWrap: false,
      overflow: TextOverflow.ellipsis,
    );

    return HouseContextMenu(
      itemBuilder: (close) {
        return [
          MenuRow(
            onPressed: () {
              close();
              _edit();
            },
            child: MenuLabel(l10n.expressionEdit),
          ),
          MenuRow(
            onPressed: () {
              close();
              if (widget.onConvert case final convert?) {
                return convert(widget.value);
              }
              final keys = expressionAsKeys(
                  Provider.of<LumitUiState>(context, listen: false),
                  expression: widget.value,
                  comp: widget.comp,
                  layer: widget.layer,
                  row: widget.row);
              if (keys != null) widget.set(BridgeEffectValue.float(keys));
            },
            child: MenuLabel(l10n.expressionConvertToKeyframes),
          ),
          MenuRow(
            onPressed: () {
              if (widget.onRemove case final remove?) {
                remove();
              } else {
                widget.set(BridgeEffectValue.float(
                    expressionTakenOff(widget.value, _value)));
              }
              close();
            },
            child: MenuLabel(l10n.removeExpression),
          ),
          const MenuDivider(),
          // A row has no room for a dropdown, so the language is two
          // lines of its menu with the current one ticked.
          for (final language in expressionLanguages)
            MenuRow(
              onPressed: () {
                _setLanguage(language);
                close();
              },
              child: MenuLabel(expressionLanguageLabel(language),
                  ticked: language == _language),
            ),
        ];
      },
      // The whole row opens the editor: a row is too narrow to write in.
      child: HoverMark(
        cursor: SystemMouseCursors.text,
        builder: (context, lit) => GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () => _edit(),
          child: LayoutBuilder(
            builder: (context, box) => Row(
              spacing: 4,
              mainAxisAlignment: MainAxisAlignment.end,
              children: [
                // The Timeline's value column is too narrow to show any of
                // the code, so there the row is the number alone and the code
                // is in the lane.
                if (box.maxWidth >= 150)
                  Expanded(
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 6, vertical: 3),
                      decoration: BoxDecoration(
                        color: t.surface0,
                        borderRadius: BorderRadius.circular(t.tokens.rSm),
                        border: Border.all(
                            color: Color.lerp(t.hairline, t.hairlineStrong, lit)!),
                      ),
                      child: Text.rich(
                        expressionLine(context, widget.value),
                        maxLines: 1,
                        softWrap: false,
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                  ),
                // Never wider than the column, so alone in a narrow one the
                // number gives way rather than striping the row.
                ConstrainedBox(
                  constraints: BoxConstraints(
                      maxWidth: box.maxWidth < 78 ? box.maxWidth : 78),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        " = ",
                        style: t.body.copyWith(color: t.textMuted),
                      ),
                      // A large number is wider than this readout: it gives
                      // way rather than striping the row.
                      Flexible(
                        child: fault == null
                            ? readout
                            : LumitTooltip(
                                message: fault,
                                maxWidth: 360,
                                child: readout,
                              ),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
