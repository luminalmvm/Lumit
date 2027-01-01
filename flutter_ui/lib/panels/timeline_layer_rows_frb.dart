import '../state/layer_bounds.dart' show meshKindOf;
import 'animation_lane_controls.dart';

import 'dart:math' as math;
import '../state/text_documents.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry, effectMenuEntries, addEffectsToTargets;
import '../state/camera_rows.dart' show CameraValues;
import '../state/clipboard.dart' show ClipboardKind;
import '../state/tools.dart' show ToolMode;
import '../state/comp_time.dart';
import '../state/drag_payloads.dart';
import '../state/template_controls.dart' show ControlRow;
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/share_marks.dart';
import '../widgets/controls.dart';
import '../widgets/outlived.dart';
import '../widgets/twirl_sweep.dart';
import 'audio_routes_frb.dart' show muteSendRow, writeSend;
import 'placeholder.dart';
import 'timeline_extras_frb.dart';
import 'control_rows.dart'
    show ControlMark, effectControlRow, volumeControlRow;
import 'effect_commands.dart';
import '../state/effect_target.dart';
import 'effect_controls_panel_frb.dart' show showAddEffectMenu;
import 'effect_param_row_frb.dart';
import 'viewer_effect_points.dart' show pickForPoint;
import 'fan_edit.dart';
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';
import 'timeline_metrics_frb.dart' show dimmedRowOpacity, TimelineProperty;
import '../state/copies.dart' show shownClipLabel;
import 'layer_fold_frb.dart';
import 'mixer_panel_frb.dart' show panLabel;
import 'model_fold_rows.dart' show setModelPartShown;
import 'group_retime_controls_frb.dart' show GroupSettingRowFrb;
import 'light_rows_frb.dart';
import 'spectral_lane_frb.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';
import 'flow_rows_frb.dart';
import 'fx_section.dart';
import 'timeline_timings.dart';
import 'transform_rows_frb.dart';
import 'timeline_mask_rows_frb.dart';
import 'timeline_puppet_rows_frb.dart';
import '../state/font_axes.dart' show fontAxesReady;
import 'text_animator_rows_frb.dart'
    show
        animateMenuRows,
        addTextAnimator,
        animatorAddMenuRows,
        animatorRenaming,
        DoubleClickListener,
        animatorsRenamed,
        writeTextAnimator,
        writeTextAnimatorList,
        animatorDropTarget,
        animatorDraggable,
        animatorButtonsWidth,
        animatorButtonGap,
        animatorHasKeys,
        animatorsReversed,
        animatorGrip,
        animatorSwitch,
        animatorWith,
        animatorsMoved,
        showAnimatorMoreMenu;
import 'timeline_shape_rows_frb.dart';
import 'clip_artwork_binding.dart';
import 'clip_property_edit.dart';
import 'source_rows_frb.dart' show clipSourceControl;
import 'shape_entries.dart';
import 'template_place.dart' show openTemplate;
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeTextAnimator;
import 'timeline_retime_row_frb.dart';
import 'timeline_disclosure.dart' show timelineLayerTwirl;
import 'timeline_text_row_frb.dart';
import 'timeline_tracking_rows_frb.dart';
import 'track_point_menu.dart' show trackingEntries;
import 'timeline_layer_menu_frb.dart' show audioRows, showMenuEntriesAt;
import 'viewer_shapes.dart' show shapePath;

/// The Timeline with no composition open: the placeholder, and a drop target
/// over it.
///
/// Dropping footage here asks for the new comp's settings — opened on the
/// media's own size, rate and length — and each dropped item lands in it as a
/// layer; dropping a composition simply opens that one. Without this the
/// panel was a dead end: the drag lifted, showed its feedback, and dropped
/// into nothing.
class EmptyTimelineDrop extends StatelessWidget {
  final LumitState state;
  const EmptyTimelineDrop({super.key, required this.state});

  @override
  Widget build(BuildContext context) {
    return DragTarget<Object>(
      onWillAcceptWithDetails: (details) =>
          details.data is FootageDragData ||
          details.data is CompDragData ||
          details.data is TemplateDragData,
      onAcceptWithDetails: (details) async {
        switch (details.data) {
          case FootageDragData(:final footage):
            await state.newComposition(context,
                footage: footage,
                endToEnd: !HardwareKeyboard.instance.isShiftPressed);
          case CompDragData(comp: final dropped):
            Provider.of<LumitUiState>(context, listen: false)
                .setSelectedComp(dropped);
          case TemplateDragData(:final path):
            await openTemplate(state,
                Provider.of<LumitUiState>(context, listen: false), path);
        }
      },
      builder: (context, candidate, _) => DropZone(
        lit: candidate.isNotEmpty,
        child: PlaceholderPanel(
          icon: LumitIcon.comp,
          title: l10n.panelCompositingTimeline,
          hint: l10n.timelineEmpty,
        ),
      ),
    );
  }
}

void _effectsMenu(BuildContext context, Offset at, LayerReference layer) {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  if (ui.model.byId(layer.internallayerId)?.info.switches.locked != false) return;
  if (!ui.selectedLayerIds.contains(layer.internallayerId)) ui.setSelection([layer]);
  final text = ui.clipboard.kind == ClipboardKind.effects ? ui.clipboard.text : null;
  showMenuEntriesAt(context, at, [
    MenuEntry.submenu(l10n.addEffect, effectMenuEntries(app, ui, [layer])),
    MenuEntry(l10n.pasteEffect, text == null ? null : () {
      try {
        layer.pasteEffects(text: text, atFrame: ui.playheadFrame.value);
      } catch (_) {
        return;
      }
      app.notifyDocumentChanged();
      ui.model.refresh();
    }, action: 'edit.paste'),
  ]);
}

Widget timelineAddEffect(LumitTheme t, LayerReference layer, {UuidValue? clip}) {
  final path = clip == null ? effectsPath('${layer.internallayerId}') : clipFoldPrefix(clip);
  return _rowGlyph(t.textMuted, (button) {
    final ui = button.read<LumitUiState>();
    final app = button.read<LumitState>();
    showAddEffectMenu(button, (name) {
      final members = clip == null || !ui.timelineClipIds.value.contains(clip.toString())
          ? const <UuidValue>[] : [
              for (final id in ui.timelineClipIds.value)
                if (ui.model.placement(id) case final p? when p.entry.layer == layer) p.clip.id,
            ];
      if (members.length > 1) {
        addEffectsToTargets(app, ui,
            [for (final member in members) (layer: layer, clip: member)], name);
      } else if (ui.addEffect(layer, name, clip: clip)) {
        app.notifyDocumentChanged();
        ui.model.refresh();
      }
    }, category: (layer: layer, clip: clip).audioOnly(ui) ? 'audio' : null);
  }, 'tl-add-effect-$path', onMenu: clip == null
      ? (context, at) => _effectsMenu(context, at, layer)
      : null);
}

Widget timelineSpeedMark(LumitTheme t, String id, VoidCallback show) =>
    _rowGlyph(t.textMuted, (_) => show(), 'tl-speed-$id',
        icon: LumitIcons.speed,
        tip: l10n.tipSpeedGraph,
        action: 'layer.retime.speed');

Widget _rowGlyph(Color ink, void Function(BuildContext) add, String key,
    {void Function(BuildContext, Offset)? onMenu,
    String icon = LumitIcons.addEffect,
    String? tip,
    String? action}) => LumitTooltip(
      message: tip ?? l10n.addEffect,
      action: action,
      child: HoverMark(
        snaps: true,
        builder: (buttonContext, lit) => GestureDetector(
          key: ValueKey<String>(key),
          behavior: HitTestBehavior.opaque,
          onTap: () => add(buttonContext),
          onSecondaryTapUp: onMenu == null ? null :
              (tap) => onMenu(buttonContext, tap.globalPosition),
          child: SizedBox(
            width: iconSize + 6,
            child: glyph.LumitIcon(icon,
                size: iconSize,
                colour: Color.lerp(ink,
                    ThemeScope.of(buttonContext).theme.textPrimary, lit)),
          ),
        ),
      ),
    );

final ValueNotifier<String?> foldEffectRenaming = ValueNotifier(null);

/// One row of a layer's fold-out, in the outline.
///
/// A heading draws its own twirl; a property row draws the same controls the
/// Effect controls panel does, at exactly one lane's height so the two halves of
/// the table stay in step.
class FoldRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final CompositionReference comp;
  final LayerReference layer;
  final LayerFoldRow row;
  final TimelineProperty? presentation;
  final int? layerLabel;
  final bool sound;

  /// Where the value cells go, so they line up under the render-switch group
  /// whatever order the groups are dragged into (docs/07 §4.3).
  final ValueColumn valueColumn;

  /// Where the render-time readout goes, so an effect's measured cost sits
  /// under the same header its layer's does (docs/13 §7.1).
  final ValueColumn timingsColumn;

  /// Where the identity group starts in the current order — the fold-out
  /// hangs off the layer's own twirl, so a group's twirl sits just inside it
  /// rather than at the row's far left.
  final double baseIndent;

  /// Where the layer's eye sits, so a shape layer's entries, fills and
  /// outlines put theirs under it. Null where a panel draws no eyes.
  final double? eyeX;

  /// This row's path, and the selected properties' — the row draws itself
  /// selected when it is among them, and highlighted when a selection sits
  /// *under* it (an effect's heading while one of its parameters is picked).
  final String path;
  final List<String> selectedProperties;

  /// The colour of each other person in a shared project who has this row
  /// selected. The row is tinted in the first one's and carries a bar shared
  /// out between them.
  final List<int> others;

  /// Each selected path's graph line colours, one per axis — the label text
  /// takes them so the outline names its curves (docs/07 §5).
  final Map<String, List<Color>> graphColours;
  final ValueChanged<String> onSelectProperty;

  /// Editing a value (or keying) selects the property too, without the
  /// click-gesture modifiers.
  final ValueChanged<String> onEditProperty;

  /// The keys picked on a row, by index. A value edit on a row with several
  /// moves them all. Null where a panel has no key picking.
  final Set<int> Function(String path)? keysPickedOn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final ValueChanged<String> onToggle;
  final VoidCallback onChanged;

  /// Bypass the one effect a heading names, for a panel that offers the tick.
  /// Null in the layer Timeline, whose effect headings carry none, so a
  /// heading draws exactly as it always has unless a panel asks for it.
  final void Function(String path, bool on)? onSetEnabled;

  /// Add an effect to the stack this heading names, from a glyph on the
  /// heading. [onSetEnabled]'s own shape, and null for the same reason: the
  /// layer Timeline's Effects heading offers no such glyph, because the Effect
  /// controls panel is where a layer's stack is filled. The Audio timeline
  /// passes it on a track's Effects heading, which is the only door to the
  /// track's own rack. The button's own context comes back, so the menu drops
  /// from the glyph rather than from the corner of the panel.
  final void Function(BuildContext at)? onAddEffect;

  /// Twirl these headings open or shut, for an effect's Expand all and Collapse
  /// all. Null where the panel keeps no such thing.
  final void Function(List<String> paths, bool open)? onFoldPaths;

  /// Whether the layer this row belongs to is locked. A locked layer's
  /// rows are still *read* — the numbers are what the document holds and the
  /// curves still draw — but nothing on them can be touched.
  final bool locked;
  final CameraValues camera;

  const FoldRow({
    this.presentation,
    this.layerLabel,
    this.sound = false,
    super.key,
    required this.comp,
    required this.layer,
    required this.row,
    required this.valueColumn,
    required this.timingsColumn,
    required this.baseIndent,
    this.eyeX,
    required this.path,
    required this.selectedProperties,
    required this.graphColours,
    required this.onSelectProperty,
    required this.onEditProperty,
    required this.playheadFrame,
    required this.onSeek,
    required this.onToggle,
    required this.onChanged,
    required this.locked,
    this.others = const [],
    this.onSetEnabled,
    this.onAddEffect,
    this.onFoldPaths,
    this.keysPickedOn,
    this.artwork,
    this.camera = const {},
  });

  void _fan(BuildContext context, bool typed, VoidCallback edit) {
    void keys() => editPickedKeys(keysPickedOn!(path), typed, edit);
    final picks = context.getInheritedWidgetOfExactType<FanScope>();
    if (picks == null || artwork != null) return keys();
    fanEdit(
      context.read<LumitUiState>(),
      context.read<LumitState>().project,
      layerId: '${layer.internallayerId}',
      typed: typed,
      path: path,
      picksOn: keysPickedOn,
      pickedLayers: picks.layersWithKeysOn(path),
      edit: keys,
    );
  }

  @override
  Widget build(BuildContext context) {
    // Just inside the layer's twirl, then one step per level, so a parameter
    // sits under its effect and an effect under Effects.
    final depth = presentation?.depth ?? row.depth;
    final indent = baseIndent + 8.0 + (depth - 1) * 12.0;

    // No per-row change listener: the whole panel repaints from the read model
    // when anything commits, so the numbers shown are the document's.
    final t = ThemeScope.of(context).theme;
    final tint = switch (presentation?.clip) {
      final clip? => switch (shownClipLabel(clip)) {
        final own? => t.labelColour(own),
        null when sound => timelineAudioTint(t, layerLabel ?? 0),
        null => t.labelColour(layerLabel ?? 0),
      },
      null => null,
    };
    final selected = selectedProperties.contains(path);
    final contains =
        !selected && selectedProperties.any((p) => isUnderPath(path, p));
    final theirs = others.isEmpty ? null : t.personColour(others.first);
    // Selection rides on the property's *name* (docs/07 §4.3) — and on any
    // press that *acts* on the row: the stopwatch, the ◄ ◆ ►
    // navigator, a value drag. Touching a row's controls IS choosing it, and
    // before this a value drag on an unselected row moved a curve the graph
    // was not even showing. Pointer-down rather than tap, so the selection —
    // and with it the graph channel — exists before the first drag tick. A
    // modified press is left to the label's own Ctrl/Shift semantics, and a
    // group heading keeps its pick-and-twirl click.
    final picks = row is! FoldGroupRow &&
        row is! FoldClipSourceRow &&
        row is! FoldWaveformRow &&
        row is! FoldExpressionRow;
    // A locked layer's rows are read-only, not hidden: the numbers
    // are still the document's and the curves still draw, but nothing on the
    // row can be touched. The engine refuses the edit anyway, this is what
    // stops the interface offering a gesture that would only be refused.
    //
    // A *group* row is exempt: twirling one open is navigation, not editing,
    // and a locked layer that could not be looked inside would be worse than
    // one that can.
    final body_ = locked && row is! FoldGroupRow && row is! FoldWaveformRow
        ? readOnlyRow(_control(context))
        : picks
            ? HeldFor(
                names: [path],
                child: ParamRowPath(
                  path: path,
                  child: keysPickedOn == null
                      ? _control(context)
                      : ValueEditScope(
                          shares: () => sharesOut(context.read<LumitUiState>(),
                              '${layer.internallayerId}'),
                          run: (typed, edit) => _fan(context, typed, edit),
                          child: _control(context),
                        ),
                ),
              )
            : _control(context);
    final animator = locked ? null : _animatorIndexOf(path);
    final effect = _ownEffectOf(path);
    final body = animator != null
        // An animator's heading takes another's grip dropped on it.
        ? animatorDropTarget(
            layerId: _animatorOwner,
            index: animator,
            onMove: (from) => _writeAnimators(context,
                (list) => animatorsMoved(list, from, animator)),
            child: body_,
          )
        : effect != null
            ? FxDropZone<EffectDrag>(
                accepts: (d) =>
                    d.layer == layer.internallayerId.toString() &&
                    d.effect != effect,
                onDropped: (d, after) {
                  fxMoveEffect(
                      layer, layer.getEffects(), d.effect, effect, after);
                  onChanged();
                },
                child: body_,
              )
            : body_;
    final eye =
        eyeX == null ? null : _shapeEye(context, t) ?? _animatorEye(context);
    final solo = eyeX == null ? null : _animatorSolo(context);
    // **And the row must WIN that press, not merely see it**. The
    // ground under the outline clears the selection on tap, and its comment
    // has always said "a switch or a property still wins its own tap in the
    // arena" — which was true only of rows carrying a gesture recogniser. A
    // `Listener` is not one: it watches pointers and never competes. So a mask
    // row lit up on the press and went out again on the release, when the
    // ground took the tap nothing had claimed. This claims it, for every
    // picking row, which is what makes them all behave alike.
    //
    // Empty `onTap`, because the selecting is done on pointer-down above:
    // being in the arena at all is the whole job. The row's own controls sit
    // inside and win their taps ahead of it.
    final rowInset = t.m.timeline.trayInset;
    final child = propertyRowSurface(t,
      selected: selected,
      contains: contains,
      background: theirs?.withValues(alpha: 0.16) ??
          tint?.withValues(alpha: _clipHeading ? 0.14 : 0.06) ??
          (_clipHeading ? t.m.wash : null),
      leftInset: eye == null ? rowInset : 0,
      onPress: !picks
          ? null
          : () {
              final keys = HardwareKeyboard.instance;
              if (keys.isControlPressed ||
                  keys.isMetaPressed ||
                  keys.isShiftPressed) {
                return;
              }
              onEditProperty(path);
            },
      child: SizedBox(
        height: t.density.laneRow,
        child: Container(
          // Someone else's row keeps their bar under this person's own
          // selection too. Painted over the row, so it moves nothing in it.
          foregroundDecoration: theirs == null
              ? null
              : TheirBar([for (final c in others) t.personColour(c)]),
          // **The trailing inset is the layer rows' own** (`outlineRowTrailing`).
          // A fold row's value cells and its render-time reading sit in the
          // columns the layer rows set, and both are laid out from the right,
          // so a row that kept less space at its trailing end than a layer row
          // pushed every one of them out of column. It kept a bare 4, which was
          // the layer rows' padding before the redesign made it 8 and before the
          // header's inset added the 2 on top; the effect headings' milliseconds
          // stood 6px right of the layer totals they add up to.
          padding: EdgeInsets.only(
              left: eye == null ? (indent - rowInset).clamp(0.0, double.infinity) : 0,
              right: outlineRowTrailing),
          child: eye == null
              ? body
              // The eye in the layer's switch column, the row indented as
              // any other beside it. Expanded, so the row keeps the full height
              // and centres as the rows without an eye do.
              : Stack(fit: StackFit.expand, children: [
                  Padding(padding: EdgeInsets.only(left: indent), child: body),
                  Positioned(
                      left: eyeX,
                      top: 0,
                      bottom: 0,
                      width: switchCellWidth,
                      child: eye),
                  if (solo != null)
                    Positioned(
                        // The solo column, third of the switches.
                        left: eyeX! + 2 * switchCellWidth,
                        top: 0,
                        bottom: 0,
                        width: switchCellWidth,
                        child: solo),
                ]),
        ),
      ),
    );
    final hint = presentation?.hint;
    return hint == null ? child : LumitTooltip(message: hint, child: child);
  }

  bool get _clipHeading => row is FoldGroupRow && path.startsWith('c:') && !path.contains('/');

  /// The eye of a shape layer's entry, or of an item's fill or outline: off
  /// leaves that part out of the picture and keeps it. Null for every other
  /// row, and on a locked layer, which takes no edits.
  Widget? _shapeEye(BuildContext context, LumitTheme t) {
    final (bool, List<BridgeShapeEntry> Function(List<BridgeShapeEntry>))?
        eye = switch (row) {
      FoldShapeRow(:final item) => (
          !item.hidden,
          (e) => e.withItem(
              item.id, (i) => shapeItemWith(i, hidden: !i.hidden)),
        ),
      FoldShapeModifierRow(:final modifier) => (
          !modifier.hidden,
          (e) => e.withModifier(
              modifier.id, (m) => modifierWith(m, hidden: !m.hidden)),
        ),
      FoldShapeGroupRow(:final group) => (
          !group.hidden,
          (e) => e.withGroup(group.id, hidden: !group.hidden),
        ),
      FoldShapeValueRow(:final item?, value: ShapeValue.fillColour) => (
          !item.fillHidden,
          (e) => e.withItem(
              item.id, (i) => shapeItemWith(i, fillHidden: !i.fillHidden)),
        ),
      FoldShapeValueRow(:final item?, value: ShapeValue.strokeColour) => (
          !item.strokeHidden,
          (e) => e.withItem(item.id,
              (i) => shapeItemWith(i, strokeHidden: !i.strokeHidden)),
        ),
      _ => null,
    };
    if (eye == null || locked) return null;
    final (shown, flip) = eye;
    return LumitTooltip(
      message: shown ? l10n.switchVisible : l10n.switchHidden,
      child: GestureDetector(
        key: ValueKey<String>('tl-shape-eye-$path'),
        behavior: HitTestBehavior.opaque,
        onTap: () => writeShapeEntries(layer, onChanged, flip, artwork: artwork),
        child: Center(
          child: glyph.LumitIcon(glyphFor(LumitIcons.visible, on: shown),
              size: iconSize,
              colour: shown ? t.textPrimary : t.textMuted),
        ),
      ),
    );
  }

  /// Copy the effect this heading names — or, when it is one of
  /// several picked, all of them. The Timeline's half of the pair, the
  /// Effect controls panel's heading carrying the other.
  /// The menu a heading opens, or null for a heading with nothing to offer:
  /// an effect's own, Transform's, the Effects rack's and the Masks stack's.
  void Function(BuildContext, Offset)? _headingMenu(String path) {
    final id = layer.internallayerId.toString();
    if (path.startsWith('c:')) {
      final owner = path.split('/').first;
      final clip = owner.substring(2);
      if (path == effectPath(owner, clip)) {
        return (context, at) => showTransformMenu(context, at,
            layer.forGraph(UuidValue.fromString(clip)), onChanged: onChanged);
      }
    }
    if (effectIdOfPath(path) ?? styleIdOfPath(path) case final effectId?) {
      return (context, at) => _effectMenu(context, at, effectId);
    }
    if (path == transformPath(id)) {
      return (context, at) =>
          showTransformMenu(context, at, layer, artwork: artwork, onChanged: onChanged);
    }
    if (path == effectsPath(id)) return (context, at) => _effectsMenu(context, at, layer);
    if (path == masksPath(row.toolClip == null ? id : clipFoldPrefix(row.toolClip!))) return artwork == null ? _masksMenu : null;
    if (_animatorIndexOf(locked ? null : path) case final index?) {
      return (context, at) => _animatorMenu(context, at, index);
    }
    if (path == audioPath(id)) return _audioMenu;
    if (path == trackingPath(id)) {
      return (context, at) => showMenuEntriesAt(
          context, at, trackingEntries(_aboutThisLayer(context), layer));
    }
    return null;
  }

  void _audioMenu(BuildContext context, Offset at) {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = _aboutThisLayer(context);
    final entry = ui.model.byId(layer.internallayerId);
    if (entry == null) return;
    final id = layer.internallayerId.toString();
    final wave = row is FoldGroupRow && ((row as FoldGroupRow).waveform ?? false);
    final fold = onFoldPaths;
    showMenuEntriesAt(context, at, [
      MenuEntry(l10n.foldWaveform, () {
        if (fold == null) {
          onToggle(waveformPath(id));
        } else if (wave) {
          fold([waveformPath(id)], false);
        } else {
          fold([audioPath(id), waveformPath(id)], true);
        }
      }, action: 'reveal.audio', checked: wave),
      MenuEntry.divider(),
      ...audioRows(app, ui, entry),
    ]);
  }

  /// The layer the heading belongs to, selected, so the shell's rows act on
  /// it: a heading outside the selection is about its own layer.
  LumitUiState _aboutThisLayer(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (!ui.selectedLayerIds.contains(layer.internallayerId)) {
      ui.setSelection([layer]);
    }
    return ui;
  }

  /// Masks: a new rectangle the size of the comp, for the pen and the shape
  /// tools to reshape, since the stack has no other way to start one here.
  /// Then Paste and Delete all, as the Effects heading has.
  void _masksMenu(BuildContext context, Offset at) {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final clip = layer.graphClip;
    final picture = clip == null ? null : ui.model.placement(clip.toString())?.clip.placementTransform;
    if (clip != null && picture == null) return;
    final masks = picture?.masks ?? ui.model.byId(layer.internallayerId)?.info.masks ?? const [];
    showMenuEntriesAt(context, at, [
      MenuEntry(
          l10n.menuAddMask,
          locked
              ? null
              : () {
                  final settings = comp.getSettings();
                  try {
                    layer.addMask(
                      mask: BridgeMask(
                        id: const Uuid().v4obj(),
                        name: l10n.maskDefaultName,
                        vertices: shapePath(
                          tool: ToolMode.shapeRectangle,
                          from: (0, 0),
                          to: (
                            picture?.width ?? settings.width.toDouble(),
                            picture?.height ?? settings.height.toDouble()
                          ),
                        ),
                        closed: true,
                        inverted: false,
                        opacity: const BridgeScalar.static_(100),
                        mode: BridgeMaskMode.add,
                        feather: const BridgeScalar.static_(0),
                        vertexFeather: const [],
                        expansion: const BridgeScalar.static_(0),
                        pathKeys: const [],
                      ),
                    );
                  } catch (_) {
                    return;
                  }
                  app.notifyDocumentChanged();
                  onChanged();
                }),
      MenuEntry.divider(),
      MenuEntry(
          l10n.menuPaste,
          ui.clipboard.kind == ClipboardKind.masks && !locked
              ? () => pasteMasksOnto(app, ui, [layer])
              : null,
          action: 'edit.paste'),
      MenuEntry.divider(),
      MenuEntry(
          l10n.deleteAllMasks,
          masks.isEmpty || locked
              ? null
              : () {
                  asOneUndoStep(app.project, () {
                    for (final mask in masks) {
                      try {
                        layer.deleteMask(id: mask.id);
                      } catch (_) {}
                    }
                  });
                  app.notifyDocumentChanged();
                  onChanged();
                }),
    ]);
  }

  VoidCallback? _deletePickedShapes(BuildContext context) =>
      !selectedProperties.contains(path)
          ? null
          : () {
              final app = Provider.of<LumitState>(context, listen: false);
              final ui = Provider.of<LumitUiState>(context, listen: false);
              asOneUndoStep(app.project,
                  () => deleteShapeEntriesAt(ui, selectedProperties));
              app.notifyDocumentChanged();
              onChanged();
            };

  /// What can be done to the effect or style this heading names, the same as
  /// its heading in Effect controls. Null once it has gone.
  EffectCommands? _effectCommands(BuildContext context, String id) {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final root = path.split('/').first;
    final group =
        root.startsWith('g:') ? UuidValue.fromString(root.substring(2)) : null;
    final clip =
        root.startsWith('c:') ? UuidValue.fromString(root.substring(2)) : null;
    final style = styleIdOfPath(path) != null;
    final entry = ui.model.byId(layer.internallayerId)?.info;
    final List<BridgeEffectInstanceInfo> infos;
    if (clip != null) {
      infos = [
        for (final e in layer.getClipEffects(clip: clip, onCompClock: true))
          e.getInfo(),
      ];
    } else if (group != null) {
      infos = ui.model.groups.where((g) => g.id == group).firstOrNull?.effects ??
          const [];
    } else {
      infos = (style ? entry?.styles : entry?.effects) ?? const [];
    }
    final info = infos.where((e) => '${e.id}' == id).firstOrNull;
    if (info == null) return null;
    return EffectCommands(
      info: info,
      layer: layer,
      comp: comp,
      style: style,
      group: group,
      clip: clip,
      picked: group != null || clip != null
          ? null
          : () => [
                for (final e in ui.model.layers)
                  for (final (style, of, list) in [
                    (false, effectPath, e.info.effects),
                    (true, stylePath, e.info.styles),
                  ])
                    for (final fx in list)
                      if (selectedProperties.contains(
                          of('${e.layer.internallayerId}', '${fx.id}')))
                        (layer: e.layer, info: fx, style: style),
              ],
      onStackChanged: () {
        app.notifyDocumentChanged();
        onChanged();
      },
    );
  }

  void _effectMenu(BuildContext context, Offset at, String id) {
    final commands = _effectCommands(context, id);
    if (commands == null) return;
    final root = path.split('/').first;
    final fold = onFoldPaths;
    commands.showMenu(
      context,
      at,
      onStartRename: commands.group == null && commands.clip == null
          ? () => foldEffectRenaming.value = path
          : null,
      onFoldAll: fold == null
          ? null
          : (open) => fold([
                for (final e in commands.onStack
                    ? Provider.of<LumitUiState>(context, listen: false)
                            .model
                            .byId(layer.internallayerId)
                            ?.info
                            .effects ??
                        const <BridgeEffectInstanceInfo>[]
                    : [commands.info])
                  effectPath(root, '${e.id}'),
              ], open),
    );
  }

  String? _ownEffectOf(String path) {
    final id = layer.internallayerId.toString();
    final effect = effectIdOfPath(path);
    return locked || effect == null || path != effectPath(id, effect)
        ? null
        : effect;
  }

  Widget _effectDraggable(BuildContext context, String label, Widget child) {
    final effect = _ownEffectOf(path);
    if (effect == null) return child;
    return Draggable<EffectDrag>(
      key: ValueKey<String>('tl-fx-drag-$path'),
      data: (layer: layer.internallayerId.toString(), effect: effect),
      affinity: Axis.vertical,
      dragAnchorStrategy: pointerDragAnchorStrategy,
      feedback: fxDragChip(ThemeScope.of(context).theme, label),
      childWhenDragging: Opacity(opacity: 0.4, child: child),
      child: child,
    );
  }

  int? _animatorIndexOf(String? path) {
    if (path == null) return null;
    final stem = '${animatorsPath(layer.internallayerId.toString())}/';
    if (!path.startsWith(stem)) return null;
    return int.tryParse(path.substring(stem.length));
  }

  String get _animatorOwner => (artwork?.target.clip ?? layer.internallayerId).toString();

  Widget _animatorButtons(Widget child) {
    final buttons = SizedBox(
      width: animatorButtonsWidth,
      child: artwork == null ? child :
          SingleChildScrollView(scrollDirection: Axis.horizontal, child: child),
    );
    return artwork == null ? buttons : Flexible(child: buttons);
  }

  void _editLayer(void Function(LayerReference) write) {
    if (artwork case final binding?) {
      binding.edit(write);
    } else {
      write(layer);
    }
    onChanged();
  }

  /// The layer's animators changed by [change], written back as one step.
  void _writeAnimators(BuildContext context,
      List<BridgeTextAnimator> Function(List<BridgeTextAnimator>) change) {
    final animators = layer.getText()?.animators;
    if (animators == null) return;
    final ui = context.read<LumitUiState>();
    _editLayer((content) => writeTextAnimatorList(
        content, change(animators), ui: ui));
  }

  /// The animator an animator heading names, as the document holds it.
  /// Read from the model the panels already hold, not from the engine: a
  /// heading asks on every build.
  BridgeTextAnimator? _animatorAt(BuildContext context, int index) {
    final animators = artwork?.info.textAnimators ?? Provider.of<LumitUiState>(context, listen: false)
        .model
        .byId(layer.internallayerId)
        ?.info
        .textAnimators;
    return animators == null || index >= animators.length
        ? null
        : animators[index];
  }

  /// An animator heading's eye, in the layer's eye column as a shape
  /// entry's is. Null on every other row and on a locked layer.
  Widget? _animatorEye(BuildContext context) {
    if (row is! FoldGroupRow || locked) return null;
    final index = _animatorIndexOf(path);
    final a = index == null ? null : _animatorAt(context, index);
    if (index == null || a == null) return null;
    return Center(
      child: animatorSwitch(context,
          key: 'tl-anim-eye-$index',
          solo: false,
          on: a.enabled,
          onTap: () => _writeAnimators(context, (list) => [
                for (var i = 0; i < list.length; i++)
                  i == index
                      ? animatorWith(list[i], enabled: !list[i].enabled)
                      : list[i],
              ])),
    );
  }

  /// Its solo, in the layer's solo column.
  Widget? _animatorSolo(BuildContext context) {
    if (row is! FoldGroupRow || locked) return null;
    final index = _animatorIndexOf(path);
    final a = index == null ? null : _animatorAt(context, index);
    if (index == null || a == null) return null;
    return Center(
      child: animatorSwitch(context,
          key: 'tl-anim-solo-$index',
          solo: true,
          on: a.solo,
          onTap: () => _writeAnimators(context, (list) => [
                for (var i = 0; i < list.length; i++)
                  i == index
                      ? animatorWith(list[i], solo: !list[i].solo)
                      : list[i],
              ])),
    );
  }

  bool _solid(BuildContext context) =>
      switch (context.read<LumitUiState>().model.byId(layer.internallayerId)) {
        final entry? => meshKindOf(entry.info) == BridgeLayerKind.model,
        null => false,
      };

  /// An animator heading's More menu, from its button or a right-click.
  void _animatorMenu(BuildContext context, Offset at, int index) {
    final animators = layer.getText()?.animators;
    if (animators == null || index >= animators.length) return;
    showAnimatorMoreMenu(context, at,
        layerId: _animatorOwner,
        renameScope: 'tl',
        comp: comp,
        animators: animators,
        index: index,
        write: (next) => _writeAnimators(context, (_) => next));
  }

  /// A heading's name, which an effect's Rename turns into its editor in place.
  Widget _headingName(
      BuildContext context, String label, bool named, double lit) {
    final t = ThemeScope.of(context).theme;
    final text = Text(named ? label : t.propertyCase(label),
        style:
            t.body.copyWith(color: Color.lerp(t.body.color, t.textPrimary, lit)),
        overflow: TextOverflow.ellipsis);
    // An animator's name: double-click to rename, Enter keeps, Esc goes back.
    if (_animatorIndexOf(path) case final index?) {
      final key = 'tl:$_animatorOwner/$index';
      return ValueListenableBuilder<String?>(
        valueListenable: animatorRenaming,
        builder: (context, renaming, _) => renaming != key
            ? DoubleClickListener(
                key: ValueKey<String>('tl-anim-name-$index'),
                onDoubleClick: () => animatorRenaming.value = key,
                child: text,
              )
            // As wide as the heading leaves it, so a long name can be read.
            : LayoutBuilder(
                builder: (context, box) => Align(
                alignment: AlignmentDirectional.centerStart,
                child: FxRenameField(
                  initial: label,
                  width: box.maxWidth.isFinite
                      ? (box.maxWidth - 4).clamp(80.0, 600.0)
                      : null,
                  onDone: (name) {
                    animatorRenaming.value = null;
                    _writeAnimators(context, (list) => animatorsRenamed(list, index, name));
                  },
                  onCancel: () => animatorRenaming.value = null,
                ),
              ),
            ),
      );
    }
    final id = effectIdOfPath(path) ?? styleIdOfPath(path);
    if (id == null) return text;
    return ValueListenableBuilder<String?>(
      valueListenable: foldEffectRenaming,
      builder: (context, renaming, _) => renaming != path
          ? text
          : Align(
              alignment: AlignmentDirectional.centerStart,
              child: FxRenameField(
                initial: label,
                onDone: (name) {
                  foldEffectRenaming.value = null;
                  _effectCommands(context, id)?.rename(name);
                },
                onCancel: () => foldEffectRenaming.value = null,
              ),
            ),
    );
  }

  Widget _control(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final off = switchedOffRow(row, camera);
    return switch (row) {
      FoldAnimationRow(:final parent, :final lane, :final weight, :final scalars, :final expanded) =>
        AnimationLaneControl(
          colour: foldRowIsColour(parent),
          parent: (artwork?.placement.propertyPath(path) ?? path).split('/lane/').first,
          lane: lane,
          weight: weight,
          scalars: artwork == null ? scalars : scalars.map(artwork!.placement.onProgrammeClock).toList(),
          comp: artwork == null ? comp
              : onClock(artwork!.host, artwork!.target.layer),
          onSeek: artwork?.ui.scrubTo ?? onSeek,
          onChanged: onChanged,
          select: (_) => onSelectProperty(path),
          selected: selectedProperties.contains(path),
          column: valueColumn,
          switchedOff: off != null,
          offReason: off == null ? null : switchedOffWhy(off, camera),
          expanded: weight ? null : expanded,
          onToggle: () => onFoldPaths == null
              ? onToggle(path)
              : onFoldPaths!([path], !expanded),
        ),
      // The expression over a keyed row, named beneath it; its lane holds
      // the text.
      FoldExpressionRow() => Padding(
          padding: const EdgeInsets.only(left: 22),
          child: Align(
            alignment: Alignment.centerLeft,
            child: Text(
              t.propertyCase(l10n.fxExpression),
              style: t.body.copyWith(
                  color: off == null ? t.textMuted : t.textDisabled),
              overflow: TextOverflow.ellipsis,
            ),
          ),
        ),
      // The lane-mode chip (the board's per-layer Wave / Spectral
      // chips): which of the three pictures this layer's lane draws. On the
      // lane's own outline row, listening to the session store itself, so a
      // tap repaints this chip and its lane and rebuilds nothing else.
      FoldClipSourceRow(:final clip, :final field) =>
        clipSourceControl(context, comp, layer, clip, field, onChanged, locked: locked),
      FoldWaveformRow() => Align(
          alignment: Alignment.centerRight,
          child: ListenableBuilder(
            listenable: laneModes,
            builder: (context, _) {
              final id = layer.internallayerId.toString();
              final mode = laneModes.of(id);
              return LumitTooltip(
                message: l10n.laneModeTooltip,
                child: HoverMark(
                  snaps: true,
                  builder: (context, lit) => GestureDetector(
                    key: ValueKey<String>('tl-lane-mode-$id'),
                    behavior: HitTestBehavior.opaque,
                    onTap: () => laneModes.cycle(id),
                    child: Container(
                      padding: const EdgeInsets.symmetric(
                          horizontal: 5, vertical: 1),
                      decoration: BoxDecoration(
                        border: Border.all(color: t.hairlineStrong),
                        borderRadius: BorderRadius.circular(t.tokens.rSm),
                      ),
                      child: Text(
                        switch (mode) {
                          LaneMode.wave => l10n.laneModeWave,
                          LaneMode.stack => l10n.laneModeStack,
                          LaneMode.spectral => l10n.laneModeSpectral,
                        },
                        style: t.mono.copyWith(
                            fontSize: 9,
                            color: Color.lerp(
                                t.textSecondary, t.textPrimary, lit)),
                      ),
                    ),
                  ),
                ),
              );
            },
          ),
        ),
      FoldGroupRow(
        :final path,
        :final label,
        :final open,
        :final enabled,
        :final named,
        :final shown
      ) =>
        HoverMark(
          snaps: true,
          builder: (_, lit) => GestureDetector(
            key: ValueKey<String>('tl-group-$path'),
            behavior: HitTestBehavior.opaque,
            // **A heading is picked as well as twirled**. Until this, a
            // click on one only twirled, so an effect could not be selected here
            // at all and Copy had nothing to take. A plain click still opens the
            // heading, because that is what it has always done and the fold is
            // how the outline is navigated; a *modified* click only picks, so
            // Ctrl- and Shift-clicking a run of effects does not flap every one
            // of them open on the way past.
            //
            // An effect's own heading only picks, whatever the click. Its name
            // is the thing being chosen, here and in the effect controls, so
            // choosing an open effect must not fold it away.
            onTap: () {
              if (row case FoldGroupRow(effectTarget: (layer: final owner, clip: final clip?))
                  when _clipHeading && !isModifiedClick) {
                context.read<LumitUiState>().selectTimelineClip(owner, clip);
              }
              onSelectProperty(path);
              if (!isModifiedClick && !_clipHeading && effectIdOfPath(path) == null) {
                onToggle(path);
              }
            },
            // An *effect's* heading offers to copy the picked effects. The other
            // headings — Transform, Effects, Masks, Audio — are groupings rather
            // than things that can be copied, and `effectIdOfPath` is what tells
            // them apart: only an effect's path carries an id.
            onSecondaryTapUp: switch (_headingMenu(path)) {
              final menu? => (details) =>
                  menu(context, details.globalPosition),
              null => null,
            },
            child: Row(
              children: [
                // The effect's own bypass, where a panel offers it: this heading
                // is the only place a clip's effect can be switched off, since a
                // clip is nobody's subject in the Effect controls panel.
                if (enabled != null && onSetEnabled != null) ...[
                  fxEnableSwitch(
                    id: path,
                    on: enabled,
                    onChanged: (on) => onSetEnabled!(path, on),
                  ),
                  const SizedBox(width: 2),
                ],
                if (shown != null) ...[
                  fxEnableSwitch(
                    id: path,
                    on: shown,
                    onChanged: (on) {
                      final part = path.split('/').last;
                      setModelPartShown(layer, part, on);
                      onChanged();
                    },
                  ),
                  const SizedBox(width: 2),
                ],
                if (_clipHeading)
                  timelineLayerTwirl(t, path, open, () => onToggle(path))
                else TwirlSweep(
                  open: open,
                  onToggle: () => onToggle(path),
                  child: GestureDetector(
                  key: ValueKey<String>('tl-twirl-$path'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => onToggle(path),
                  child: SizedBox(
                    // Wider than the glyph: the twirl is now the only way to open
                    // a heading, so it has to be worth aiming at.
                    width: iconSize + 6,
                    child: TwirlTurn(
                      open: open,
                      child: glyph.LumitIcon(
                        open ? LumitIcons.collapse : LumitIcons.expand,
                        size: iconSize,
                        colour: open
                            ? t.textPrimary
                            : Color.lerp(t.textMuted, t.textPrimary, lit),
                      ),
                    ),
                  ),
                )),
                const SizedBox(width: 4),
                // An effect's own heading carries what that effect cost, in the
                // render-time column with the layer totals (docs/13 §7.1). Every
                // other heading — Transform, Effects, Audio — is a grouping
                // rather than a thing that renders, so it carries nothing.
                //
                // **Expanded, and no Spacer.** A `Flexible` label beside a
                // `Spacer` splits the free space between them, which put the
                // number halfway across the row instead of in the column: two
                // flex children share, they do not queue. One Expanded label
                // takes the space, and the cell that follows lands hard right —
                // where the layer rows' numbers are.
                if (effectIdOfPath(path) case final String effectId
                    when timingsColumn.width > 0) ...[
                  Expanded(
                      child: _effectDraggable(context, label,
                          _headingName(context, label, named, lit))),
                  Padding(
                    padding: EdgeInsets.only(right: timingsColumn.rightInset),
                    child: SizedBox(
                      width: timingsColumn.width,
                      child: TimingsCell(effectId: effectId),
                    ),
                  ),
                ] else if (!locked &&
                    path ==
                        animatorsPath(layer.internallayerId.toString())) ...[
                  Expanded(child: _headingName(context, label, named, lit)),
                  // Its button starts where the animators' Add does.
                  _animatorButtons(Align(
                      alignment: AlignmentDirectional.centerStart,
                      child: RowButton(
                    key: ValueKey<String>('tl-text-animate-$path'),
                    label: l10n.textAnimatorAdd,
                    arrow: true,
                    onTap: (at) async {
                      // The font's axes are in the menu, so they are asked
                      // for before it opens.
                      final style = layer.getText()?.style;
                      if (style != null) {
                        await fontAxesReady(style.family, style.face);
                      }
                      if (!context.mounted) return;
                      showMenuAt<void>(
                        context: context,
                        position: at,
                        width: 190,
                        rows: (close) => animateMenuRows(
                          context: context,
                          close: () => close(null),
                          layer: layer,
                          solid: _solid(context),
                          onChanged: onChanged,
                          comp: comp,
                          frame: rowPlayhead(context).value,
                          onAdd: artwork == null ? null : (animators) =>
                              _editLayer((content) => addTextAnimator(content, adding: animators)),
                        ),
                      );
                    },
                  ),
                  )),
                  const SizedBox(width: 6),
                  SizedBox(width: valueColumn.width),
                ] else if (_animatorIndexOf(locked ? null : path)
                    case final index?) ...[
                  // Held on its grip or its name and moved up or down, it
                  // moves among the layer's animators.
                  Expanded(
                    child: animatorDraggable(context,
                        layerId: _animatorOwner,
                        index: index,
                        name: label,
                        child: Row(children: [
                          animatorGrip(context, key: 'tl-anim-grip-$index'),
                          Flexible(
                              child: _headingName(context, label, named, lit)),
                        ])),
                  ),
                  _animatorButtons(Row(children: [
                  RowButton(
                    key: ValueKey<String>('tl-text-animator-add-$path'),
                    label: l10n.shapeOpAdd,
                    arrow: true,
                    onTap: (at) async {
                      final document = layer.getText();
                      if (document == null ||
                          index >= document.animators.length) {
                        return;
                      }
                      await fontAxesReady(
                          document.style.family, document.style.face);
                      if (!context.mounted) return;
                      showMenuAt<void>(
                        context: context,
                        position: at,
                        width: 170,
                        rows: (close) => animatorAddMenuRows(
                          close: () => close(null),
                          animators: document.animators,
                          index: index,
                          style: document.style,
                          solid: false,
                          put: (next) => _editLayer(
                              (content) => writeTextAnimator(content, index, next)),
                        ),
                      );
                    },
                  ),
                  const SizedBox(width: 8),
                  LumitTooltip(
                    message: l10n.textAnimatorMoreTip,
                    child: RowButton(
                      key: ValueKey<String>('tl-text-animator-more-$path'),
                      label: l10n.textAnimatorMore,
                      arrow: true,
                      onTap: (at) => _animatorMenu(context, at, index),
                    ),
                  ),
                  // Reverse, beside More, when the animator has keys.
                  if (_animatorAt(context, index) case final a? when animatorHasKeys(a))
                    ...[
                      SizedBox(width: animatorButtonGap(afterArrow: true)),
                      RowButton(
                        key: ValueKey<String>('tl-text-animator-reverse-$path'),
                        label: l10n.textAnimatorReverse,
                        onTap: (_) => _writeAnimators(context,
                            (list) => animatorsReversed(list, index)),
                      ),
                      SizedBox(width: animatorButtonGap(afterArrow: false)),
                    ]
                  else
                    SizedBox(width: animatorButtonGap(afterArrow: true)),
                  RowButton(
                    key: ValueKey<String>('tl-text-animator-remove-$path'),
                    label: l10n.textAnimatorRemove,
                    onTap: (_) => _writeAnimators(context, (list) => [
                          for (var i = 0; i < list.length; i++)
                            if (i != index) list[i],
                        ]),
                  ),
                  ])),
                  const SizedBox(width: 6),
                  SizedBox(width: valueColumn.width),
                ] else if (!locked &&
                    path == contentsPath(layer.internallayerId.toString())) ...[
                  Expanded(
                    child: Text(t.propertyCase(label),
                        style: t.body.copyWith(
                            color:
                                Color.lerp(t.body.color, t.textPrimary, lit)),
                        overflow: TextOverflow.ellipsis),
                  ),
                  RowButton(
                    key: ValueKey<String>('tl-shape-global-add-button-$path'),
                    label: l10n.shapeGlobalAdd,
                    arrow: true,
                    onTap: (at) => showMenuAt<void>(
                      context: context,
                      position: at,
                      width: 150,
                      rows: (close) =>
                          globalAddRows(() => close(null), layer, onChanged,
                              artwork: artwork),
                    ),
                  ),
                  const SizedBox(width: 6),
                  SizedBox(width: valueColumn.width),
                ] else if (_clipHeading) ...[
                  Expanded(child: _headingName(context, label, named, lit)),
                  if (presentation case TimelineProperty(repeated: true, clip: final clip?))
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 6),
                      child: Text(context.read<LumitUiState>().model
                          .heldTimecode(clip.startFrame.toInt()), style: t.mono),
                    ),
                ] else
                  Flexible(
                      child: _effectDraggable(context, label,
                          _headingName(context, label, named, lit))),
                // The glyph that fills the rack this heading names, where a
                // panel offers one. It sits after the word, so the heading reads
                // as what it is and the button as what it does.
                if (onAddEffect case final add? when !locked)
                  _rowGlyph(t.textMuted, add, 'atl-track-add-effect-${layer.internallayerId}')
                else if (row case FoldGroupRow(effectTarget: final target?) when !locked)
                  timelineAddEffect(t, target.layer, clip: target.clip),
              ],
            ),
          ),
        ),
      FoldTransformRow(:final group, :final transform, :final placement) => TransformRowFrb(
          comp: comp,
          layer: layer,
          artwork: artwork,
          placement: placement,
          transform: transform,
          group: group,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          keyPrefix: 'tl-tf',
          rowPadding: EdgeInsets.zero,
          valueColumn: valueColumn,
          onLabelTap: () => onSelectProperty(path),
          graphColours: graphColours[path],
        ),
      FoldGroupSettingRow(:final group, :final setting) => GroupSettingRowFrb(
          comp: comp,
          group: group,
          setting: setting,
          valueColumn: valueColumn,
          onSeek: onSeek,
        ),
      FoldSettingRow(:final setting, :final info) => LayerSettingRowFrb(
          layer: layer,
          artwork: artwork,
          setting: setting,
          light: info.light,
          material: info.material,
          acceptsLights: info.switches.acceptsLights,
          orient: info.transform.orient,
          threeD: info.switches.threeD,
          kind: info.kind,
          valueColumn: valueColumn,
          keyPrefix: 'tl-tf',
          onChanged: onChanged,
        ),
      FoldEffectParamRow() => _TimelineParamRow(
          nameGroup: presentation?.group,
          artwork: artwork,
          comp: comp,
          layer: layer,
          row: row as FoldEffectParamRow,
          camera: camera,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          onLabelTap: () => onSelectProperty(path),
          graphColour: graphColours[path]?.firstOrNull,
        ),
      FoldFlowRow() => _FlowRow(
          onLabelTap: () => onSelectProperty(path),
          comp: comp,
          layer: layer,
          row: row as FoldFlowRow,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
        ),
      FoldVolumeRow(:final scalar, :final clip) => _VolumeRow(
          label: clip == null ? null : t.propertyCase(l10n.audioGain),
          rowKey: clip == null ? 'tl-volume' : path,
          max: clip == null ? 12 : 24,
          write: clip == null ? null : (v) {
            final batch = ClipPropertyEdit.of(context);
            if (batch == null || scalar == null) {
              layer.setClipGainKeys(clip: clip, value: v);
              return;
            }
            asOneUndoStep(context.read<LumitState>().project, () {
              for (final member in batch.members) {
                if (member.row case FoldVolumeRow(scalar: final other?)) {
                  final next = member.clip.id == clip ? v :
                      batch.scalar(comp, member.clip, scalar, v, other);
                  if (next != null) {
                    member.layer.setClipGainKeys(clip: member.clip.id, value: next);
                  }
                }
              }
            });
          },
          comp: comp,
          layer: layer,
          scalar: scalar,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
        ),
      FoldPanRow(:final scalar) => _VolumeRow(
          comp: comp,
          layer: layer,
          scalar: scalar,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          label: t.propertyCase(l10n.audioPan),
          rowKey: 'tl-pan',
          write: (v) => layer.setPan(value: v),
          min: -100,
          max: 100,
          decimals: 0,
          suffix: null,
          speed: 0.5,
          reading: (v) => panLabel(v.toDouble()),
        ),
      FoldGainRow(:final db) => _GainRow(
          layer: layer,
          db: db,
          valueColumn: valueColumn,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
        ),
      FoldSendRow(:final send, :final bus) => ParamRowExtras(
        rows: (close) => [
          muteSendRow(layer, send, close: close, onChanged: onChanged),
        ],
        child: Opacity(
        opacity: send.muted ? dimmedRowOpacity : 1,
        child: _VolumeRow(
          comp: comp,
          layer: layer,
          scalar: send.level,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          label: bus,
          rowKey: 'tl-send-${send.bus}',
          write: (v) => writeSend(layer, send.bus, level: v),
          trailing: HouseButton(
            key: ValueKey<String>('tl-send-pre-${send.bus}'),
            small: true,
            frameless: true,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            onPressed: () {
              writeSend(layer, send.bus, pre: !send.pre);
              onChanged();
            },
            child: Text(send.pre ? l10n.audioSendPre : l10n.audioSendPost),
          ),
        ),
        ),
      ),
      FoldTextRow(:final source) => ValueListenableBuilder<int>(
          valueListenable:
              artwork?.playhead ?? context.read<LumitUiState>().playheadFrame,
          builder: (_, frame, __) => TimelineTextRow(
            artwork: artwork,
            comp: comp,
            layer: layer,
            source: source,
            valueColumn: valueColumn,
            playheadFrame: frame,
            onSeek: onSeek,
            onChanged: () {
              onEditProperty(path);
              onChanged();
            },
            onLabelTap: () => onSelectProperty(path),
          ),
        ),
      FoldRetimeRow(:final scalar, :final placement) => RetimeRow(
          comp: comp,
          layer: layer,
          scalar: scalar,
          placement: placement,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: onChanged,
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldTrackPointRow(:final point) => TrackPointRow(
          key: ValueKey<String>('tl-track-point-${point.id}'),
          layer: layer,
          point: point,
          valueColumn: valueColumn,
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldMaskRow(:final mask) => MaskRow(
          comp: comp,
          layer: layer,
          artwork: artwork,
          mask: mask,
          valueColumn: valueColumn,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldMaskValueRow(:final mask, :final value, :final vertex) =>
        MaskValueRow(
          nameGroup: presentation?.group,
          onLabelTap: () => onSelectProperty(path),
          comp: comp,
          layer: layer,
          artwork: artwork,
          mask: mask,
          value: value,
          vertex: vertex,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
        ),
      FoldShapeRow(:final item, :final open) => ShapeItemRow(
          artwork: artwork,
          comp: comp,
          layer: layer,
          item: item,
          valueColumn: valueColumn,
          onChanged: onChanged,
          open: open,
          onToggle: () => onToggle(path),
          onLabelTap: () => onSelectProperty(path),
          onDeletePicked: _deletePickedShapes(context),
        ),
      FoldShapeModifierRow(:final modifier, :final open) => ShapeModifierRow(
          artwork: artwork,
          layer: layer,
          modifier: modifier,
          valueColumn: valueColumn,
          onChanged: onChanged,
          open: open,
          onToggle: () => onToggle(path),
          onLabelTap: () => onSelectProperty(path),
          onDeletePicked: _deletePickedShapes(context),
        ),
      FoldShapeGroupRow(:final group, :final open) => ShapeGroupRow(
          artwork: artwork,
          layer: layer,
          group: group,
          valueColumn: valueColumn,
          onChanged: onChanged,
          open: open,
          onToggle: () => onToggle(path),
          onLabelTap: () => onSelectProperty(path),
          onDeletePicked: _deletePickedShapes(context),
        ),
      FoldShapePaintRow(:final item, :final modifier, :final which) =>
        ShapePaintRow(
          artwork: artwork,
          layer: layer,
          item: item,
          modifier: modifier,
          which: which,
          valueColumn: valueColumn,
          onChanged: onChanged,
        ),
      FoldShapeValueRow(:final item, :final modifier, :final value, :final stop) =>
        ShapeValueRow(
          nameGroup: presentation?.group,
          artwork: artwork,
          comp: comp,
          layer: layer,
          item: item,
          modifier: modifier,
          value: value,
          stop: stop,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: onChanged,
        ),
      FoldAnimatorSettingRow(
        :final index,
        :final animator,
        :final setting,
        :final selector
      ) =>
        AnimatorSettingRow(
          layer: layer,
          artwork: artwork,
          index: index,
          animator: animator,
          setting: setting,
          selector: selector,
          valueColumn: valueColumn,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldAnimatorLinkRow(
        :final index,
        :final animator,
        :final others,
        :final offset
      ) =>
        AnimatorLinkRow(
          layer: layer,
          artwork: artwork,
          index: index,
          animator: animator,
          others: others,
          offset: offset,
          valueColumn: valueColumn,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldAnimatorValueRow(
        :final index,
        :final animator,
        :final value,
        :final selector
      ) =>
        AnimatorValueRow(
          nameGroup: presentation?.group,
          comp: comp,
          layer: layer,
          artwork: artwork,
          index: index,
          animator: animator,
          value: value,
          selector: selector,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: () {
            onEditProperty(path);
            onChanged();
          },
          onLabelTap: () => onSelectProperty(path),
        ),
      FoldStrokeValueRow(:final stroke, :final value) => StrokeValueRow(
          nameGroup: presentation?.group,
          artwork: artwork,
          comp: comp,
          layer: layer,
          stroke: stroke,
          value: value,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: onChanged,
        ),
      FoldStrokeRow(:final stroke) => StrokeRow(
          artwork: artwork,
          comp: comp,
          layer: layer,
          stroke: stroke,
          valueColumn: valueColumn,
          onChanged: onChanged,
        ),
      FoldPuppetPinRow(:final pin) => PuppetPinRow(
          artwork: artwork,
          layer: layer,
          pin: pin,
          valueColumn: valueColumn,
          onChanged: onChanged,
        ),
      FoldPuppetValueRow(:final pin, :final value) => PuppetPinValueRow(
          nameGroup: presentation?.group,
          artwork: artwork,
          comp: comp,
          layer: layer,
          pin: pin,
          value: value,
          valueColumn: valueColumn,
          playheadFrame: playheadFrame,
          onSeek: onSeek,
          onChanged: onChanged,
        ),
    };
  }
}

/// One effect parameter in the Timeline. It owns the staging for its own drag,
/// which is all the state a single row needs — no stack is read to *display*:
/// the value rides in on the fold row from the read model, and a drag
/// in flight overlays its staged value on top.
class _TimelineParamRow extends StatefulWidget {
  final String? nameGroup;
  final ClipArtworkBinding? artwork;
  final CompositionReference comp;
  final LayerReference layer;
  final FoldEffectParamRow row;
  final CameraValues camera;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final VoidCallback? onLabelTap;
  final Color? graphColour;

  const _TimelineParamRow({
    this.nameGroup,
    required this.comp,
    required this.layer,
    required this.row,
    required this.camera,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.onLabelTap,
    this.graphColour,
    this.artwork,
  });

  @override
  State<_TimelineParamRow> createState() => _TimelineParamRowState();
}

class _TimelineParamRowState extends State<_TimelineParamRow> with Outlived {
  final EffectStackEditor _editor = EffectStackEditor();

  @override
  void dispose() {
    // The editor's preview throttle owns a timer; a row unmounted mid-drag
    // (a twirl shutting, a layer deleted) must not leave it ticking.
    _editor.clear();
    super.dispose();
  }

  void _resetMaterialRow(FoldEffectParamRow row) {
    void reset(LayerReference layer, UuidValue id) {
      for (final instance in layer.getMaterials()) {
        if (instance.id() != id) continue;
        try {
          layer.resetMaterialRow(material: instance, param: row.param.id);
        } catch (_) {}
        break;
      }
    }
    if (widget.artwork case final artwork?) {
      artwork.editToolItem(row.info.id, reset);
    } else {
      reset(widget.layer, row.info.id);
    }
    widget.onChanged();
  }

  @override
  Widget build(BuildContext context) {
    final row = widget.row;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final artwork = widget.artwork;
    void write(UuidValue effect, Map<String, BridgeEffectValue> values) {
      final batch = ClipPropertyEdit.of(context);
      if (batch != null && row.clip != null && artwork == null) {
        asOneUndoStep(context.read<LumitState>().project, () {
          for (final member in batch.members) {
            if (member.row case final FoldEffectParamRow peer) {
              final next = peer.clip == row.clip ? values :
                  batch.effect(widget.comp, member.clip, row, peer, values);
              if (next.isNotEmpty) {
                _editor.writeAll(member.layer, peer.info.id, next,
                    clip: peer.clip, onCompClock: peer.onCompClock);
              }
            }
          }
        });
      } else if (artwork == null) {
        _editor.writeAll(widget.layer, effect, values,
            clip: row.clip, onCompClock: row.onCompClock);
      } else {
        artwork.editToolItem(effect, (layer, id) => _editor.writeAll(layer, id, values));
      }
      setState(() {});
      widget.onChanged();
    }
    // A group header's row: the editor's third place to read a stack
    // from — the commit still goes through the carrier layer, where the
    // engine's shared instance lookup routes it to the group's own op.
    _editor.groupStack = switch (row.group) {
      final g? => () => widget.comp.getGroupEffects(group: g),
      null => null,
    };
    // A clip's row: the fourth place a stack can be read from, and the commit
    // routes to the clip's own list by the same shared lookup.
    _editor.drivers = row.driver;
    _editor.clipStack = switch (row.clip) {
      final c? => () =>
          widget.layer.getClipEffects(clip: c, onCompClock: row.onCompClock,
              includeTransform: row.info.id == c),
      null => null,
    };
    final owner = widget.layer.internallayerId;
    final camera = widget.camera;
    final rows = switchedOffRows(row.info, camera);
    final off = switchedOffRow(row, camera) != null;
    return EffectParamRowFrb(
      key: ValueKey<String>('tl-fx-${row.info.id}-${row.param.id}'),
      // A row of the layer's own stack or styles, or on a copy the control
      // of the template placed there. A clip's, a group's, a material's, a
      // model's and a driver's rows are not the template's to name.
      controlRow: effectControlRow(
        owner,
        row.info.id,
        row.param,
        inputs: row.inputs,
        copy: row.inputs
            ? ui.model.heldLayers
                .where((e) => e.layer.internallayerId == owner)
                .firstOrNull
                ?.info
                .copy
            : null,
        elsewhere: row.group != null ||
            row.clip != null ||
            row.material ||
            row.model ||
            row.driver,
      ),
      asTick: row.model && row.param.id == 'visible',
      onReset: row.material ? () => _resetMaterialRow(row) : null,
      effectId: row.info.id,
      nameGroup: widget.nameGroup,
      param: row.param,
      valueColumn: widget.valueColumn,
      // One lane tall, like every other fold row: the card's own vertical
      // padding on top of that clipped the fields.
      rowPadding: EdgeInsets.zero,
      sliderTrack: false,
      value: _editor.stagedValue(row.info.id, row.param.id) ??
          rows.values[row.param.id],
      siblings: rows.values,
      enabled: !off,
      disabledReason: off ? rows.why[row.param.id] : null,
      offBecause: off ? switchedOffWhy(row, camera) : null,
      // The wire deciding this parameter, read once per revision by the panel:
      // the mark replaces the row's stopwatch and the field stops taking a
      // drag.
      driven: row.driven,
      comp: widget.comp,
      ownerLayerId: widget.layer.internallayerId,
      ownerLayers: ui.model.layers,
      playheadFrame: widget.playheadFrame,
      playheadOverride: artwork?.playhead,
      onSeek: widget.onSeek,
      onLabelTap: widget.onLabelTap,
      graphColour: widget.graphColour,
      // A chained pair is two rows here, so each row writes both halves.
      onWrite: (effect, param, value) {
        _pick(ui, param);
        write(effect,
            withChained(
                row.info, param, value, widget.comp,
                (artwork?.playhead ?? ui.playheadFrame).value));
      },
      onWritePair: write,
      pairSource: row.info,
      onCancelLive: row.info.audio ? () => setState(_editor.clear) : null,
      onLive: (effect, param, value) {
        _pick(ui, param);
        setState(() {
          final frame = ui.playheadFrame.value;
          withChained(row.info, param, value, widget.comp, artwork?.playhead.value ?? frame)
              .forEach((id, v) => _editor.live(
                  artwork?.host ?? widget.comp, widget.layer, effect, id, v,
                  frame: frame, scale: ui.viewerScale,
                  clip: row.clip, onCompClock: row.onCompClock,
                  audio: row.info.audio,
                  occurrence: artwork?.placement.occurrence));
        });
      },
    );
  }

  /// A style's, an Input's or a group header's row is not on the
  /// layer's own stack, so it has no point on the picture to pick.
  void _pick(LumitUiState ui, String param) {
    final row = widget.row;
    if (widget.artwork == null && !row.style &&
        !row.inputs && !row.driver && row.group == null) {
      pickForPoint(ui, widget.layer, row.info, param, clip: row.clip);
    }
  }
}

/// The Audio group's one row: the layer's Volume, in dB.
/// One control of the Flow group in the Timeline fold-out.
///
/// Every kind but the Input rate writes the whole group in one op, so the row
/// needs no state of its own: read, change one field, write it back. The Input
/// rate is a keyframeable scalar, so it alone carries the stopwatch and the
/// navigator — the same shape the Retime and Volume rows use.
class _FlowRow extends StatelessWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final FoldFlowRow row;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final VoidCallback? onLabelTap;

  const _FlowRow({
    required this.comp,
    required this.layer,
    required this.row,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.onLabelTap,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Read once per document revision by the panel, never here. The
    // fallback covers a caller that supplied none, which the panel never is.
    final p = row.params;

    void write(BridgeFlowParams next) {
      layer.setFlowParams(params: next);
      onChanged();
    }

    final control = switch (row.kind) {
      FlowRowKind.engine =>
        _choice('flow-engine', flowEngineOptions, p.engine, (v) {
          write(flowParamsWith(p, engine: v));
        }),
      FlowRowKind.resolution =>
        _choice('flow-resolution', flowResolutionOptions, p.resolution, (v) {
          write(flowParamsWith(p, resolution: v));
        }),
      FlowRowKind.detail =>
        _choice('flow-detail', flowDetailOptions, p.detail, (v) {
          write(flowParamsWith(p, detail: v));
        }),
      FlowRowKind.occlusion =>
        _choice('flow-occlusion', flowOcclusionOptions, p.occlusion, (v) {
          write(flowParamsWith(p, occlusion: v));
        }),
      FlowRowKind.fallback =>
        _choice('flow-fallback', flowFallbackOptions, p.fallback, (v) {
          write(flowParamsWith(p, fallback: v));
        }),
      FlowRowKind.smoothness => ValueCell(
          child: DragValueField(
            key: const ValueKey('flow-smoothness'),
            value: p.smoothness,
            min: 0,
            max: 100,
            onChanged: (v) =>
                write(flowParamsWith(p, smoothness: v.toDouble())),
          ),
        ),
      FlowRowKind.hudGuard => HouseCheckbox(
          key: const ValueKey('flow-hud-guard'),
          value: p.hudGuard,
          onChanged: (v) => write(flowParamsWith(p, hudGuard: v)),
        ),
      FlowRowKind.always => HouseCheckbox(
          key: const ValueKey('flow-always'),
          value: p.always,
          onChanged: (v) => write(flowParamsWith(p, always: v)),
        ),
      FlowRowKind.inputRate => ValueListenableBuilder<int>(
          valueListenable: context.read<LumitUiState>().playheadFrame,
          builder: (context, frame, _) => _inputRate(frame),
        ),
    };

    final keys = row.kind != FlowRowKind.inputRate
        ? null
        : KeyframeControlsFrb(
            scalars: [row.rate!],
            comp: comp,
            onSeek: onSeek,
            rowKey: 'tl-flow-rate',
            navigatorApart: true,
            onWrite: (next) {
              layer.setFlowInputRate(value: next.single);
              onChanged();
            },
          );
    final room = valueColumn.width + valueColumn.rightInset;
    final wide = row.kind == FlowRowKind.inputRate
        ? math.min(2 * valueCellWidth + 4, room)
        : valueColumn.width;
    final line = Row(
      children: [
        keys ?? const SizedBox(width: fxKeyframeGutter + 6),
        const SizedBox(width: 4),
        Expanded(
          child: HoverMark(
            snaps: true,
            builder: (context, lit) => GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: onLabelTap,
              child: Row(children: [
                propertyLabel(t, null, Text(t.propertyCase(row.kind.label),
                        style: t.body.copyWith(
                            color: Color.lerp(
                                t.textMuted, t.textPrimary, lit)))),
              ]),
            ),
          ),
        ),
        if (keys?.trailingNavigator case final nav?) nav,
        SizedBox(
          width: wide,
          child: Align(
              alignment: AlignmentDirectional.centerStart, child: control),
        ),
        SizedBox(width: room - wide),
      ],
    );
    return keys == null
        ? line
        : ParamRowMenu(menu: scalarRowMenu(context, keys), child: line);
  }

  Widget _choice(
    String keyName,
    List<String> options,
    int value,
    ValueChanged<int> onChanged,
  ) =>
      SizedBox(
        width: choiceCellWidth,
        child: FlowChoice(
          keyName: keyName,
          options: options,
          value: value,
          onChanged: onChanged,
        ),
      );

  /// The conform rate: a typed value with the cadence presets beside it, and
  /// keyframes, so a cut that changes cadence partway can be followed.
  Widget _inputRate(int playheadFrame) {
    final rate = row.rate!;
    if (rate is BridgeScalar_Expression) {
      return SizedBox(
        width: valueColumn.width,
        child: contentExpressionField(rate,
            layer: layer, comp: comp, frame: playheadFrame, onWrite: (next) {
          layer.setFlowInputRate(value: next);
          onChanged();
        }),
      );
    }
    final shown = switch (rate) {
      BridgeScalar_Static(:final field0) => field0,
      // An expression is sampled engine-side too, so it needs no case of its
      // own here — `sampledScalar` is the one place either is evaluated.
      BridgeScalar_Layered() || BridgeScalar_Keyframed() ||
      BridgeScalar_Expression() =>
        sampledScalar(rate, timeOfFrame(comp, playheadFrame)),
    };
    return FlowRateControl(
      shown: shown,
      onRate: (fps) {
        layer.setFlowInputRate(
          value: scalarWithValueAt(rate, fps, comp, playheadFrame),
        );
        onChanged();
      },
    );
  }
}

class _VolumeRow extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;

  /// The Volume scalar, read once per document revision by the panel and
  /// riding in on the fold row.
  final BridgeScalar? scalar;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  /// A send's row is this one with its own name, writer and Pre button, and
  /// Pan's with its own range and reading too.
  final String? label;
  final ValueChanged<BridgeScalar>? write;
  final Widget? trailing;
  final String rowKey;
  final double min;
  final double max;
  final int decimals;
  final String? suffix;
  final double speed;
  final String Function(num value)? reading;

  const _VolumeRow({
    required this.comp,
    required this.layer,
    required this.scalar,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.label,
    this.write,
    this.trailing,
    this.rowKey = 'tl-volume',
    // The engine's own range (docs/09 §6): silence to a +12 dB boost.
    this.min = -60,
    this.max = 12,
    this.decimals = 1,
    this.suffix = ' dB',
    this.speed = 0.2,
    this.reading,
  });

  @override
  State<_VolumeRow> createState() => _VolumeRowState();
}

class _VolumeRowState extends State<_VolumeRow> {
  /// The value under the pointer during a drag. Unlike a transform or an effect
  /// there is no preview to render — sound is not redrawn — so a tick only holds
  /// the number and the release commits it.
  double? _staged;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // From the fold row, never a bridge call here; the fallback
    // covers a caller that supplied none, which the panel never is.
    final scalar = widget.scalar ?? widget.layer.getVolumeDb();
    final animated = scalar is BridgeScalar_Keyframed;
    final playhead =
        Provider.of<LumitUiState>(context, listen: false).playheadFrame;

    return ValueListenableBuilder<int>(
      valueListenable: playhead,
      builder: (context, frame, _) {
        // Keyed or worked out by an expression, it is read under the playhead.
        final value = _staged ??
            switch (scalar) {
              BridgeScalar_Static(:final field0) => field0,
              _ => sampledScalar(scalar, timeOfFrame(widget.comp, frame)),
            };
        final keys = KeyframeControlsFrb(
          scalars: [scalar],
          comp: widget.comp,
          onSeek: widget.onSeek,
          rowKey: widget.rowKey,
          navigatorApart: true,
          onWrite: (next) {
            _write(next.single);
            widget.onChanged();
          },
        );
        // The layer's own Volume can be a control. A send's level cannot.
        final control = widget.write != null
            ? null
            : volumeControlRow(widget.layer.internallayerId);
        return ParamRowMenu(
          menu: scalarRowMenu(context, keys,
              defaults: const [0],
              control: control == null
                  ? null
                  : ControlRow(widget.comp, control)),
          child: Row(
            children: [
              keys,
              const SizedBox(width: 4),
              Expanded(
                child: Row(children: [
                  propertyLabel(t, null, Text(widget.label ?? t.propertyCase(l10n.volume),
                          style: t.body.copyWith(color: t.textMuted))),
                  ControlMark(control),
                ]),
              ),
              if (keys.trailingNavigator case final nav?) nav,
              if (widget.trailing != null) ...[
                widget.trailing!,
                const SizedBox(width: 6),
              ],
              SizedBox(
                width: widget.valueColumn.width,
                // Animated: the change lands in the key under the playhead (or
                // plants one) rather than flattening the curve, and the drag is
                // staged so the whole gesture is one undo step.
                child: scalar is BridgeScalar_Expression
                    ? contentExpressionField(scalar,
                        layer: widget.layer,
                        comp: widget.comp,
                        frame: frame,
                        decimals: widget.decimals,
                        onWrite: (next) {
                          _write(next);
                          widget.onChanged();
                        })
                    : ValueCell(child: animated
                    ? KeyedValueField(
                        fieldKey: ValueKey('${widget.rowKey}-db'),
                        value: value,
                        min: widget.min,
                        max: widget.max,
                        decimals: widget.decimals,
                        suffix: widget.suffix,
                        reading: widget.reading,
                        speed: widget.speed,
                        onCommit: (v) => _commitAt(scalar, v, frame),
                      )
                    : DragValueField(
                        key: ValueKey('${widget.rowKey}-db'),
                        value: value,
                        min: widget.min,
                        max: widget.max,
                        decimals: widget.decimals,
                        suffix: widget.suffix,
                        reading: widget.reading,
                        speed: widget.speed,
                        onChanged: (v) => _commitAt(scalar, v, frame),
                        onChangeLive: (v) =>
                            setState(() => _staged = v.toDouble()),
                        onChangeEnd: (v) => _commitAt(scalar, v, frame),
                        onDragCancel: () => setState(() => _staged = null),
                      )),
              ),
              SizedBox(width: widget.valueColumn.rightInset),
            ],
          ),
        );
      },
    );
  }

  void _write(BridgeScalar value) => widget.write != null
      ? widget.write!(value)
      : widget.layer.setVolumeDb(value: value);

  void _commitAt(BridgeScalar scalar, num value, int frame) {
    _write(scalarWithValueAt(scalar, value.toDouble(), widget.comp, frame));
    setState(() => _staged = null);
    widget.onChanged();
  }
}

/// The Audio group's Gain: the layer's own level ahead of its effects and
/// Volume, one value and never keyed. A drag is staged and written once, on
/// release, so the gesture is one undo step.
class _GainRow extends StatefulWidget {
  final LayerReference layer;
  final double db;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  const _GainRow({
    required this.layer,
    required this.db,
    required this.valueColumn,
    required this.onChanged,
  });

  @override
  State<_GainRow> createState() => _GainRowState();
}

class _GainRowState extends State<_GainRow> {
  double? _staged;

  void _commit(num value) {
    try {
      widget.layer.setAudioGainDb(db: value.toDouble());
    } catch (_) {
      // A locked layer refuses, and quietly.
    }
    setState(() => _staged = null);
    widget.onChanged();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Row(
      children: [
        const SizedBox(width: fxKeyframeGutter + 6),
        const SizedBox(width: 4),
        Expanded(
            child: Text(t.propertyCase(l10n.audioGain),
                style: t.body.copyWith(color: t.textMuted))),
        SizedBox(
          width: widget.valueColumn.width,
          child: ValueCell(child: DragValueField(
            key: const ValueKey('tl-gain-db'),
            value: _staged ?? widget.db,
            min: -24,
            max: 24,
            decimals: 1,
            suffix: ' dB',
            speed: 0.2,
            resetTo: 0,
            onChanged: _commit,
            onChangeLive: (v) => setState(() => _staged = v.toDouble()),
            onChangeEnd: _commit,
            onDragCancel: () => setState(() => _staged = null),
          )),
        ),
        SizedBox(width: widget.valueColumn.rightInset),
      ],
    );
  }
}
