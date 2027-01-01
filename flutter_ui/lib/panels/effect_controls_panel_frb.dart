// The Effect controls panel, on the flutter_rust_bridge API — the effect stack.
//
// **The shape of it.** One twirl-open section per effect, read the same way the
// Timeline's fold-out reads: a heading bar carrying the effect's enable switch
// and its name, then a row per declared parameter under it, each row separated
// from the next by a hairline. Every row is two columns — the parameter's name
// left-aligned in a fixed-width name column, its control left-aligned in the
// rest — with nothing drawn between them; they read as columns because they line
// up, which is all a column is (`fx_section.dart`). What acts on a whole effect,
// Reset and the close mark, comes up on the heading under the pointer, and the
// rest of it is in the heading's menu.
//
// Add effect offers every built-in, grouped by category. Above the stack sit the
// Transform rows — anchor, position, scale, rotation, opacity, plus the z and
// x/y-rotation rows when the layer is 3D — in a section of the same shape.
//
// **Effects that want their own display** are the exception this layout
// expects. [customEffectDisplay] is asked for a widget to draw *above* the
// rows, and Levels claims it: a histogram of the frame with its input handles
// over it and the output range beneath. The rows themselves are
// unchanged — the display writes the same values through the same callbacks.
// Curves' spline is not a display but a **fold**: its five channel curves are
// five declared parameters folded into one tabbed editor, the way an `_x`/`_y`
// pair folds into one point row.
//
// Every animatable row carries the stopwatch, quiet until the pointer is on the
// row or the row is keyed, and a keyed row the ◄ ◆ ► navigator at its far end
// (keyframe_controls_frb.dart). The stopwatch turns animation off again, keeping
// the value the curve reads at the playhead, so the row is never a dead end.
//
// **How an edit reaches the document.** `getEffects` hands back a *staged* copy
// of the stack, `setValue` edits that copy, and `LayerReference.setEffects`
// commits the whole list as one `SetLayerEffects` op. So a drag mutates the copy
// and stages that same `setEffects` on each tick — shown and heard, never
// written — and only the release commits. A drag therefore costs
// one undo entry rather than one per tick, which is the whole reason the staged
// shape exists.

import 'animation_lane_controls.dart';
import '../panels/paste_attributes.dart';
import '../shell/menu_bar_frb.dart' show newLayerFrb;
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/workspace.dart' show showColourMixingRows;
import 'dart:async';

import 'package:flutter/foundation.dart' show listEquals, mapEquals;
import 'package:lumit_flutter/state/share.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart'
    show BridgeReacting;
import 'package:lumit_flutter/state/dock.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../state/layer_bounds.dart' show isGeometryOptions, meshKindOf;
import '../shell/menu_bar_frb.dart'
    show addEffectsToTargets, pasteEffectsToTargets, removeAllEffects;
import '../shell/menu_layer_frb.dart' show blendModeNames;
import '../state/file_dialogs.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import '../widgets/curve_editor.dart';
import '../widgets/outlived.dart';
import 'cut_kinds.dart';
import 'clip_curve_clock.dart';
import 'clip_artwork_controls.dart';
import 'clip_artwork_binding.dart';
import 'properties_panel_frb.dart' show LayerPropertySections, hasAuthoredProperties;
import 'effect_param_row_frb.dart';
import 'viewer_effect_points.dart' show pickForPoint;
import 'graph_panel.dart' show DrivenParam, drivenParamsIn, graphCompById;
import 'reaction_marks.dart' show ReactionLine, reactionKey;
import 'node_panel.dart' show NodePanelFrb;
import 'camera_track_display_frb.dart';
import 'denoise_display_frb.dart';
import 'particle_count_line_frb.dart';
import 'particle_designer.dart' show showParticleDesigner;
import 'particulate_systems.dart';
import 'repair_display_frb.dart';
import 'plane_display_frb.dart';
import 'planar_track_display_frb.dart';
import 'stabilise_display_frb.dart';
import 'levels_display_frb.dart';
import 'roto_display_frb.dart';
import 'flare_window.dart';
import '../state/camera_rows.dart';
import '../state/preview_throttle.dart';
import 'lens_window.dart';
import 'lfx_interface_panel.dart';
import 'shader_editor.dart';
import 'fan_edit.dart';
import 'fx_key_strip.dart';
import 'audio_controls.dart';
import 'fx_section.dart';
import 'project_graph_drop.dart';
import 'template_place.dart';
import 'layer_fold_frb.dart'
    show
        asOneUndoStep,
        clipFoldPrefix,
        effectPath,
        driverPath,
        groupFoldPrefix,
        inputsPath,
        modelMaterialPath,
        stylePath,
        transformGroupPath,
        transformPath;
import '../widgets/row_marquee.dart';
import '../widgets/share_marks.dart';
import '../widgets/twirl_sweep.dart';
import 'timeline_extras_frb.dart' show DoubleTap, showMenuAt;
import 'group_retime_controls_frb.dart';
import 'timeline_metrics_frb.dart' show dimmedIf, commonClipProperties;
import 'timeline_outline_frb.dart' show timelinePropertyRow;
import '../state/timeline_columns.dart' show ValueColumn, renderGroupWidth;
import 'transform_rows_frb.dart';
import '../state/clipboard.dart';
import '../state/effect_target.dart';
import '../state/timecode.dart';
import '../state/copies.dart';
import '../theme/theme.dart';
import '../state/drag_payloads.dart';
import 'copy_card_frb.dart';
import 'control_rows.dart'
    show copyControlRow, effectControlRow, pointControlRow;
import 'effect_commands.dart';
import 'param_row_menu.dart' show menuGroups;
import 'placeholder.dart';
import 'preset_save.dart';
import 'drive_chain.dart';
import 'driver_levels.dart';
import 'drives_row.dart';
import 'preset_actions.dart';
import 'row_filter.dart';
import 'flow_rows_frb.dart';
import 'source_rows_frb.dart';
import 'text_animator_rows_frb.dart';
import 'timeline_timings.dart';

part 'transform_crop.dart';
bool showAllEffectRows = false;

class EffectControlsPanelFrb extends StatefulWidget {
  const EffectControlsPanelFrb({super.key});

  @override
  State<EffectControlsPanelFrb> createState() => _EffectControlsPanelFrbState();
}

BuildContext? effectControlsShown;

class _EffectControlsPanelFrbState extends State<EffectControlsPanelFrb>
    with Outlived {
  bool _findingPictures = false;

  /// The drag in progress, and the writes that end it. Shared with the
  /// Timeline's fold-out, which shows the same rows.
  final EffectStackEditor _effects = EffectStackEditor();
  final EffectStackEditor _drivers = EffectStackEditor()..drivers = true;

  /// Which sections are twirled shut, by their path. Held closed-set rather than
  /// open-set so a newly applied effect arrives open, which is what you want the
  /// moment after applying one.
  late final Set<String> _shut =
      Provider.of<LumitUiState>(context, listen: false).folds.effectsShut;

  /// The cards that start closed and have been opened since, which keep their
  /// rows from then on.
  final Set<UuidValue> _everOpen = {};
  final Map<UuidValue, UuidValue> _systemOf = {};

  /// The last layer this panel drew. Deselecting does not empty the panel: the
  /// stack you were just editing stays up, because clicking away in the
  /// Timeline is not a request to lose your place. It is replaced the moment
  /// another layer is selected, and falls back to the placeholder only if that
  /// layer is **gone** — deleted out of the composition it was in.
  LayerReference? _lastLayer;

  /// That layer's row of the read model, and the composition it was read
  /// from — what keeps its stack on the panel when another comp is fronted
  /// (item 6.28).
  ///
  /// Fronting a comp rebinds the model to *its* layers, so the layer this
  /// panel is showing stops being in it while still existing perfectly well
  /// in the comp it belongs to. That used to blank the panel: you stepped
  /// into a pre-comp to look at something and came back to a placeholder,
  /// having lost the stack you were part way through editing. Held here, the
  /// rows stay up until a layer is selected in the new comp — and a layer
  /// missing from the model of its *own* comp is one that has genuinely gone,
  /// which is still the placeholder. No call crosses the bridge for any of it.
  BridgeLayerEntry? _heldEntry;
  UuidValue? _heldComp;

  bool _isOpen(String path) => !_shut.contains(path);
  void _toggle(String path) => setState(() {
        _folds += 1;
        if (!_shut.remove(path)) _shut.add(path);
      });

  /// How many times a twirl has moved in this panel's life.
  ///
  /// A card is handed the fold state of its own parameter groups, so it has to
  /// hear that the sets have changed to draw the change. Counted rather than
  /// compared, because a twirl is one deliberate act and the panel is redrawn
  /// for it whatever this says.
  int _folds = 0;

  /// Twirl one effect — and, when it is one of the **picked** run, all of them
  /// together (item 6.3).
  ///
  /// A selection is a set of things you are treating as one: opening five
  /// stacks one twirl at a time, having just said all five are what you are
  /// working on, is five clicks to reach a state you already asked for. The
  /// clicked effect's new state is what the run takes — never a flip apiece,
  /// which would leave a mixed run mixed the other way round.
  void _toggleEffect(UuidValue id, List<UuidValue> picked) {
    if (!picked.contains(id)) return _toggle('fx-$id');
    final opening = _shut.contains('fx-$id');
    setState(() {
      _folds += 1;
      for (final other in picked) {
        if (opening) {
          _shut.remove('fx-$other');
        } else {
          _shut.add('fx-$other');
        }
      }
    });
  }

  void _foldAll(List<BridgeEffectInstanceInfo> effects, bool open) =>
      setState(() {
        _folds += 1;
        for (final fx in effects) {
          if (open) {
            _shut.remove('fx-${fx.id}');
          } else {
            _shut.add('fx-${fx.id}');
          }
        }
      });

  /// The stack's own menu, for the panel's empty ground and its header.
  ///
  /// [layer] is null on a clip's or a group's stack, which takes an add and a
  /// fold and has no clipboard or preset road of its own.
  void _showStackMenu(
    BuildContext context,
    Offset at, {
    required List<BridgeEffectInstanceInfo> effects,
    required ValueChanged<String> onAdd,
    LayerReference? layer,
    EffectTarget? clipTarget,
    bool Function(String)? effectFilter,
  }) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final app = Provider.of<LumitState>(context, listen: false);
    final ws = ui.workspace;
    final target = clipTarget ?? (layer == null ? null : (layer: layer, clip: null));
    final text=target==null?null:(presetArtwork(ui,target)?.layer??layer);
    final catalogue = listEffects();
    final pastable = ui.clipboard.kind == ClipboardKind.effects;
    void changed() {
      app.notifyDocumentChanged();
      ui.model.refresh();
    }

    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) {
        void done() => close(null);
        MenuRow row(String key, Widget label, VoidCallback run,
                {bool enabled = true}) =>
            MenuRow(
              key: ValueKey<String>('fx-ground-$key'),
              enabled: enabled,
              onPressed: () {
                done();
                run();
              },
              child: label,
            );
        return FloatSurface(
          width: 210,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: menuGroups([
              [
                SubmenuRow(
                  key: const ValueKey('fx-ground-add'),
                  closeParent: done,
                  submenu: (dismiss) => FloatSurface(
                    width: 200,
                    child: _AddEffectMenu(
                      close: done,
                      onAdd: onAdd,
                      catalogue: catalogue,
                      accepts: effectFilter,
                    ),
                  ),
                  child: MenuLabel(l10n.addEffect),
                ),
                if (target != null)
                  row(
                    'paste',
                    MenuLabel(l10n.menuPaste,
                        action: 'edit.paste', enabled: pastable),
                    () {
                      final text = ui.clipboard.text;
                      if (text == null) return;
                      pasteEffectsToTargets(app, [target], text, ui.playheadFrame.value);
                      ui.model.refresh();
                    },
                    enabled: pastable,
                  ),
                if (target != null)
                  row('paste-attributes',
                    MenuLabel(l10n.cutPasteAttributes, action: 'cut.paste.attributes',
                        enabled: ui.clipboard.attributes != null),
                    () => pasteAttributes(context, ui), enabled: ui.clipboard.attributes != null),
                if (target != null && effects.isNotEmpty)
                  row(
                    'select-all',
                    MenuLabel(l10n.fxMenuSelectAll,
                        action: 'edit.select.all'),
                    () => ui.setEffectSelection(
                        target.layer, [for (final e in effects) e.id], clip: target.clip),
                  ),
              ],
              [
                if (effects.isNotEmpty) ...[
                  row('expand', MenuLabel(l10n.fxMenuExpandAll),
                      () => _foldAll(effects, true)),
                  row(
                      'collapse',
                      MenuLabel(l10n.fxMenuCollapseAll),
                      () => _foldAll(effects, false)),
                ],
                // The filter reaches Transform too, so it is there with no
                // effects on the layer.
                if (layer != null)
                  row(
                    'filter',
                    MenuLabel(l10n.filterRows,
                        action: 'panel.search.focus'),
                    _filter.show,
                  ),
                if (effects.any((e) => e.hideDisabledRows))
                  row(
                    'all-rows',
                    MenuLabel(l10n.fxMenuShowAllRows,
                        ticked: showAllEffectRows),
                    () => setState(
                        () => showAllEffectRows = !showAllEffectRows),
                  ),
                row(
                  'strip',
                  MenuLabel(l10n.fxMenuKeyStrip, ticked: ws.fxKeyStrip),
                  () => ws.setFxKeyStrip(!ws.fxKeyStrip),
                ),
              ],
              [
                if (text?.getText()!=null)
                  row('save-text',MenuLabel(target != null &&
                      ui.model.byId(target.layer.internallayerId)?.info.captionRow == true
                      ? l10n.presetSaveCaption : l10n.presetBrowserText),
                      ()=>saveTextStylePreset(context,ui,text!,row:target?.layer)),
                if (target != null && effects.isNotEmpty)
                  row('save', MenuLabel(l10n.savePresetEllipsis),
                      () => saveLayerPreset(context,ui,target.layer.forGraph(target.clip))),
                if (target != null)
                  row('load', MenuLabel(l10n.loadPresetEllipsis),
                      () async {
                    final path = await pickPresetToOpen();
                    if (path == null) return;
                    try {
                      target.paste(await readEffectPreset(path:path),ui.playheadFrame.value);
                    } catch (error) {
                      app.postNotice(l10n.presetFileNotPreset, error: true, cause: error);
                      return;
                    }
                    changed();
                  }),
              ],
              [
                if (target != null && effects.isNotEmpty)
                  row(
                      'remove-all',
                      MenuLabel(l10n.fxMenuRemoveAll,
                          action: 'effect.remove.all'), () {
                    removeAllEffects(app, ui, [target]);
                  }),
              ],
            ]),
          ),
        );
      },
    );
  }

  UuidValue? _renamingEffect;

  /// A double-click counter per Custom shader heading, so two
  /// clicks on two different headings are not one double-click. Counted with
  /// [DoubleTap] rather than `onDoubleTap`, which would make every single
  /// click on a heading wait out the recogniser.
  final Map<UuidValue, DoubleTap> _headingTaps = {};

  void _openGraphOn(LayerReference layer, BridgeEffectInstanceInfo effect,
      {UuidValue? clip}) {
    final ui = context.read<LumitUiState>();
    final graph = graphCompById(context.read<LumitState>().project, effect.nodeGraphComp);
    if (graph == null) return;
    ui.editAppliedGraph(layer.forGraph(clip), graph);
  }

  /// The name of the graph a **Node graph** instance applies, which its card
  /// wears in place of the effect's label (docs/impl/node-graph-comp.md §4.4).
  ///
  /// Null for every other effect, and for a card whose comp has been deleted
  /// from under it, which then shows the label alone. Read off the cached comp
  /// list rather than asked for: the list is remembered until the item tree
  /// changes, so a rename shows on the next read and a rebuild crosses
  /// nothing.
  String? _graphNameOf(BuildContext context, BridgeEffectInstanceInfo fx) {
    final bound = fx.nodeGraphComp;
    if (bound == null) return null;
    final app = Provider.of<LumitState>(context, listen: false);
    for (final (comp, name) in app.comps()) {
      if (comp.internalid == bound) return name;
    }
    return null;
  }

  void _openDesigner(LayerReference layer, UuidValue head, UuidValue system) {
    final ui = context.read<LumitUiState>();
    final comp = ui.selectedComp;
    if (comp == null) return;
    unawaited(showParticleDesigner(
      context: context,
      home: InstanceHome.layer(layer),
      layer: layer,
      comp: comp,
      head: head,
      system: system,
      frame: ui.playheadFrame.value,
    ).whenComplete(ui.model.refresh));
  }

  List<BridgeEffectInstanceInfo> _systemsIn(BridgeEffectInstanceInfo fx,
          List<BridgeEffectInstanceInfo> stack) =>
      fx.name != 'particulate'
          ? const []
          : [fx, ...stack.where((e) => e.partOf == fx.id)];

  BridgeEffectInstanceInfo? _systemShown(
          List<BridgeEffectInstanceInfo> systems) =>
      systems.where((e) => e.id == _systemOf[systems.first.id]).firstOrNull ??
      systems.firstOrNull;

  Widget? _systemList(LumitUiState ui, LayerReference layer,
          List<BridgeEffectInstanceInfo> systems,
          {required List<UuidValue> Function() order,
          required VoidCallback onChanged}) =>
      systems.isEmpty
          ? null
          : ParticulateSystems(
              key: ValueKey<String>('fx-systems-${systems.first.id}'),
              systems: systems,
              selected: _systemShown(systems)!.id,
              layer: layer,
              atFrame: () => ui.playheadFrame.value,
              onSelect: (id) {
                setState(() => _systemOf[systems.first.id] = id);
                ui.pickEffect(layer.forGraph(null), id,
                    clip: layer.graphClip, order: order());
              },
              onChanged: onChanged,
              onDesign: (id) => _openDesigner(layer, systems.first.id, id),
            );

  void _press(BuildContext context, LumitUiState ui, LayerReference layer,
      BridgeEffectInstanceInfo fx, UuidValue effect, String param,
      {List<BridgeEffectInstance> Function()? read, UuidValue? clip}) {
    final home = InstanceHome.layer(layer, read: read);
    // The Custom shader's two buttons are the frontend's own. Every other
    // Action row goes back to the engine as an event, which is what the
    // kind is.
    if (fx.name == 'custom_shader' &&
        pressShaderButton(
          context: context,
          home: home,
          effect: effect,
          param: param,
          onApplied: ui.model.refresh,
        )) {
      return;
    }
    if (pressLensButton(
      context: context,
      home: home,
      effect: effect,
      param: param,
      onApplied: ui.model.refresh,
    )) {
      return;
    }
    if (pressFlareButton(
      context: context,
      home: home,
      effect: effect,
      param: param,
      onApplied: ui.model.refresh,
      comp: ui.selectedComp,
      frame: ui.playheadFrame.value,
    )) {
      return;
    }
    if (fx.name == 'mesh_warp' && param == 'reset_mesh') {
      _effects.writeAll(layer, effect, restingMesh(fx), clip: clip);
      ui.model.refresh();
      return;
    }
    // The Node graph's Open graph row is the frontend's own the same
    // way: fronting a comp is not an event the engine could answer.
    if (fx.name == 'node_graph' && param == 'open') {
      _openGraphOn(layer, fx, clip: clip);
      return;
    }
    pressEffectAction(
        context, layer, effect, param, ui.playheadFrame.value);
    setState(() => _actionPressed += 1);
  }

  /// How many Action buttons have been pressed in this panel's life.
  ///
  /// A press changes nothing in the document — it is an event, not an edit —
  /// so there is no revision for a status line to compare against. This number
  /// is what an effect's own display watches to know a button was pushed.
  int _actionPressed = 0;

  /// Which parameters a driver is wired to, by `effectId/paramId`,
  /// with the driver's own name and what its wire carries.
  ///
  /// Read from `getGraph` at the two moments the graph can change — the
  /// selection moves, or the document commits — and held, never asked for in a
  /// rebuild: this panel redraws on every playhead frame, and a read in that
  /// path is exactly the traffic `bridge_call_budget_test` guards against.
  /// Empty for every layer that has never been wired, which is nearly all of
  /// them, and empty costs one call that answers "no drivers".
  Map<String, DrivenParam> _driven =
      const {};

  /// Every Points input on the layer's effects, by `effectId/portId`, with
  /// the port's label and the output it is wired from. Taken from the same
  /// read as [_driven].
  Map<String, ({String label, BridgeOutputRef? from})> _points = const {};
  Map<UuidValue, List<DriverEnd>> _driverEnds = const {};
  Map<UuidValue, UuidValue> _driverHosts = const {};
  List<BridgeEffectInstanceInfo> _clipDrivers = const [];
  final _lensThrottle = PreviewThrottle();
  LayerReference? _lensLayer;
  Map<String, BridgeEffectValue> _cameraRows = const {};
  LumitUiState? _boundUi;

  final RowFilter _filter = RowFilter();
  final ScrollController _scroll = ScrollController();
  final ScrollController _clipScroll = ScrollController();
  List<UuidValue> _boxedOnto = const [];
  VoidCallback? _restoreBox;

  void _onSearchRequested() {
    if (_boundUi?.searchRequestIsFor(Panel.effectControls) ?? false) {
      _filter.show();
    }
  }

  void _onFilter() {
    if (mounted) setState(() {});
  }

  late final Set<String> _passThroughEffects;

  @override
  void initState() {
    super.initState();
    effectControlsShown = context;
    _passThroughEffects = CompositionReference.groupPassThroughEffects().toSet();
    _filter.addListener(_onFilter);
    // `Enter` renames the selected effect — registered on the
    // hardware keyboard like every panel command; stands down for modals,
    // focused fields, and whenever this panel is not the active one.
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  /// The shared project's people, whose rows are marked here as well. Its
  /// roster is all that is listened to, and it only moves while a project
  /// is shared.
  ShareState? _share;

  /// What the others in the shared project have in hand in the comp on
  /// show: by row name, the colour of each person who has it. Gathered at
  /// the top of each build from what is already held, and kept as the same
  /// map while it says the same thing, which is what the rows under
  /// [ShareRows] go by to know whether to redraw. Empty outside a shared
  /// project, and then nothing here is built any other way.
  Map<String, List<int>> _theirs = const {};

  Map<String, List<int>> _gatherTheirs(CompositionReference comp) {
    final share = _share;
    if (share == null || !share.active) return const {};
    final out = <String, List<int>>{};
    for (final person in share.inComp(comp)) {
      for (final path in person.properties) {
        final held = out[path] ??= [];
        if (!held.contains(person.colour)) held.add(person.colour);
      }
    }
    if (out.length == _theirs.length &&
        out.entries.every((e) => listEquals(e.value, _theirs[e.key]))) {
      return _theirs;
    }
    return out.isEmpty ? const {} : out;
  }

  void _onRoster() {
    if (!mounted) return;
    if ((_share?.active ?? false) || _theirs.isNotEmpty) setState(() {});
  }

  /// This person has pressed on the row called [name], which is how the
  /// others in a shared project see what they are on in a panel with no
  /// selection of its own.
  void _onRowTouched(String name) => _boundUi?.touchProperty(name);

  void _onReveal() {
    final ui = _boundUi;
    final id = ui?.revealEffect.value;
    if (ui == null || id == null || !mounted) return;
    ui.revealEffect.value = null;
    for (final r in _shownReactions(ui)) {
      if (r.reaction == null || !r.parts.contains(id)) continue;
      setState(() {
        _folds += 1;
        _shut.remove('reactions-group');
        _shut.add('fx-reaction-${reactionKey(r)}');
      });
      return _bringIntoView('reaction-${reactionKey(r)}');
    }
    final driver = _shownDrivers(ui).where((d) => d.id == id).firstOrNull;
    if (driver != null) {
      setState(() {
        _folds += 1;
        _shut.remove('drivers-group');
        if (_driverHosts[id] case final host?) _shut.add('fx-$host');
      });
    } else {
      setState(() => _shut.remove('effects-group'));
    }
    _bringIntoView(id);
  }

  List<BridgeReacting> _shownReactions(LumitUiState ui) {
    final layer = ui.graphLayer ?? _lastLayer;
    return switch (ui.cutClip.value?.clip) {
          final clip? => ui.model.placement('$clip')?.clip.reactions,
          null when layer != null =>
            ui.model.byId(layer.internallayerId)?.info.reactions,
          _ => null,
        } ??
        const [];
  }

  void _bringIntoView(Object id, {bool below = false}) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final wanted = ValueKey<String>('fx-twirl-$id');
      BuildContext? found;
      void visit(Element el) {
        if (found != null) return;
        if (el.widget.key == wanted) {
          found = el;
          return;
        }
        el.visitChildren(visit);
      }

      context.visitChildElements(visit);
      if (found case final card?) {
        final step = ThemeScope.of(context).motion.makeWay;
        Scrollable.ensureVisible(card,
            alignment: 0.1, duration: step.duration, curve: step.curve);
        return;
      }
      final scroll =
          _boundUi?.cutClip.value == null ? _scroll : _clipScroll;
      if (!scroll.hasClients) return;
      final at = scroll.position;
      if (below && at.pixels >= at.maxScrollExtent) return;
      scroll.jumpTo(below
          ? (at.pixels + at.viewportDimension).clamp(0, at.maxScrollExtent)
          : 0);
      _bringIntoView(id, below: true);
      WidgetsBinding.instance.scheduleFrame();
    });
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _share ??= Provider.of<LumitState>(context, listen: false).share
      ..roster.addListener(_onRoster);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (identical(ui, _boundUi)) return;
    _unbindDriven();
    _boundUi = ui;
    ui.timelineClipIds.addListener(_readClipSelection);
    _readClipSelection();
    ui.selectedLayer.addListener(_readDriven);
    ui.cutClip.addListener(_readDriven);
    ui.model.addListener(_readDriven);
    ui.playheadFrame.addListener(_onLensFrame);
    ui.revealEffect.addListener(_onReveal);
    ui.panelSearchRequest.addListener(_onSearchRequested);
    // `Ctrl+A` here means every effect on the layer, not every layer
    // in the composition — the shell routes the chord to the focused panel.
    ui.selectAllRequest.addListener(_onSelectAllRequested);
    // **Delete means the picked effects while this panel is the focused one**
    // (item 6.6, the claim mechanism). Claimed rather than handled on the
    // keyboard: every hardware-keyboard handler runs on every key, so
    // answering the chord here would remove the effects *and* let the shell
    // remove the layer under them. The shell asks the claim first and stands
    // down when it says yes.
    //
    // Chained onto whatever held the claim before — the Timeline, for its
    // mask rows — because there is one claim and two panels that want it.
    // Ours answers only while this panel is focused and effects are picked;
    // anything else falls through to the claim it displaced.
    if (ui.deleteClaim != _deleteClaim) _priorDeleteClaim = ui.deleteClaim;
    ui.deleteClaim = _deleteClaim;
    // Copy and Paste are claimed the same way, and for the same reason.
    // They were answered on the keyboard instead for a while, which
    // took the chord here *and* left the shell's own Paste to run: one press
    // put the effects on the layer twice.
    if (ui.copyClaim != _copyClaim) _priorCopyClaim = ui.copyClaim;
    ui.copyClaim = _copyClaim;
    if (ui.pasteClaim != _pasteClaim) _priorPasteClaim = ui.pasteClaim;
    ui.pasteClaim = _pasteClaim;
    _readDriven();
  }

  bool Function()? _priorDeleteClaim;
  bool Function()? _priorCopyClaim;
  bool Function()? _priorPasteClaim;

  /// Whether the editing keys are this panel's to answer: it is focused and
  /// showing a layer's effects. Over a node graph it shows a box instead, and
  /// the layer it last held is in another comp.
  bool _editsLayers(LumitUiState ui) =>
      ui.activePanel == Panel.effectControls && !ui.model.isNodeGraph;

  void _readSelectedArtwork() {
    final ui = _boundUi;
    final comp = ui?.selectedComp;
    if (ui == null || comp == null) return;
    final pick = ui.cutClip.value;
    if (pick != null && !editsSeveralClips(ui)) {
      final clip = ui.model.placement(pick.clip.toString())?.clip;
      if (clip != null && clipHasAuthoredLayer(clip)) {
        ui.artworkTargets.read(comp, ui.model, pick);
      }
      return;
    }
    for (final p in selectedEffectClips(ui)) {
      if (clipHasAuthoredLayer(p.clip)) {
        ui.artworkTargets.read(comp, ui.model, (layer: p.entry.layer, clip: p.clip.id));
      }
    }
  }

  void _readClipSelection() {
    _readSelectedArtwork();
    final ui = _boundUi!;
    ui.model.showControls(this, ui.timelineClipIds.value.length > 1 || ui.cutClip.value == null
        ? {for (final p in selectedEffectClips(ui)) p.clip.id} : const {});
  }

  void _unbindDriven() {
    _boundUi?.timelineClipIds.removeListener(_readClipSelection);
    _boundUi?.model.showControls(this, const {});
    _boundUi?.selectedLayer.removeListener(_readDriven);
    _boundUi?.cutClip.removeListener(_readDriven);
    _boundUi?.model.removeListener(_readDriven);
    _boundUi?.playheadFrame.removeListener(_onLensFrame);
    _lensThrottle.cancel();
    _lensLayer = null;
    _boundUi?.revealEffect.removeListener(_onReveal);
    _boundUi?.panelSearchRequest.removeListener(_onSearchRequested);
    _boundUi?.selectAllRequest.removeListener(_onSelectAllRequested);
    if (_boundUi?.deleteClaim == _deleteClaim) {
      _boundUi!.deleteClaim = _priorDeleteClaim;
    }
    if (_boundUi?.copyClaim == _copyClaim) {
      _boundUi!.copyClaim = _priorCopyClaim;
    }
    if (_boundUi?.pasteClaim == _pasteClaim) {
      _boundUi!.pasteClaim = _priorPasteClaim;
    }
  }

  bool _copyClaim() {
    final ui = _boundUi;
    if (!mounted || ui == null || !_editsLayers(ui)) {
      return _priorCopyClaim?.call() ?? false;
    }
    return _copyPickedEffects(ui) || (_priorCopyClaim?.call() ?? false);
  }

  bool _pasteClaim() {
    final ui = _boundUi;
    if (!mounted || ui == null || !_editsLayers(ui)) {
      return _priorPasteClaim?.call() ?? false;
    }
    return _pastePickedEffects(ui) || (_priorPasteClaim?.call() ?? false);
  }

  bool _deleteClaim() {
    final ui = _boundUi;
    if (!mounted || ui == null || !_editsLayers(ui)) {
      return _priorDeleteClaim?.call() ?? false;
    }
    return _deletePickedEffects(ui) ||
        _deletePickedDriver(ui) ||
        _deletePickedLanes(ui) ||
        (_priorDeleteClaim?.call() ?? false);
  }

  List<BridgeEffectInstanceInfo> _shownDrivers(LumitUiState ui) {
    if (ui.cutClip.value != null) return _clipDrivers;
    final layer = ui.graphLayer ?? _lastLayer;
    return layer == null
        ? const []
        : ui.model.byId(layer.internallayerId)?.info.drivers ?? const [];
  }

  bool _deletePickedDriver(LumitUiState ui) {
    final layer = ui.graphLayer ?? _lastLayer;
    final comp = ui.selectedComp;
    final driver =
        _shownDrivers(ui).where((d) => d.id == ui.pickedDriver).firstOrNull;
    if (driver == null || layer == null || comp == null) return false;
    EffectCommands(
      info: driver,
      layer: layer,
      comp: comp,
      driver: true,
      onStackChanged: ui.model.refresh,
    ).remove(context);
    ui.pickDriver(null);
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    return true;
  }

  bool _deletePickedLanes(LumitUiState ui) {
    if (ui.activePanel != Panel.effectControls) return false;
    final app = Provider.of<LumitState>(context, listen: false);
    final picked = ui.selectedProperties.value.where((p) => p.contains('/lane/')).toSet();
    var deleted = false;
    asOneUndoStep(app.project, () => deleted = deletePickedLanes(ui, picked));
    if (!deleted) return false;
    ui.selectedProperties.value = [
      for (final path in ui.selectedProperties.value)
        if (!picked.contains(path)) path
    ];
    app.notifyDocumentChanged();
    return true;
  }

  /// Remove every picked effect from the layer this panel is showing.
  ///
  /// The whole run is one undo step. The handles are read together and are safe
  /// to hold: the seam matches them by id, so removing one does not stale the
  /// next.
  ///
  /// Answers whether it took the key. Nothing picked is not this panel's
  /// Delete, and the layer selection is what the shell falls back to.
  bool _deletePickedEffects(LumitUiState ui) {
    final target = ui.selectedEffectTarget;
    final picked = ui.selectedEffects.value.toSet();
    if (target == null || picked.isEmpty) return false;
    if (target.clip != ui.cutClip.value?.clip) return true;
    final instances = [...target.instances(), if (target.clip == null) ...target.layer.getStyles()];
    final names = [
      for (final fx in instances.map((fx) => fx.getInfo()))
        if (picked.contains(fx.id)) fx.customName ?? effectLabelOf(fx.name),
    ];
    try {
      asOneUndoStep(Provider.of<LumitState>(context, listen: false).project,
          () {
        for (final instance in instances) {
          if (picked.contains(instance.getInfo().id)) {
            target.layer.removeEffect(effect: instance);
          }
        }
      }, name: deleteStepName(names));
    } catch (_) {}
    ui.clearEffectSelection();
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    ui.model.refresh();
    return true;
  }

  void _onSelectAllRequested() {
    final ui = _boundUi;
    if (!mounted || ui == null) return;
    if (!ui.selectAllRequestIsFor(Panel.effectControls) || !_editsLayers(ui)) {
      return;
    }
    final comp = ui.selectedComp?.internalid;
    if (ui.model.groups.any((g) => g.id == ui.selectedGroupHeader.value) ||
        ui.cutClip.value?.layer.internalcompId == comp ||
        ui.cutOverlap.value?.layer.internalcompId == comp) {
      return;
    }
    final layer = ui.selectedLayer.value ?? _lastLayer;
    if (layer == null) return;
    final target = selectedEffectTargets(ui, [layer]).singleOrNull;
    if (target == null) return;
    ui.setEffectSelection(target.layer, [for (final e in target.appliedInstances(ui)) e.id()], clip: target.clip);
  }

  /// The one read behind the *driven* rows. A wire's colour is its **source**
  /// port's type, which is what the parameter is now following.
  CameraValues _readCameraRows() =>
      readCamera(_lensLayer, _boundUi?.playheadFrame.value ?? 0);

  void _onLensFrame() {
    if (_lensLayer == null) return;
    _lensThrottle.request(() {
      if (!mounted) return;
      final camera = _readCameraRows();
      if (!mapEquals(camera, _cameraRows)) {
        setState(() => _cameraRows = camera);
      }
    });
  }

  void _readDriven() {
    if (!mounted) return;
    _readSelectedArtwork();
    final picked = _boundUi?.graphLayer;
    final layer = picked ?? _lastLayer;
    BridgeLayerGraph? graph;
    try {
      graph = layer?.getGraph();
    } catch (_) {
      // The layer has gone, so the rows draw their own controls again. One
      // held from another comp has gone with its comp, which an undo can
      // take away, so it is let go rather than drawn from its last read.
      if (picked == null && layer != null) {
        setState(() {
          _lastLayer = null;
          _heldEntry = null;
          _heldComp = null;
        });
      }
    }
    // The Timeline's fold-out takes the same reading from the same helper, so
    // a row cannot say *driven* in one panel and offer a spinner in the other.
    final next =
        graph == null ? const <String, DrivenParam>{} : drivenParamsIn(graph);
    final into = {
      for (final e in graph?.wiring.edges ?? const <BridgeGraphEdge>[])
        e.to: e.from,
    };
    final points = {
      for (final n in graph?.nodes ?? const <BridgeGraphNode>[])
        if (n.node case BridgeNodeRef_Effect(:final field0))
          for (final p in n.inputs)
            if (p.portType == BridgePortType.points)
              '$field0/${p.id}': (
                label: p.label,
                from: into[BridgeInputRef.param(node: n.node, port: p.id)],
              ),
    };
    final info = layer == null
        ? null
        : _boundUi?.model.byId(layer.internallayerId, placement: true)?.info;
    final effects = info == null ? null
        : [...info.effects, for (final clip in info.clips) ...clip.effects];
    _lensLayer = effects == null ||
            effects.any(takesCamera)
        ? layer
        : null;
    final camera = _readCameraRows();
    final ends = graph == null
        ? const <UuidValue, List<DriverEnd>>{}
        : driverEnds(graph);
    final hosts =
        graph == null ? const <UuidValue, UuidValue>{} : driverHosts(graph);
    final clipDrivers = [
      if (layer?.graphClip != null && ends.isNotEmpty)
        for (final d in layer!.getGraphDrivers()) d.getInfo(),
    ];
    if (clipDrivers.isNotEmpty ||
        _clipDrivers.isNotEmpty ||
        ends.length != _driverEnds.length ||
        ends.entries.any((e) => !listEquals(e.value, _driverEnds[e.key])) ||
        !mapEquals(hosts, _driverHosts) ||
        !mapEquals(next, _driven) ||
        !mapEquals(points, _points) ||
        !mapEquals(camera, _cameraRows)) {
      setState(() {
        _driven = next;
        _points = points;
        _driverEnds = ends;
        _driverHosts = hosts;
        _clipDrivers = clipDrivers;
        _cameraRows = camera;
      });
    }
  }

  @override
  void dispose() {
    if (identical(effectControlsShown, context)) effectControlsShown = null;
    _effects.clear();
    _share?.roster.removeListener(_onRoster);
    _filter.dispose();
    _scroll.dispose();
    _clipScroll.dispose();
    _unbindDriven();
    HardwareKeyboard.instance.removeHandler(_onKey);
    _effects.clear();
    _drivers.clear();
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent || !mounted) return false;
    if (lumitModalOpen) return false;
    final focus = FocusManager.instance.primaryFocus;
    final focused = focus?.context;
    if (focus is ControlFocusNode ||
        focused != null &&
            (focused.widget is EditableText ||
                focused.findAncestorWidgetOfExactType<EditableText>() !=
                    null)) {
      return false;
    }
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (ui.activePanel != Panel.effectControls) return false;
    final action = ui.keymap.actionFor(BridgeKeyContext.effects, event);
    if (action == 'effect.rename') {
      final driver = ui.pickedDriver;
      final picked = [
        ...ui.selectedEffects.value,
        if (_shownDrivers(ui).any((d) => d.id == driver)) driver!,
      ];
      if (picked.length != 1 || _renamingEffect != null) return false;
      setState(() => _renamingEffect = picked.first);
      return true;
    }
    // Copy, Paste and Delete are **claimed**, not answered here: see
    // `didChangeDependencies`.
    return false;
  }

  /// **`Ctrl+C` on this panel copies the picked effects**.
  ///
  /// The chord had no handler here at all, so it went to the shell — where
  /// `copySelectionFrb` offers it first to whichever panel has *claimed* copy
  /// (the Timeline, for keyframes) and only then looks at the effect
  /// selection. With a property row picked in the Timeline the claim answers
  /// yes, the keyframe clipboard takes the chord, and `Ctrl+C` on an effect
  /// heading in a panel the user is looking at quietly copies something else
  /// — which is a copy that "does nothing", because the paste that follows
  /// puts keyframes back rather than the effect.
  ///
  /// A claim on the chord settles it: while this panel is the active one and
  /// an effect is picked in it, the effect is what the chord means. Nothing is
  /// claimed otherwise — with no effect picked the chord falls through to the
  /// claim this one displaced, and then to the shell, which copies the layer
  /// as it always did.
  bool _copyPickedEffects(LumitUiState ui) {
    final target = ui.selectedEffectTarget;
    final picked = ui.selectedEffects.value;
    if (target == null || picked.isEmpty) return false;
    if (target.clip != ui.cutClip.value?.clip) return true;
    try {
      ui.copyEffectsToClipboard(target.layer.copyEffects(effects: picked));
    } catch (_) {
      return false;
    }
    return true;
  }

  /// **`Ctrl+V` puts them on the layer this panel is showing** — the same one
  /// its rows are for, which is not always `selectedLayer` (deselecting keeps
  /// the last stack up, deliberately).
  ///
  /// Claimed only when the tray actually holds effects. A layer on the
  /// clipboard is the shell's business, and an empty tray is too: the shell's
  /// paste reads the *system* clipboard for a document copied in another Lumit
  /// window, which is asynchronous and has no place in a claim that
  /// must answer yes or no on the spot.
  bool _pastePickedEffects(LumitUiState ui) {
    if (ui.clipboard.kind != ClipboardKind.effects) return false;
    final text = ui.clipboard.text;
    final layer = ui.selectedLayer.value ?? _lastLayer;
    if (text == null || layer == null) return false;
    pasteEffectsToTargets(context.read<LumitState>(), selectedEffectTargets(ui, [layer]),
        text, ui.playheadFrame.value);
    ui.model.refresh();
    return true;
  }

  /// Which parameter twirls the owner has opened or shut, by path.
  ///
  /// A map rather than the closed-set [_shut] because a group carries its own
  /// default: most arrive collapsed (they hold the advanced controls), so
  /// "absent" cannot mean open here the way it does for a section. Absent means
  /// "whatever the schema said", and the entry appears the first time the owner
  /// disagrees.
  late final Map<String, bool> _groupOpen =
      Provider.of<LumitUiState>(context, listen: false).folds.paramGroupsOpen;

  bool _isGroupOpen(String path, bool collapsedByDefault) =>
      _groupOpen[path] ?? !collapsedByDefault;

  void _toggleGroup(String path, bool collapsedByDefault) => setState(() {
        _folds += 1;
        _groupOpen[path] = !_isGroupOpen(path, collapsedByDefault);
      });

  int _builds = 0;

  @override
  Widget build(BuildContext context) {
    _builds++;
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    if (comp == null) {
      return PlaceholderPanel(
        icon: LumitIcon.fx,
        title: l10n.effectControls,
        hint: l10n.effectControlsNoComp,
      );
    }
    if (ui.model.isNodeGraph) return const NodePanelFrb();
    _theirs = _gatherTheirs(comp);

    // The one thing here that is in the tree whether or not the project is
    // shared. While it is not, it tells the rows to be built as they always
    // were.
    return ShareRows(
      marks: _theirs,
      onTouch: (_share?.active ?? false) ? _onRowTouched : null,
      child: _sections(context, ui, comp),
    );
  }

  Widget _sections(
      BuildContext context, LumitUiState ui, CompositionReference comp) {
    return ValueListenableBuilder<UuidValue?>(
      valueListenable: ui.selectedGroupHeader,
      builder: (context, groupId, _) => ValueListenableBuilder<LayerReference?>(
        valueListenable: ui.selectedLayer,
        builder: (context, layer, _) {
          if (_lastLayer?.internalprojectId != comp.internalproject) {
            _lastLayer = null;
          }
          // A picked group header is the subject the way a picked layer is:
          // its stack, its Add-effect, its parameter rows. The model
          // no longer holding the group — ungrouped, another comp fronted —
          // falls back to the layer subject rather than a dead card.
          if (groupId != null) {
            final body = _groupBody(context, comp, groupId);
            if (body != null) return body;
          }
          if (layer != null) _lastLayer = layer;
          final shown = layer ?? _lastLayer;
          return _orOverlap(context, comp, ListenableBuilder(
            listenable: Listenable.merge([ui.cutClip, ui.timelineClipIds]),
            builder: (context, _) {
              final pick = ui.cutClip.value;
              if (editsSeveralClips(ui) || pick == null && ui.timelineClipIds.value.isNotEmpty) {
                return _selectedClipsBody(ui, comp);
              }
              final onClip =
                  pick != null && pick.layer.internalcompId == comp.internalid;
              if (!onClip && shown == null) {
                return PlaceholderPanel(icon: LumitIcon.fx, title: l10n.effectControls,
                    hint: l10n.effectControlsNoLayer);
              }
              // Where the editor reads a clip's stack from, set here and not
              // by the clip's own rows: the subject before this one is still
              // in the tree while it fades, and its rows rebuilding would
              // point the editor back at the clip that was left.
              if (onClip) {
                final (layer, clip) = (pick.layer, pick.clip);
                _effects.groupStack = null;
                _effects.clipStack =
                    () => layer.getClipEffects(clip: clip, onCompClock: true);
              }
              final reveal = ThemeScope.of(context).motion.reveal;
              return AnimatedSwitcher(
                transitionBuilder: revealSwap,
                duration: reveal.duration,
                reverseDuration: Duration.zero,
                switchInCurve: reveal.curve,
                layoutBuilder: (current, previous) => Stack(
                  fit: StackFit.expand,
                  children: [...previous, if (current != null) current],
                ),
                child: RepaintBoundary(
                  key: ValueKey<bool>(onClip),
                  child: onClip
                      ? _clipBody(context, comp, pick.layer, pick.clip)
                      : _body(context, comp, shown!),
                ),
              );
            },
          ));
        },
      ),
    );
  }

  Widget _selectedClipsBody(LumitUiState ui, CompositionReference comp) {
    _effects.groupStack = null;
    _effects.clipStack = null;
    _effects.clipInputs = null;
    return ListenableBuilder(listenable: ui.model, builder: (context, _) {
      final placements = selectedEffectClips(ui);
      final editable = placements.where((p) => !p.entry.info.switches.locked).toList();
      final targets = [for (final p in editable) (layer: p.entry.layer, clip: p.clip.id)];
      final copies = _clipCopies(ui, editable);
      final layers = {for (final p in placements) p.clip.id: p.entry.layer};
      final audio = placements.where((p) => p.entry.info.kind == BridgeLayerKind.audio).length;
      final picture = placements.length - audio;
      final title = audio == 0 || picture == 0
          ? l10n.effectsSelectedClips(placements.length)
          : '$picture ${l10n.fxPicture} · $audio ${l10n.fxAudio}';
      final height = ThemeScope.of(context).theme.density.laneRow;
      final controls = <Widget>[];
      for (final kind in [BridgeLayerKind.sequence, BridgeLayerKind.audio]) {
        final group = editable.where((p) => p.entry.info.kind == kind).toList();
        if (group.isEmpty || group.any((p) => !p.clip.controlsLoaded)) continue;
        final owner = commonClipProperties(group, _isOpen, height, (entry, clip) {
          final source = ui.artworkTargets.held(comp, ui.model, (layer: entry.layer, clip: clip.id));
          return source == null ? null : ClipArtworkBinding.read(ui, source);
        });
        for (final row in owner.drawnRows) {
          final paths = (owner.shared[row] ?? [row]).map(owner.pathOf).toList();
          controls.add(PropertyPick.rows(ui.selectedProperties, paths).controls(context, ui.pickControlProperties,
              timelinePropertyRow(owner: owner, row: row, comp: comp,
              clipLayers: layers, onPointerDown: (_) {},
              valueColumn: const ValueColumn(renderGroupWidth, 2),
              timingsColumn: const ValueColumn(0, 0), baseIndent: 0,
              others: const [], selected: const [], colours: const {},
              onSelectProperty: (_) {},
              onEditProperty: (_) => ui.pickControlProperties(paths, editing: true), keysPickedOn: (_) => const {},
              playheadFrame: ui.playheadFrame.value, onSeek: ui.scrubTo,
              onToggle: _toggle, onFoldPaths: null, onChanged: () {
                context.read<LumitState>().notifyDocumentChanged();
                ui.model.refresh();
              })));
        }
      }
      final (num, den) = ui.model.fpsExact;
      final start = ui.model.startFrame;
      void add(String name) => addEffectsToTargets(context.read<LumitState>(), ui, targets, name);
      return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        _Header(layerName: title, onAdd: targets.isEmpty ? null : add,
            onMenu: (at) => _showStackMenu(context, at, effects: const [], onAdd: add)),
        Expanded(child: ListView.builder(itemCount: controls.length + placements.length + (copies.isEmpty ? 0 : 1),
            itemBuilder: (context, index) {
              if (index < controls.length) return controls[index];
              index -= controls.length;
              if (copies.isNotEmpty && index == 0) {
                return _copyCard(context, ui, comp, copies, ui.model.refresh);
              }
              final p = placements[index - (copies.isEmpty ? 0 : 1)];
              final at = timecodeOfRate(p.clip.startFrame.toInt() + start, num, den);
              return MenuRow(onPressed: () => ui.selectTimelineClip(p.entry.layer, p.clip.id),
                  child: Text('${shownClipName(p.clip)} · ${p.entry.info.name} · $at',
                      style: ThemeScope.of(context).theme.body, maxLines: 1, overflow: TextOverflow.ellipsis));
            })),
      ]);
    });
  }

  Widget _orOverlap(
      BuildContext context, CompositionReference comp, Widget child) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ValueListenableBuilder<({LayerReference layer, UuidValue clip, bool? edge})?>(
      valueListenable: ui.cutOverlap,
      builder: (context, overlap, _) =>
          overlap == null || overlap.layer.internalcompId != comp.internalid
              ? child
              : _overlapBody(context, comp, overlap.layer, overlap.clip),
    );
  }

  ({int? revision, UuidValue clip, bool? edge, BridgeEffectInstanceInfo? info})? _overlapRead;

  BridgeEffectInstanceInfo? _overlapInfo(
      LumitUiState ui, LayerReference layer, UuidValue clip) {
    final revision = ui.model.revision;
    final held = _overlapRead;
    final edge = ui.cutOverlap.value?.edge;
    if (held != null && held.revision == revision && held.clip == clip && held.edge == edge) {
      return held.info;
    }
    BridgeEffectInstanceInfo? info;
    try {
      info = layer.getClipTransition(clip: clip, edge: edge)?.getInfo();
    } catch (_) {
    }
    _overlapRead = (revision: revision, clip: clip, edge: edge, info: info);
    return info;
  }

  Widget _overlapBody(
    BuildContext context,
    CompositionReference comp,
    LayerReference layer,
    UuidValue clipId,
  ) {
    comp = onClock(comp, layer);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        final entry = ui.model.byId(layer.internallayerId, placement: true);
        BridgeClip? clip;
        for (final c in entry?.info.clips ?? const <BridgeClip>[]) {
          if (c.id == clipId) clip = c;
        }
        final edge = ui.cutOverlap.value?.edge;
        final nameOnClip = switch (edge) {null => clip?.transition, true => clip?.transitionOut, false => clip?.transitionIn};
        final fx = nameOnClip == null
            ? null
            : _overlapInfo(ui, layer, clipId);
        if (entry == null || clip == null || fx == null) {
          WidgetsBinding.instance
              .addPostFrameCallback((_) => ui.cutOverlap.value = null);
          return const SizedBox.shrink();
        }
        _effects.groupStack = null;
        _effects.clipStack = () => [
              if (layer.getClipTransition(clip: clipId, edge: edge) case final t?) t,
            ];
        var swept = const <String>{};
        var name = fx.name;
        for (final kind in transitionKinds) {
          if (kind.matchName == nameOnClip) {
            swept = kind.sweptRows.toSet();
            name = engineLabel(kind.label);
          }
        }
        void changed() {
          Provider.of<LumitState>(context, listen: false)
              .notifyDocumentChanged();
          ui.model.refresh();
        }

        final first = clip.startFrame.toInt();
        final length = clip.endFrame.toInt() - first;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _Header(
              layerName: name,
              clipOn: entry.info.name,
              mark: l10n.effectControlsTransition,
              onMenu: (at) => showMenuAt<void>(context:context,position:at,rows:(close)=>[
                MenuRow(onPressed:(){
                  close(null);
                  saveTransitionPreset(context,ui,clip!);
                },child:MenuLabel(l10n.presetBrowserTransition))
              ]),
            ),
            Expanded(
              child: FxKeyStripHost(
                on: comp,
                spanStart: first,
                spanFrames: length < 1 ? 1 : length,
                child: ReadOnlyRows(
                  locked: entry.info.switches.locked,
                  child: ListView(
                    key: const ValueKey('fx-overlap-ground'),
                    padding: const EdgeInsets.symmetric(vertical: 4),
                    children: [
                      _clipEffectCard(
                          context, ui, comp, layer, clipId, fx, 0, changed,
                          stack: [fx], hideRows: swept),
                    ],
                  ),
                ),
              ),
            ),
          ],
        );
      },
    );
  }

  /// A clip's effects as the cards draw them, read once per document
  /// revision and kept: on the comp's clock, so a card keys at the playhead
  /// as a layer's does.
  final _clipRead = ProgrammeClipEffects();

  Widget _clipBody(
    BuildContext context,
    CompositionReference comp,
    LayerReference layer,
    UuidValue clipId,
  ) {
    comp = onClock(comp, layer);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        final placement = ui.model.placement(clipId.toString());
        if (placement == null || placement.entry.layer != layer) {
          return const SizedBox.shrink();
        }
        final (:entry, :clip) = placement;
        final stack = _clipRead.read(placement);
        final parts = clip.reactions.parts;
        final applied = stack.where((fx) => !fx.transformCrop &&
            !parts.contains(fx.id) && clip.isAppliedEffect(fx.id)).toList();
        final first = clip.startFrame.toInt();
        final length = clip.endFrame.toInt() - first;
        final span = (first, length < 1 ? 1 : length);
        void changed() {
          Provider.of<LumitState>(context, listen: false)
              .notifyDocumentChanged();
          ui.model.refresh();
        }

        void addToClip(String name) {
          if (ui.addEffect(layer, name, clip: clipId)) changed();
        }
        final target = (layer: layer, clip: clipId);
        void stackMenu(Offset at) => _showStackMenu(context, at,
            effects: applied, onAdd: addToClip, clipTarget: target);

        final onClip = layer.forGraph(clipId);
        final lines = _reactionLines(
            context, onClip, stack, clip.reactions, _clipDrivers);
        final cards = _driverCards(
            context, ui, comp, onClip, parts, _clipDrivers, changed);

        _effects.clipInputs = null;
        final copy = clip.copy;
        final copyRows =
            copy == null ? null : _clipCopyRows(ui, layer, clipId);
        final copyCard = copy == null || copyRows == null
            ? null
            : _copyCard(
                context,
                ui,
                comp,
                [
                  CopyTarget(
                      layer: layer, clip: clipId, copy: copy, rows: copyRows),
                ],
                changed);

        return ReadOnlyRows(
          locked: entry.info.switches.locked,
          child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _Header(
              layerName: shownClipName(clip),
              clipOn: entry.info.name,
              onAdd: addToClip,
              onMenu: stackMenu,
            ),
            if (entry.info.kind != BridgeLayerKind.audio)
              lockedRow(entry.info.switches.locked, _ClipBlendRow(
                blend: clip.blend,
                onChanged: (index) {
                  try {
                    layer.setClipBlend(clip: clipId, index: index);
                  } catch (_) {
                  }
                  changed();
                },
              )),
            Expanded(
              // The keyframe strip spans the clip, and the keys cross on the
              // comp's clock, so its lanes need no offset.
              child: FxKeyStripHost(
                on: comp,
                of: target,
                spanStart: span.$1,
                spanFrames: span.$2,
                child: ProjectGraphDrop(target: target,
                child: DragTarget<EffectDragData>(
                onWillAcceptWithDetails: (d) => d.data.supportsAudio ||
                    !target.audioOnly(ui),
                onAcceptWithDetails: (details) async {
                  await details.data.landOn(layer,
                      clip: clipId, atFrame: ui.playheadFrame.value);
                  if (mounted) changed();
                },
                builder: (context, candidate, _) => DropZone(
                  weight: 1,
                  wash: 0.06,
                  lit: candidate.isNotEmpty,
                  child: GestureDetector(
                    behavior: HitTestBehavior.translucent,
                    onSecondaryTapUp: (d) => stackMenu(d.globalPosition),
                    child: DriverLevels(
                      key: const ValueKey('fx-driver-levels'),
                      layer: onClip,
                      active: _sectionShows('reactions-group', lines) ||
                          _sectionShows('drivers-group', cards),
                      child: ClipPropertyList(
                      key: const ValueKey('fx-clip-ground'),
                      controller: _clipScroll,
                      before: [
                        if (copyCard != null) copyCard,
                        ..._section(context, 'reactions-group',
                            l10n.reactionsBox, lines),
                        if (entry.info.kind == BridgeLayerKind.audio)
                          AudioControls(comp: comp, entry: entry, clip: clip,
                              filter: _filter.needle, onChanged: changed),
                      ],
                      properties: copy == null && (clip.placementTransform != null ||
                              clip.artworkLabel != null)
                          ? ClipArtworkControls(
                              comp: comp,
                              row: entry,
                              clip: clip,
                              onChanged: changed,
                              effectFilter: _filter.needle,
                            )
                          : null,
                      after: [
                        if (applied.isEmpty) _EmptyStack(onAdd: addToClip)
                        else ...[
                          _groupHeading(context, 'clip-effects', l10n.clipEffectsHeading),
                          if (_isOpen('clip-effects'))
                            for (var i = 0; i < stack.length; i++)
                              if (!stack[i].transformCrop && stack[i].partOf == null &&
                                  !parts.contains(stack[i].id) &&
                                  clip.isAppliedEffect(stack[i].id))
                              _clipEffectCard(context, ui, comp, layer, clipId, stack[i], i,
                                  changed, stack: stack),
                        ],
                        ..._section(
                            context, 'drivers-group', l10n.fxDrivers, cards),
                      ],
                    ),
                    ),
                  ),
                ),
              )),
              ),
            ),
          ],
        ));
      },
    );
  }

  ({int? revision, Map<UuidValue, BridgeEffectInstanceInfo?> rows})? _copyRead;

  BridgeEffectInstanceInfo? _clipCopyRows(
      LumitUiState ui, LayerReference layer, UuidValue clip) {
    final revision = ui.model.revision;
    var held = _copyRead;
    if (held == null || held.revision != revision) {
      held = _copyRead = (revision: revision, rows: {});
    }
    if (held.rows.containsKey(clip)) return held.rows[clip];
    BridgeEffectInstanceInfo? info;
    try {
      info = layer.getClipInputs(clip: clip, onCompClock: true)?.getInfo();
    } catch (_) {
    }
    return held.rows[clip] = info;
  }

  List<CopyTarget> _clipCopies(LumitUiState ui,
      List<CurvePlacement> picks) {
    final out = <CopyTarget>[];
    for (final pick in picks) {
      final copy = pick.clip.copy;
      if (copy == null ||
          (out.isNotEmpty && out.first.copy.comp != copy.comp)) {
        return const [];
      }
      final rows = _clipCopyRows(ui, pick.entry.layer, pick.clip.id);
      if (rows == null) return const [];
      out.add(CopyTarget(
          layer: pick.entry.layer, clip: pick.clip.id, copy: copy, rows: rows));
    }
    return out;
  }

  /// The copies the template card edits while a layer is the subject: the
  /// clips picked in the Cut timeline when several are copies of one
  /// template, else the shown layer with every other selected layer that is
  /// a copy of the same template.
  List<CopyTarget> _copiesFor(
      LumitUiState ui, LayerReference layer, BridgeLayerInfo info) {
    final id = layer.internallayerId;
    // The picked clips, while the layer on show is one they are on: a pick
    // left behind by a Cut timeline since shut is not followed.
    final clips = ui.cutClips.value.length > 1
        ? _clipCopies(ui, selectedEffectClips(ui)) : const <CopyTarget>[];
    if (clips.length > 1 &&
        clips.any((c) => c.layer.internallayerId == id)) {
      return clips;
    }
    final copy = info.copy;
    final rows = info.graphInputs;
    if (copy == null || rows == null) return const [];
    final picked = ui.selectedLayerIds;
    return [
      CopyTarget(layer: layer, copy: copy, rows: rows),
      if (picked.contains(id))
        for (final other in ui.model.layers)
          if (other.layer.internallayerId != id &&
              picked.contains(other.layer.internallayerId))
            if ((other.info.copy, other.info.graphInputs)
                case (final theirs?, final staged?)
                when theirs.comp == copy.comp)
              CopyTarget(layer: other.layer, copy: theirs, rows: staged),
    ];
  }

  Widget _copyCard(BuildContext context, LumitUiState ui,
      CompositionReference comp, List<CopyTarget> targets,
      VoidCallback changed) {
    final first = targets.first;
    final id = first.rows.id;
    final layer = first.layer;
    final clip = first.clip;
    // A clip's staged rows are found by the editor here, ahead of the clip's
    // own stack. A layer's are found as a placed graph's Inputs are.
    _effects.clipInputs = clip == null
        ? null
        : () => [
              if (layer.getClipInputs(clip: clip, onCompClock: true)
                  case final rows?)
                rows,
            ];
    // By the copy and not by its rows, whose id changes the first time the
    // copy stores a value: a box being typed in must keep its place.
    final name = 'copy-${clip ?? layer.internallayerId}';
    final open = _isOpen(name);
    final playhead = ui.playheadFrame.value;
    return SameCard(
      key: ValueKey<String>('fx-card-$name'),
      reading: [
        for (final t in targets) ...[
          t.layer.internallayerId,
          t.clip,
          t.copy.comp,
          t.copy.name,
          [
            for (final c in t.copy.controls)
              [c.id, c.label, c.kind, c.group, c.rows, c.options, c.own, c.fed],
          ],
          t.rows.id,
          t.rows.values,
          t.rows.derivedParams,
          [
            for (final r in t.rows.rowOptions) [r.id, r.options],
          ],
        ],
        open,
        playhead,
        _folds,
        _filter.needle,
        comp,
        l10n.localeName,
        [
          for (final p in first.rows.derivedParams)
            _effects.stagedValue(id, p.id),
        ],
      ],
      card: () => CopyCardFrb(
        targets: targets,
        comp: comp,
        editor: _effects,
        open: open,
        onToggle: () => _toggle(name),
        isGroupOpen: _isGroupOpen,
        onToggleGroup: _toggleGroup,
        allLayers: ui.model.layers,
        playheadFrame: playhead,
        onSeek: ui.scrubTo,
        onLive: (effect, param, value) => setState(() {
          _effects.live(comp, layer, effect, param, value,
              frame: ui.playheadFrame.value, scale: ui.viewerScale,
              audio: first.rows.audio);
        }),
        onChanged: changed,
        filter: _filter.needle,
      ),
    );
  }

  VoidCallback? _interfaceOf(BuildContext context, LumitUiState ui,
          BridgeEffectInstanceInfo fx) =>
      ui.extensions.carrying(fx.name)?.$2.interface_ ?? false
          ? () => showLfxInterface(context,
              matchName: fx.name, title: effectLabelOf(fx.name))
          : null;

  /// One clip effect's card: the layer card with the clip as the list its
  /// commands read. Like a group header's, it takes no part in the effect
  /// selection, and its heading only twirls.
  Widget _clipEffectCard(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    UuidValue clip,
    BridgeEffectInstanceInfo fx,
    int index,
    VoidCallback changed, {
    required List<BridgeEffectInstanceInfo> stack,
    Set<String> hideRows = const {},
  }) {
    final systems = _systemsIn(fx, stack);
    final system = _systemShown(systems);
    final worn = layer.forGraph(clip);
    void openShader() => ui.enterShaderGraph(worn, fx.id,
        effectName: fx.customName ?? effectLabelOf(fx.name));
    return _EffectSection(
      key: ValueKey<String>('fx-card-clip-$index'),
      system: system,
      systemList: _systemList(ui, worn, systems,
          order: () => [for (final e in stack) e.id], onChanged: changed),
      onDesign:
          system == null ? null : () => _openDesigner(worn, fx.id, system.id),
      hideRows: hideRows,
      info: fx,
      graphName: _graphNameOf(context, fx),
      clip: clip,
      open: _isOpen('fx-${fx.id}'),
      onToggle: () => _toggleEffect(fx.id, ui.selectedEffects.value),
      onFoldAll: (open) =>
          _foldAll(stack, open),
      driven: _driven,
      points: _points,
      cameraRows: _cameraRows,
      trackCorrected: ui.model.byId(layer.internallayerId)?.info.trackCorrected ?? false,
      vectorReason: fx.name == 'clone_deformer'
          ? cloneVectorReason(stack, stack.indexOf(fx), ui.model.layers)
          : null,
      onOpenInterface: _interfaceOf(context, ui, fx),
      onOpenShaderGraph: fx.name == 'custom_shader' ? openShader : null,
      stagedValue: _effects.stagedValue,
      onStackChanged: changed,
      onCancelLive: fx.audio ? () => setState(_effects.clear) : null,
      onWrite: (id, param, value) {
        _effects.write(layer, id, param, value, clip: clip);
        pickForPoint(ui, layer, fx, param, clip: clip);
        changed();
      },
      onWritePair: (id, values) {
        _effects.writeAll(layer, id, values, clip: clip);
        pickForPoint(ui, layer, fx, values.keys.first, clip: clip);
        changed();
      },
      onLive: (id, param, value) {
        pickForPoint(ui, layer, fx, param, clip: clip);
        setState(() => _effects.live(comp, layer, id, param, value,
            frame: ui.playheadFrame.value, scale: ui.viewerScale, clip: clip,
            audio: fx.audio));
      },
      pick: hideRows.isEmpty && ui.cutOverlap.value == null
          ? FxPick(selection: ui.pickedEffects, layer: clipFoldPrefix(clip), effect: fx.id)
          : null,
      renaming: _renamingEffect == fx.id,
      onRenamed: (name) {
        setState(() => _renamingEffect = null);
        EffectCommands(info: fx, layer: layer, comp: comp, clip: clip,
            onStackChanged: changed).rename(name);
      },
      onRenameCancelled: () => setState(() => _renamingEffect = null),
      onStartRename: ui.cutOverlap.value == null
          ? () => setState(() => _renamingEffect = fx.id) : null,
      onSelect: () {
        if (ui.cutOverlap.value != null) return;
        ui.pickEffect(layer, fx.id, clip: clip,
            order: [for (final e in stack) e.id]);
        if (fx.name == 'custom_shader' &&
            _headingTaps.putIfAbsent(fx.id, DoubleTap.new).tap()) {
          openShader();
        }
      },
      layer: layer,
      allLayers: ui.model.layers,
      comp: comp,
      playheadFrame: ui.playheadFrame.value,
      onSeek: ui.scrubTo,
      isGroupOpen: _isGroupOpen,
      onToggleGroup: _toggleGroup,
      pressed: _actionPressed,
      themedGraphs: ui.workspace.themedEffectGraphs,
      curvePlotSize: ui.workspace.curvePlotSize,
      onCurvePlotSize: ui.workspace.setCurvePlotSize,
      onAction: (effect, param) => _press(
          context, ui, layer, fx, effect, param,
          clip: clip,
          read: () => layer.getClipEffects(clip: clip, onCompClock: true)),
    );
  }

  /// The panel with a **group header** as its subject
  /// (docs/impl/group-effects.md §6): the header's own stack drawn with the
  /// same cards a layer's is, and the Add-effect road targeting the group.
  /// Null when the model no longer holds the group, or it has no member left
  /// to route writes through.
  Widget? _groupBody(
    BuildContext context,
    CompositionReference comp,
    UuidValue groupId,
  ) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        BridgeLayerGroup? group;
        for (final g in ui.model.groups) {
          if (g.id == groupId) group = g;
        }
        if (group == null) {
          // Fall back to the layer subject on the next frame — clearing here
          // inside build would notify mid-build.
          return _lastLayer == null
              ? PlaceholderPanel(
                  icon: LumitIcon.fx,
                  title: l10n.effectControls,
                  hint: l10n.effectControlsNoLayer,
                )
              : _body(context, comp, _lastLayer!);
        }
        final g = group;
        final gid = g.id;
        final layer = (g.members.isEmpty ? ui.model.layers.firstOrNull
            : ui.model.byId(g.members.first))?.layer;
        _effects.groupStack = () => comp.getGroupEffects(group: gid);
        _effects.clipStack = null;
        final bool Function(String)? filter = g.passThrough
            ? _passThroughEffects.contains
            : null;
        void addToGroup(String name) {
          try {
            comp.addGroupEffect(group: gid, name: name);
          } catch (_) {
            context.read<LumitState>().postNotice(l10n.groupEffectRefused);
          }
          ui.model.refreshIfMoved();
        }
        final styles = {for (final style in offeredStyles()) style.name: engineLabel(style.label)};
        final worn = {for (final fx in g.effects) if (styles.containsKey(fx.name)) fx.name};
        final effects = g.effects.where((fx) => !worn.contains(fx.name)).toList();

        Widget card(int index) {
          final fx = g.effects[index];
          if (layer != null) return _groupEffectCard(context, ui, comp, layer, g, index);
          return Padding(
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 4),
            child: Text(styles[fx.name] ?? effectLabelOf(fx.name),
                style: ThemeScope.of(context).theme.body),
          );
        }

        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _Header(
              layerName: g.name,
              onAdd: addToGroup,
              effectFilter: filter,
              onMenu: (at) => _showStackMenu(context, at,
                  effects: g.effects, onAdd: addToGroup, effectFilter: filter),
            ),
            Expanded(
              child: FxKeyStripHost(
                spanStart: 0,
                spanFrames: ui.model.durationFrames < 1 ? 1 : ui.model.durationFrames,
                child: DragTarget<EffectDragData>(
                onWillAcceptWithDetails: (details) => filter?.call(details.data.name) ?? true,
                onAcceptWithDetails: (details) async {
                  if (details.data.presetPath == null || layer == null) {
                    return addToGroup(details.data.name);
                  }
                  await details.data.landOn(layer,
                      group: gid, atFrame: ui.playheadFrame.value);
                  ui.model.refreshIfMoved();
                },
                builder: (context, candidate, _) => DropZone(
                  weight: 1,
                  wash: 0.06,
                  lit: candidate.isNotEmpty,
                  child: GestureDetector(
                    key: const ValueKey('fx-group-ground'),
                    behavior: HitTestBehavior.translucent,
                    onTap: ui.clearEffectSelection,
                    onSecondaryTapUp: (d) => _showStackMenu(
                        context, d.globalPosition,
                        effects: g.effects, onAdd: addToGroup, effectFilter: filter),
                    child: ListView(
                      padding: const EdgeInsets.symmetric(vertical: 4),
                      children: [
                        GroupHeaderControls(comp: comp, group: g),
                        if (effects.isEmpty) _EmptyStack(onAdd: addToGroup, effectFilter: filter),
                        for (var i = 0; i < g.effects.length; i++)
                          if (!worn.contains(g.effects[i].name)) card(i),
                        _groupHeading(context, 'group-styles-$gid', l10n.foldStyles,
                          trailing: Builder(builder: (button) => HouseButton(
                            small: true,
                            frameless: true,
                            onPressed: worn.length == styles.length ? null
                                : () => _addStyleMenu(button, worn, addToGroup),
                            child: LumitTooltip(message: l10n.tipAddLayerStyle,
                              child: glyph.LumitIcon(LumitIcons.addEffect, size: 12,
                                colour: ThemeScope.of(button).theme.textMuted)),
                          )),
                        ),
                        if (_isOpen('group-styles-$gid'))
                          for (var i = 0; i < g.effects.length; i++)
                            if (worn.contains(g.effects[i].name)) card(i),
                      ],
                    ),
                  ),
                ),
              ),
              ),
            ),
          ],
        );
      },
    );
  }

  /// One header effect's card: the layer card with the group as the
  /// list its commands read — like a style's, it takes no part in the effect
  /// selection, and its heading only twirls.
  Widget _groupEffectCard(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    BridgeLayerGroup group,
    int index,
  ) {
    final fx = group.effects[index];
    Widget card(CameraValues camera) => _EffectSection(
      key: ValueKey<String>('fx-card-group-$index'),
      info: fx,
      graphName: _graphNameOf(context, fx),
      group: group.id,
      open: _isOpen('fx-${fx.id}'),
      onOpenInterface: _interfaceOf(context, ui, fx),
      onToggle: () => _toggleEffect(fx.id, ui.selectedEffects.value),
      onFoldAll: (open) => _foldAll(group.effects, open),
      driven: const {},
      cameraRows: camera,
      stagedValue: _effects.stagedValue,
      onStackChanged: ui.model.refresh,
      onWrite: (id, param, value) {
        _effects.write(layer, id, param, value);
        ui.model.refresh();
      },
      onWritePair: (id, values) {
        _effects.writeAll(layer, id, values);
        ui.model.refresh();
      },
      onLive: (id, param, value) => setState(() {
        _effects.live(comp, layer, id, param, value,
            frame: ui.playheadFrame.value, scale: ui.viewerScale);
      }),
      onSelect: () {},
      layer: layer,
      allLayers: ui.model.layers,
      comp: comp,
      playheadFrame: ui.playheadFrame.value,
      onSeek: ui.scrubTo,
      isGroupOpen: _isGroupOpen,
      onToggleGroup: _toggleGroup,
      pressed: _actionPressed,
      themedGraphs: ui.workspace.themedEffectGraphs,
      curvePlotSize: ui.workspace.curvePlotSize,
      onCurvePlotSize: ui.workspace.setCurvePlotSize,
      onAction: (effect, param) => _press(
          context, ui, layer, fx, effect, param,
          read: () => comp.getGroupEffects(group: group.id)),
    );
    if (!takesCamera(fx)) return card(const {});
    final camera = ui.cameraRows(layer);
    return ListenableBuilder(
        listenable: camera, builder: (_, __) => card(camera.value));
  }

  Widget _body(
    BuildContext context,
    CompositionReference comp,
    LayerReference layer,
  ) {
    // A layer subject reads no group's stack and no clip's: the editor's
    // third place to look is only armed while one of those is the subject.
    _effects.groupStack = null;
    _effects.clipStack = null;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // **The panel does not listen to the playhead.** Every row that reads it —
    // a value under the playhead, a diamond that fills on a key — carries its
    // own `ValueListenableBuilder` on it, the way the Timeline's fold rows do,
    // so a scrub redraws those rows and nothing else. Listening here instead
    // rebuilt the whole panel on every frame of a scrub: measured at 312
    // widgets per playhead move on a three-layer project, which is what made
    // the playhead lag the pointer. The frame below is therefore a *snapshot*
    // for the few rows that cannot listen for themselves, and those are wrapped
    // in [AtPlayhead] where they are built.
    //
    // Which effects are picked is the shell's — the Timeline picks them
    // too — so the headings redraw when that changes, wherever the click
    // happened. The read model repaints the panel when anything commits:
    // an undo, a redo, or the same property dragged in the Timeline.
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) => SameCard(
        reading: [
          _builds,
          layer,
          ui.playheadFrame.value,
          ui.model.byId(layer.internallayerId),
          _layersRead(ui.model.layers),
          onClock(comp, layer),
          if (ui.workspace.interface.transformInEffectControls)
            ui.model.revision,
        ],
        card: () => _rows(context, comp, layer, ui.playheadFrame.value),
      ),
    );
  }

  Widget _rows(
    BuildContext context,
    CompositionReference comp,
    LayerReference layer,
    int playhead,
  ) {
    comp = onClock(comp, layer);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    var entry = ui.model.byId(layer.internallayerId);
    if (entry == null) {
      // Not in the fronted comp's model. Another comp has been fronted and
      // this layer lives in the one before it, so its rows stay up (item
      // 6.28) — held from the last read, since the model no longer carries
      // them. Missing from its OWN comp's model is a layer that has gone.
      entry = _heldComp == comp.internalid ||
              _heldEntry?.layer.internallayerId != layer.internallayerId
          ? null
          : _heldEntry;
    } else {
      _heldEntry = entry;
      _heldComp = comp.internalid;
    }
    if (entry == null) {
      return PlaceholderPanel(
        icon: LumitIcon.fx,
        title: l10n.effectControls,
        hint: l10n.effectControlsNoLayer,
      );
    }
    final info = entry.info;
    final parts = info.reactions.parts;
    final lines = _reactionLines(
        context, layer, info.effects, info.reactions, info.drivers);
    final cards = _driverCards(
        context, ui, comp, layer, parts, info.drivers, ui.model.refresh);
    final stacked = _stackIndices(info, audio: false);
    final headed =
        lines.isNotEmpty && stacked.isNotEmpty && _filter.needle.isEmpty;
    final layersRead = _layersRead(ui.model.layers);
    void addToLayer(String name) => ui.addEffect(layer, name);
    void stackMenu(Offset at) => _showStackMenu(context, at,
        effects: (ui.model.byId(layer.internallayerId)?.info.effects ?? info.effects)
            .where((fx) => !fx.transformCrop && !parts.contains(fx.id))
            .toList(),
        onAdd: addToLayer,
        layer: layer);

    return ReadOnlyRows(
      locked: info.switches.locked,
      child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SameCard(
          reading: [_builds, layer, shownLayerName(info)],
          card: () => _Header(
          layerName: shownLayerName(info),
          onAdd: addToLayer,
          onMenu: stackMenu,
          onFilter: _filter.show,
          filter: _filter.open
              ? rowFilterWell(context, _filter, key: const ValueKey('fx-filter'))
              : null,
        )),
        Expanded(
          child: FxKeyStripHost(
            on: comp,
            of: layer.internallayerId,
            spanStart: info.inFrame,
            spanFrames: info.outFrame - info.inFrame < 1
                ? 1
                : info.outFrame - info.inFrame,
          child: ProjectGraphDrop(target: (layer: layer, clip: null),
          child: DragTarget<EffectDragData>(
            onWillAcceptWithDetails: (d) => d.data.supportsAudio ||
                !(layer: layer, clip: null).audioOnly(ui),
            onAcceptWithDetails: (details) async {
              await details.data.landOn(layer, atFrame: ui.playheadFrame.value);
              ui.model.refresh();
            },
            builder: (context, candidate, _) => DropZone(
                  weight: 1,
                  wash: 0.06,
              lit: candidate.isNotEmpty,
              // **A click on nothing clears the pick.** Every other surface
              // in the editor works this way — the Timeline's lane ground,
              // the Project panel's floor, the graph canvas — and an effect
              // left lit after a click somewhere else pointed the next
              // Delete or Copy at something nobody was looking at.
              //
              // Translucent, so it sits *under* everything the rows claim: a
              // heading, a control or a row that answers the tap wins the
              // arena and this never hears it. What is left is the empty
              // spot.
              child: GestureDetector(
                key: const ValueKey('fx-ground'),
                behavior: HitTestBehavior.translucent,
                onTap: () => ui.pickDriver(null),
                onSecondaryTapUp: (d) => stackMenu(d.globalPosition),
                child: DriverLevels(
                  key: const ValueKey('fx-driver-levels'),
                  layer: layer,
                  active: _sectionShows('reactions-group', lines) ||
                      _sectionShows('drivers-group', cards),
                  child: RowMarquee(
                  scroll: _scroll,
                  onStart: (additive) {
                    final target = ui.selectedEffectTarget;
                    final before = ui.selectedEffects.value;
                    _restoreBox = () => ui.setEffectSelection(target?.layer ?? layer, before,clip:target?.clip);
                    _boxedOnto = additive && target == (layer:layer,clip:null) ? before : const [];
                  },
                  onCancel: () => _restoreBox?.call(),
                  onSelect: (_, rows) => _boxSelect(ui, layer, rows),
                  child: ValueEditScope(
                  shares: () => sharesOut(ui, '${layer.internallayerId}'),
                  run: (typed, edit) => fanEdit(
                      ui, context.read<LumitState>().project,
                      layerId: '${layer.internallayerId}', typed: typed, edit: edit),
                  child: ListView(
                  controller: _scroll,
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  children: noMarqueeRows([
                    ListenableBuilder(
                      listenable:
                          Listenable.merge([ui.selectedLayers, ui.cutClips]),
                      builder: (context, _) {
                        final copies = _copiesFor(ui, layer, info);
                        if (copies.isEmpty) {
                          _effects.clipInputs = null;
                          return const SizedBox.shrink();
                        }
                        return ValueEditScope(
                            run: (_, edit) => edit(),
                            child: _copyCard(
                                context, ui, comp, copies, ui.model.refresh));
                      },
                    ),
                    ..._section(
                        context, 'reactions-group', l10n.reactionsBox, lines),
                    // Source (a text layer's words, a solid's colour) and Retime
                    // ride with Transform behind the same choice: all three are
                    // the *layer*, and this panel is about the effects on it.
                    // Settings → Interface brings them back together. The
                    // filter reaches Transform's rows either way.
                    if (entry != null && (info.kind == BridgeLayerKind.audio || info.kind == BridgeLayerKind.bus))
                      AudioControls(comp: comp, entry: entry, filter: _filter.needle,
                          onChanged: ui.model.refresh)
                    else if (hasAuthoredProperties(info))
                      LayerPropertySections(
                        entry: entry!,
                        comp: comp,
                        effectFilter: _filter.needle,
                        onChanged: ui.model.refresh,
                      )
                    else if (info.kind != BridgeLayerKind.audio &&
                        info.kind != BridgeLayerKind.bus &&
                        (ui.workspace.interface.transformInEffectControls ||
                            _filter.needle.isNotEmpty)) ...[
                      if (_filter.needle.isEmpty)
                      SourceRowsFrb(
                        key: ValueKey<String>(
                            'src-card-${layer.internallayerId}'),
                        info: info,
                        layer: layer,
                        onChanged: ui.model.refresh,
                        comp: comp,
                        open: _isOpen('source'),
                        onToggle: () => _toggle('source'),
                      ),
                      if (_filter.needle.isEmpty)
                      AtPlayhead(
                        builder: (context, at) => FlowRowsFrb(
                          key: ValueKey<String>(
                              'flow-card-${layer.internallayerId}'),
                          info: info,
                          layer: layer,
                          onChanged: ui.model.refresh,
                          comp: comp,
                          playheadFrame: at,
                          onSeek: ui.scrubTo,
                          open: _isOpen('flow'),
                          onToggle: () => _toggle('flow'),
                        ),
                      ),
                      TransformCard(
                        key: ValueKey<String>(
                            'tf-card-${layer.internallayerId}'),
                        layer: layer,
                        comp: comp,
                        transform: info.transform,
                        axisModes: info.axisModes,
                        // A camera is 3D by construction whatever its switch
                        // says — its z and rotation rows must always
                        // draw. Decided here from the model the panel already
                        // holds, not by asking the engine per rebuild.
                        threeD: info.switches.threeD ||
                            info.kind == BridgeLayerKind.camera,
                        kind: meshKindOf(info),
                        twoNode: info.camera?.twoNode ?? false,
                        light: info.light,
                        acceptsLights: info.switches.acceptsLights,
                        material: info.material,
                        corrected: info.trackCorrected,
                        playheadFrame: playhead,
                        onSeek: ui.scrubTo,
                        onChanged: ui.model.refresh,
                        open: _isOpen('transform'),
                        onToggle: () => _toggle('transform'),
                        filter: _filter.needle,
                      ),
                    ],
                    // **The letters, one at a time**, and outside the
                    // choice above on purpose. Transform, Source and Retime move
                    // between this panel and the Timeline's fold because they
                    // exist in both; the Animators section has no Timeline home
                    // yet, so hiding it with them would hide the whole feature
                    // from anybody who has not turned the layer cards on. It
                    // shows itself only where there is something to show: a
                    // layer that is not a Text layer has no letters to animate.
                    // Its rows listen to the playhead one at a time, so the card
                    // itself does not have to.
                    if (!hasAuthoredProperties(info) && _filter.needle.isEmpty)
                    TextAnimatorRowsFrb(
                      key: ValueKey<String>(
                          'anim-card-${layer.internallayerId}'),
                      layer: layer,
                      solid: meshKindOf(info) == BridgeLayerKind.model,
                      onChanged: ui.model.refresh,
                      comp: comp,
                      playheadFrame: playhead,
                      onSeek: ui.scrubTo,
                      open: _isOpen('animators'),
                      onToggle: () => _toggle('animators'),
                    ),
                    if (info.copy == null &&
                        (info.graphInputs?.derivedParams.isNotEmpty ?? false))
                      _effectCard(context, ui, comp, layer, info, 0,
                          layersRead: layersRead, inputs: true),
                    if (info.materials case final materials?
                        when materials.isNotEmpty) ...[
                      if (!isGeometryOptions(materials.first))
                        _groupHeading(
                            context, 'materials-group', l10n.foldMaterials,
                            trailing: layer.canFindPictures()
                                ? _findPictures(context, layer)
                                : null),
                      if (isGeometryOptions(materials.first) ||
                          _isOpen('materials-group'))
                        for (var i = 0; i < materials.length; i++)
                          _effectCard(context, ui, comp, layer, info, i,
                              layersRead: layersRead,
                              style: true,
                              material: true),
                    ],
                    if (info.effects.every((fx) => fx.transformCrop ||
                        parts.contains(fx.id)))
                      _EmptyStack(onAdd: addToLayer)
                    else ...[
                      if (headed)
                        _groupHeading(context, 'effects-group', l10n.attrStack),
                      // The rack sits under its own Audio heading at the foot
                      // of the stack (AP5, "the stack is the rack"): an audio
                      // plugin is an ordinary stack entry, so its card is the
                      // same card, and only where it is *listed* changes. The
                      // indices stay stack indices, which is what keeps a drag
                      // within the group a reorder of the chain.
                      if (!headed || _isOpen('effects-group'))
                        for (final index in stacked)
                          _boxedCard(context, ui, comp, layer, info, index,
                              layersRead: layersRead),
                      if (_stackIndices(info, audio: true)
                          case final rack when rack.isNotEmpty) ...[
                        _groupHeading(
                            context, 'audio-group', l10n.workspaceAudio),
                        if (_isOpen('audio-group'))
                          for (final index in rack)
                            _boxedCard(context, ui, comp, layer, info, index,
                                layersRead: layersRead),
                      ],
                    ],
                    ..._section(
                        context, 'drivers-group', l10n.fxDrivers, cards),
                    // Styles under the stack, because that is where they render
                    // (docs/impl/layer-styles.md §3) — and only once the layer
                    // wears one: an empty heading is a promise the row cannot
                    // keep, and the Layer menu is where the first one is added.
                    if (info.styles.isNotEmpty) ...[
                      _stylesGroupHeading(context, ui, layer, info),
                      if (_isOpen('styles-group'))
                        for (var i = 0; i < info.styles.length; i++)
                          _effectCard(context, ui, comp, layer, info, i,
                              layersRead: layersRead, style: true),
                    ],
                  ]),
                ),
                ),
                ),
                ),
              ),
            ),
          )),
          ),
        ),
      ],
    ));
  }

  List<Widget> _reactionLines(BuildContext context, LayerReference layer,
          List<BridgeEffectInstanceInfo> effects, List<BridgeReacting> reactions,
          List<BridgeEffectInstanceInfo> drivers) =>
      [
        for (final r in reactions)
          if (r.reaction != null)
            if (_reactionFilter(context, layer, effects, r) case final filter?)
              ReactionLine(
                key: ValueKey<String>('fx-reaction-${reactionKey(r)}'),
                layer: layer,
                effects: effects,
                drivers: drivers,
                reaction: r,
                filter: filter,
                open: filter.isNotEmpty ||
                    _shut.contains('fx-reaction-${reactionKey(r)}'),
                onToggle: () => _toggle('fx-reaction-${reactionKey(r)}'),
              ),
      ];

  List<Widget> _driverCards(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    Set<UuidValue> parts,
    List<BridgeEffectInstanceInfo> drivers,
    VoidCallback changed,
  ) =>
      [
        for (final driver in drivers)
          if (!_driverHosts.containsKey(driver.id) && !parts.contains(driver.id))
            for (final shown in [
              driver,
              if (_shut.contains('fx-${driver.id}') || _filter.needle.isNotEmpty)
                ...drivers.where((d) => _driverHosts[d.id] == driver.id),
            ])
              if (_driverFilter(shown) case final filter?)
                _driverCard(context, ui, comp, layer, shown, filter, changed),
      ];

  bool _sectionShows(String storageKey, List<Widget> rows) =>
      rows.isNotEmpty && (_isOpen(storageKey) || _filter.needle.isNotEmpty);

  List<Widget> _section(BuildContext context, String storageKey, String label,
          List<Widget> rows) =>
      [
        if (rows.isNotEmpty)
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _groupHeading(context, storageKey, label),
              if (_sectionShows(storageKey, rows)) ...rows,
            ],
          ),
      ];

  String? _reactionFilter(BuildContext context, LayerReference layer,
      List<BridgeEffectInstanceInfo> effects, BridgeReacting r) {
    final needle = _filter.needle;
    bool holds(String words) => words.toLowerCase().contains(needle);
    if (holds(ReactionLine.titleOf(layer, effects, r))) return '';
    return ReactionLine.rowsOf(context, layer, r).any((row) => holds(row.label))
        ? needle
        : null;
  }

  String? _driverFilter(BridgeEffectInstanceInfo driver) {
    final needle = _filter.needle;
    bool holds(String words) => words.toLowerCase().contains(needle);
    if (holds(driver.customName ?? effectLabelOf(driver.name))) return '';
    return !_driverHosts.containsKey(driver.id) &&
                (holds(l10n.fxDrives) ||
                    (_driverEnds[driver.id] ?? const [])
                        .any((e) => holds(e.label))) ||
            instanceParameters(driver).any((p) => holds(engineLabel(p.label)))
        ? needle
        : null;
  }

  Widget _driverCard(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    BridgeEffectInstanceInfo driver,
    String filter,
    VoidCallback changed,
  ) {
    final id = driver.id;
    final ends = _driverEnds[id] ?? const <DriverEnd>[];
    final hosted = _driverHosts.containsKey(id);
    final open = _shut.contains('fx-$id');
    final renaming = _renamingEffect == id;
    final params = instanceParameters(driver);
    final playhead = ui.playheadFrame.value;
    EffectCommands commands() => EffectCommands(
          info: driver,
          layer: layer,
          comp: comp,
          driver: true,
          onStackChanged: changed,
        );
    return SameCard(
      effect: id,
      key: ValueKey<String>('fx-card-$id'),
      reading: [
        id,
        driver.name,
        driver.customName,
        driver.enabled,
        driver.values,
        driver.linkedPairs,
        driver.badgeReason,
        driver.badgeDetail,
        driver.derivedParams,
        driver.hiddenRows,
        driver.disabledRows,
        [
          for (final r in driver.rowOptions) [r.id, r.options],
        ],
        ends,
        hosted,
        open,
        renaming,
        playhead,
        _folds,
        _driven,
        filter,
        driver.hideDisabledRows && showAllEffectRows,
        layer,
        comp,
        ui.workspace.themedEffectGraphs,
        ui.workspace.curvePlotSize,
        l10n.localeName,
        [for (final p in params) _drivers.stagedValue(id, p.id)],
        if (params.any(_listsLayers)) _layersRead(ui.model.layers),
      ],
      card: () => Padding(
        padding: EdgeInsetsDirectional.only(start: hosted ? 12 : 0),
        child: _EffectSection(
          info: driver,
          driver: true,
          level: hosted ? null : DriverLevelBar(driver: id),
          open: open || filter.isNotEmpty,
          filter: filter,
          onToggle: () => _toggle('fx-$id'),
          onFoldAll: (open) => setState(() {
            _folds += 1;
            for (final other in _shownDrivers(ui)) {
              open
                  ? _shut.add('fx-${other.id}')
                  : _shut.remove('fx-${other.id}');
            }
          }),
          pick: DriverPick(ui, id),
          onSelect: () => ui.pickDriver(id),
          driven: _driven,
          renaming: renaming,
          onRenamed: (name) {
            setState(() => _renamingEffect = null);
            commands().rename(name);
          },
          onRenameCancelled: () => setState(() => _renamingEffect = null),
          onStartRename: () => setState(() => _renamingEffect = id),
          lead: [
            for (final (i, end) in (ends.isEmpty ? const [null] : ends).indexed)
              if (!hosted &&
                  '${l10n.fxDrives} ${end?.label ?? ''}'
                      .toLowerCase()
                      .contains(filter))
                DrivesRow(
                  key: ValueKey<String>('fx-drives-$id-$i'),
                  layer: layer,
                  comp: comp,
                  driver: id,
                  end: end,
                  hiddenRows: () => _hiddenRowsOn(ui, layer),
                  onChanged: changed,
                ),
          ],
          stagedValue: _drivers.stagedValue,
          onStackChanged: changed,
          onWrite: (effect, param, value) {
            _drivers.write(layer, effect, param, value);
            changed();
          },
          onWritePair: (effect, values) {
            _drivers.writeAll(layer, effect, values);
            changed();
          },
          onLive: (effect, param, value) => _drivers.live(
              comp, layer, effect, param, value,
              frame: ui.playheadFrame.value, scale: ui.viewerScale),
          layer: layer,
          allLayers: ui.model.layers,
          comp: comp,
          playheadFrame: playhead,
          onSeek: ui.scrubTo,
          isGroupOpen: _isGroupOpen,
          onToggleGroup: _toggleGroup,
          pressed: _actionPressed,
          themedGraphs: ui.workspace.themedEffectGraphs,
          curvePlotSize: ui.workspace.curvePlotSize,
          onCurvePlotSize: ui.workspace.setCurvePlotSize,
          onAction: (effect, param) {
            if (driver.name != 'expression' ||
                !editExpressionOn(
                  context: context,
                  home: InstanceHome.drivers(layer),
                  effect: effect,
                  param: param,
                  onApplied: changed,
                )) {
              pressEffectAction(
                  context, layer, effect, param, ui.playheadFrame.value);
            }
          },
        ),
      ),
    );
  }

  Set<String> _hiddenRowsOn(LumitUiState ui, LayerReference layer) {
    final effects = layer.graphClip == null
        ? ui.model.byId(layer.internallayerId)?.info.effects
        : ui.model.placement('${layer.graphClip}')?.clip.effects;
    final parts = layer.graphTarget.reactionParts(ui);
    return {
      for (final fx in [...?effects, ..._shownDrivers(ui)])
        for (final row in parts.contains(fx.id)
            ? fx.values.map((v) => v.id)
            : fx.hiddenRows)
          '${fx.id}/$row',
    };
  }

  Widget _boxedCard(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    BridgeLayerInfo info,
    int index, {
    required List<Object?> layersRead,
  }) {
    final id = info.effects[index].id;
    return MarqueeRow(
      key: ValueKey<String>('fx-boxed-$id'),
      id: id,
      child: _effectCard(context, ui, comp, layer, info, index,
          layersRead: layersRead),
    );
  }

  void _boxSelect(LumitUiState ui, LayerReference layer, Set<Object> rows) {
    final next = [
      for (final e in ui.model.byId(layer.internallayerId)?.info.effects ??
          const <BridgeEffectInstanceInfo>[])
        if (rows.contains(e.id) || _boxedOnto.contains(e.id)) e.id,
    ];
    if (!listEquals(next, ui.selectedEffects.value)) {
      ui.setEffectSelection(layer, next);
    }
  }

  List<int> _stackIndices(BridgeLayerInfo info, {required bool audio}) {
    final (effects, parts) = (info.effects, info.reactions.parts);
    return [
      for (var i = 0; i < effects.length; i++)
        if (!effects[i].transformCrop && effects[i].audio == audio &&
            effects[i].partOf == null && !parts.contains(effects[i].id)) i,
    ];
  }

  /// One twirling heading over a group of cards — the Audio rack's and the
  /// Styles fold's, which are the same row: a twirl, a word, and at most one
  /// command at the far end.
  ///
  /// [storageKey] is both what the fold is remembered under and what the row is
  /// keyed by, so a heading cannot be open under one name and keyed by another.
  Widget _groupHeading(
    BuildContext context,
    String storageKey,
    String label, {
    Widget? trailing,
  }) {
    final t = ThemeScope.of(context).theme;
    final open = _isOpen(storageKey);
    return HoverMark(
      onPressed: () => _toggle(storageKey),
      ringInside: true,
      builder: (context, lit) {
        final ink = Color.lerp(t.textMuted, t.textPrimary, lit)!;
        return GestureDetector(
          key: ValueKey<String>('fx-$storageKey'),
          behavior: HitTestBehavior.opaque,
          onTap: () => _toggle(storageKey),
          child: Padding(
            padding: EdgeInsetsDirectional.fromSTEB(
                10 + (fxStopwatchColumn - iconSize) / 2, 8, 10, 2),
            child: Row(
              children: [
                TwirlSweep(
                  open: open,
                  onToggle: () => _toggle(storageKey),
                  child: TwirlTurn(
                  open: open,
                  child: lumitIcon(
                    open ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                    size: iconSize,
                    color: ink,
                  ),
                )),
                const SizedBox(width: 2),
                Expanded(
                  child: Text(
                    label,
                    style: t.small.copyWith(color: ink),
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                if (trailing != null) ...[
                  trailing,
                  SizedBox(width: FxKeyStripScope.widthOf(context)),
                ],
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _findPictures(BuildContext context, LayerReference layer) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: l10n.findModelPictures,
      child: HouseButton(
        key: const ValueKey<String>('fx-find-pictures'),
        frameless: true,
        small: true,
        padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 2),
        onPressed: _findingPictures ? null : () => _seekPictures(layer),
        child: glyph.LumitIcon(LumitIcons.link, size: 12, colour: t.textMuted),
      ),
    );
  }

  Future<void> _seekPictures(LayerReference layer) async {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    setState(() => _findingPictures = true);
    try {
      final found = await layer.findPictures();
      app.postNotice(l10n.modelPicturesFound(found));
      if (found > 0) ui.model.refresh();
    } catch (_) {
      app.postNotice(l10n.modelPicturesFailed, error: true);
    } finally {
      if (mounted) setState(() => _findingPictures = false);
    }
  }

  /// The **Styles** heading over the layer's styles
  /// (docs/impl/layer-styles.md §6), twirling like the Audio one, with the
  /// add-a-style menu on its own button.
  ///
  /// The menu lists the seven Lumit draws, each greyed once the layer wears it
  /// — the same rule the Layer menu's rows follow, because it is the engine's:
  /// `add_style` refuses a second copy of a style, and a menu that offered one
  /// would be offering a refusal.
  Widget _stylesGroupHeading(
    BuildContext context,
    LumitUiState ui,
    LayerReference layer,
    BridgeLayerInfo info,
  ) {
    final t = ThemeScope.of(context).theme;
    final worn = {for (final s in info.styles) s.name};
    return _groupHeading(
      context,
      'styles-group',
      l10n.foldStyles,
      trailing: LumitTooltip(
        message: l10n.tipAddLayerStyle,
        child: Builder(builder: (context) => HouseButton(
          key: const ValueKey<String>('fx-add-style'),
          frameless: true,
          small: true,
          padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 2),
          onPressed: worn.length < offeredStyles().length
              ? () => _addStyleMenu(context, worn, (name) {
                    try {
                      layer.addStyle(name: name);
                    } catch (_) {}
                    context.read<LumitState>().notifyDocumentChanged();
                    ui.model.refresh();
                  })
              : null,
          child: glyph.LumitIcon(LumitIcons.addEffect,
              size: 12,
              colour: worn.length < offeredStyles().length
                  ? t.textMuted
                  : t.textDisabled),
        )),
      ),
    );
  }

  void _addStyleMenu(BuildContext context, Set<String> worn,
      ValueChanged<String> add) {
    final box = context.findRenderObject() as RenderBox?;
    final at = box == null
        ? Offset.zero
        : box.localToGlobal(box.size.bottomLeft(Offset.zero));
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) => FloatSurface(
        width: 190,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            // Only the styles this layer can still take. A menu of dead rows
            // tells you what you cannot do, which is not what a menu is for
            // (docs/15, no punishment UI) — and the Layer menu, whose rows do
            // grey, is where the whole family is always visible.
            for (final style in offeredStyles())
              if (!worn.contains(style.name))
                MenuRow(
                  key: ValueKey<String>('fx-add-style-${style.name}'),
                  onPressed: () {
                    close(null);
                    add(style.name);
                  },
                  child: Text(engineLabel(style.label)),
                ),
          ],
        ),
      ),
    );
  }

  /// One effect's card, wherever it is listed — under the stack or under the
  /// Audio heading. `index` is the effect's **stack** position, which is what
  /// every command on the card acts through.
  ///
  /// With `style` set it draws a **layer style** instead: the same
  /// card, indexing the layer's other list. A style takes no part in the effect
  /// selection — Copy, Paste, Delete and the reorder all act on the stack, and
  /// nine fixed slots can do none of the four — so it is drawn unpicked and its
  /// heading only twirls.
  ///
  /// With `inputs` set it draws a placed graph's **Inputs** the same way, and
  /// `index` is not read: there is only one.
  Widget _effectCard(
    BuildContext context,
    LumitUiState ui,
    CompositionReference comp,
    LayerReference layer,
    BridgeLayerInfo info,
    int index, {
    required List<Object?> layersRead,
    bool style = false,
    bool inputs = false,
    bool material = false,
  }) {
    final playhead = ui.playheadFrame.value;
    final fx = inputs
        ? info.graphInputs!
        : material
            ? info.materials![index]
            : style
                ? info.styles[index]
                : info.effects[index];
    // The Inputs card is headed Inputs: the graph's own name is the layer's.
    // A material its file gives no name is numbered.
    final graphName = inputs
        ? l10n.foldInputs
        : material
            ? l10n.modelMaterialNumbered(index + 1)
            : _graphNameOf(context, fx);
    final fixed = style || inputs;
    // A model with many materials starts with each closed, so its first
    // look is a list of names rather than a wall of rows. Geometry options
    // start closed on every Text and Shape layer, so selecting a layer never
    // asks the engine for their rows. A card closed from the start draws none
    // until it's first opened, then keeps them for the twirl to close over.
    // A 3D shape's are what it is, so they start open.
    final startsClosed = material &&
        (info.materials!.length > 3 || fx.name == 'geometry_options');
    // A Clone deformer reads the Clone to points above it, which is in the
    // stack rather than on its card.
    final vectorReason =
        !style && !inputs && !material && fx.name == 'clone_deformer'
            ? cloneVectorReason(info.effects, index, ui.model.layers)
            : null;
    final open =
        startsClosed ? _shut.contains('fx-${fx.id}') : _isOpen('fx-${fx.id}');
    if (open) _everOpen.add(fx.id);
    final drawsRows = !startsClosed || _everOpen.contains(fx.id);
    final renaming = _renamingEffect == fx.id;
    final params = instanceParameters(fx);
    // The row filter: a heading that holds the text keeps every row, a card
    // with no row that does is left out altogether.
    final needle = _filter.needle;
    var filter = '';
    if (needle.isNotEmpty) {
      // The heading's name is looked up only while filtering: this runs for
      // every card on every selection, and the catalogue walk is not free.
      final heading = (fx.customName ?? graphName ?? effectLabelOf(fx.name))
          .toLowerCase();
      filter = heading.contains(needle) ? '' : needle;
      if (filter.isNotEmpty &&
          !params.any(
              (p) => engineLabel(p.label).toLowerCase().contains(filter))) {
        return const SizedBox.shrink();
      }
    }
    final interface =
        !fixed && (ui.extensions.carrying(fx.name)?.$2.interface_ ?? false);
    final systems = fixed || material
        ? const <BridgeEffectInstanceInfo>[]
        : _systemsIn(fx, info.effects);
    final system = _systemShown(systems);
    return SameCard(
      effect: fx.id,
      key: ValueKey<String>(
          'fx-card-${material ? 'material-' : style ? 'style-' : ''}${fx.id}'),
      // Everything the card draws from. Read [SameCard] before adding to the
      // card below: a fact that is not in here is one the card may not hold.
      reading: [
        fx.id,
        fx.name,
        fx.customName,
        fx.enabled,
        fx.audio,
        fx.values,
        fx.linkedPairs,
        fx.badgeReason,
        fx.badgeDetail,
        fx.derivedParams,
        fx.hiddenRows,
        fx.disabledRows,
        [
          for (final r in fx.rowOptions) [r.id, r.options],
        ],
        fx.nodeGraphComp,
        [
          for (final e in systems.skip(1)) ...[
            e.id,
            e.customName,
            e.enabled,
            e.values,
            e.hiddenRows,
            e.disabledRows,
            [for (final p in instanceParameters(e)) _effects.stagedValue(e.id, p.id)],
          ],
        ],
        system?.id,
        info.trackCorrected,
        vectorReason,
        graphName,
        open,
        drawsRows,
        renaming,
        style,
        inputs,
        material,
        interface,
        playhead,
        _actionPressed,
        _folds,
        _driven,
        _points,
        _cameraRows,
        filter,
        fx.hideDisabledRows && showAllEffectRows,
        layer.internallayerId,
        comp,
        ui.workspace.themedEffectGraphs,
        ui.workspace.curvePlotSize,
        // The language every label on the card is in. It is a global rather
        // than something inherited, so a card that kept its build would keep
        // the words it was built with (l10n/strings.dart).
        l10n.localeName,
        [for (final p in params) _effects.stagedValue(fx.id, p.id)],
        // A row that lists the comp's layers draws names from outside this
        // card, so a card with one follows every re-read of the model.
        if (params.any(_listsLayers)) layersRead,
      ],
      card: () => _EffectSection(
        info: fx,
        system: system,
        systemList: _systemList(ui, layer, systems,
            order: () => [
                  for (final e in ui.model
                          .byId(layer.internallayerId)
                          ?.info
                          .effects ??
                      info.effects)
                    e.id,
                ],
            onChanged: ui.model.refresh),
        onDesign: system == null
            ? null
            : () => _openDesigner(layer, fx.id, system.id),
        vectorReason: vectorReason,
        graphName: graphName,
        style: style,
        inputs: inputs,
        material: material,
        open: open || filter.isNotEmpty,
        filter: filter,
        drawsRows: drawsRows,
        onToggle: () => _toggleEffect(fx.id, ui.selectedEffects.value),
        onFoldAll: (open) {
          final now = ui.model.byId(layer.internallayerId)?.info ?? info;
          _foldAll(
              material
                  ? now.materials ?? const []
                  : style
                  ? now.styles
                  : fixed
                      ? [fx]
                      : now.effects,
              open != startsClosed);
        },
        // The selection this heading follows, rather than an answer read here
        // and handed down: a pick recolours the heading and rebuilds nothing
        // above it. A style takes no part in the effect selection, so its
        // heading only twirls.
        pick: fixed
            ? null
            : FxPick(
                selection: ui.pickedEffects,
                layer: layer.internallayerId.toString(),
                effect: fx.id,
              ),
        driven: _driven,
        points: _points,
        cameraRows: _cameraRows,
        renaming: renaming,
        onRenamed: (name) {
          setState(() => _renamingEffect = null);
          EffectCommands(
            info: fx,
            layer: layer,
            comp: comp,
            style: style,
            onStackChanged: ui.model.refresh,
          ).rename(name);
        },
        onRenameCancelled: () => setState(() => _renamingEffect = null),
        onStartRename:
            inputs || material
                ? null
                : () => setState(() => _renamingEffect = fx.id),
        onSelect: () {
          if (fixed) return;
          // The run a Shift-click reaches over is read at the click. A card is
          // not rebuilt when a neighbour is removed, so an order held from the
          // last build could name an effect that has gone.
          final stack = ui.model.byId(layer.internallayerId)?.info.effects ??
              info.effects;
          ui.pickEffect(
            layer,
            fx.id,
            order: [for (final e in stack) e.id],
          );
          // **Double-clicking a Custom shader's heading enters its inner
          // graph** — the heading and the Graph panel's box are one
          // selection, so they are one door. The first click still picks,
          // exactly as it did.
          if (fx.name == 'custom_shader' &&
              _headingTaps.putIfAbsent(fx.id, DoubleTap.new).tap()) {
            ui.enterShaderGraph(layer, fx.id,
                effectName: fx.customName ?? effectLabelOf(fx.name));
          }
        },
        onOpenInterface: interface ? _interfaceOf(context, ui, fx) : null,
        onOpenShaderGraph: fx.name == 'custom_shader' && !style
            ? () => ui.enterShaderGraph(layer, fx.id,
                effectName: fx.customName ?? effectLabelOf(fx.name))
            : null,
        stagedValue: _effects.stagedValue,
        trackCorrected: info.trackCorrected,
        onCancelLive: fx.audio ? () => setState(_effects.clear) : null,
        onStackChanged: ui.model.refresh,
        onWrite: (id, param, value) {
          _effects.write(layer, id, param, value);
          ui.model.refresh();
          if (!fixed) pickForPoint(ui, layer, fx, param);
        },
        onWritePair: (id, values) {
          _effects.writeAll(layer, id, values);
          ui.model.refresh();
          if (!fixed) pickForPoint(ui, layer, fx, values.keys.first);
        },
        onLive: (id, param, value) {
          if (!fixed) pickForPoint(ui, layer, fx, param);
          _effects.live(comp, layer, id, param, value,
              frame: ui.playheadFrame.value, scale: ui.viewerScale);
        },
        layer: layer,
        // The list a layer-valued row picks from. A card that draws one is
        // rebuilt whenever [_layersRead] moves, so the list it holds says the
        // same as the comp does.
        allLayers: ui.model.layers,
        comp: comp,
        playheadFrame: playhead,
        onSeek: ui.scrubTo,
        isGroupOpen: _isGroupOpen,
        onToggleGroup: _toggleGroup,
        pressed: _actionPressed,
        themedGraphs: ui.workspace.themedEffectGraphs,
        curvePlotSize: ui.workspace.curvePlotSize,
        onCurvePlotSize: ui.workspace.setCurvePlotSize,
        onAction: (effect, param) =>
            _press(context, ui, layer, fx, effect, param),
      ),
    );
  }

  /// **What the panel's layer-valued rows can draw from the rest of the
  /// comp**: the names a picker lists, and the masks and clips inside them.
  ///
  /// Read once per rebuild and **held while it reads the same**, so a card
  /// compares one object instead of walking the comp. Every effect carries a
  /// matte row, so without this every card would follow every edit made
  /// anywhere in the comp — which is the whole of what [SameCard] is for.
  ///
  /// Not in here: whether a layer has a picture, which only a bridge call
  /// answers and which the picker asks for itself when it is opened.
  List<Object?> _layersRead(List<BridgeLayerEntry> layers) {
    final read = <Object?>[
      for (final entry in layers) ...[
        entry.layer.internallayerId,
        entry.info.name,
        for (final mask in entry.info.masks) ...[mask.id, mask.name],
        for (final clip in entry.info.clips) ...[
          clip.id,
          clip.sourceName,
          clip.startFrame,
        ],
      ],
    ];
    final held = _layersHeld;
    if (held != null && _sameReading(held, read)) return held;
    return _layersHeld = read;
  }

  List<Object?>? _layersHeld;

  /// Does this row list the comp's **layers**? A Layer, a Mask path and a
  /// Clip parameter all name something from outside the effect they sit on,
  /// which is why a card holding one cannot be handed back unchanged when the
  /// rest of the comp has moved.
  static bool _listsLayers(BridgeParamInfo param) =>
      param.kind is BridgeParamKind_Layer ||
      param.kind is BridgeParamKind_MaskPath ||
      param.kind is BridgeParamKind_Clip;
}

/// One effect's card and **the reading it was built from**, so a rebuild of
/// the panel that says nothing new about this effect costs nothing.
///
/// Every edit is a document revision, so the panel is rebuilt from the read
/// model — and it used to hand the framework a freshly built card for every
/// effect on the layer. Removing one effect from a four-effect stack redrew
/// 2258 widgets, and the figure grew with the stack. The card here is built
/// only when [reading] moves; the rest of the time the *same instance* is
/// handed back, which `Element.updateChild` short-circuits — no rebuild, and
/// no layout either. It is the trick the Timeline's blocks use for a scroll
/// (docs/impl/ui-performance.md §4.3), decided by what was read rather than
/// by identity, because the model hands out fresh objects on every read.
///
/// **What that asks of the card.** The card left on screen is the one built
/// from the *old* reading, closures and all, so nothing inside it may hold a
/// fact that is missing from [reading]. A position in the stack is the one
/// that bites — it moves when a neighbour goes — so every command that needs
/// one reads it at the gesture (`_EffectSection._place`) instead.
class SameCard extends StatefulWidget {
  const SameCard(
      {super.key, required this.reading, required this.card, this.effect});

  final List<Object?> reading;

  final UuidValue? effect;

  /// The card itself, built on demand: a reading that has not moved never
  /// calls this.
  final Widget Function() card;

  @override
  State<SameCard> createState() => _SameCardState();
}

class _SameCardState extends State<SameCard> {
  Widget? _card;
  bool _staged = false;

  @override
  void initState() {
    super.initState();
    EffectStackEditor.staging.addListener(_onStaging);
  }

  @override
  void dispose() {
    EffectStackEditor.staging.removeListener(_onStaging);
    super.dispose();
  }

  void _onStaging() {
    final effect = widget.effect;
    if (effect == null) return;
    final staged =
        EffectStackEditor.staging.value.keys.any((key) => key.$1 == effect);
    if (!staged && !_staged) return;
    _staged = staged;
    setState(() => _card = null);
  }

  @override
  void didUpdateWidget(covariant SameCard old) {
    super.didUpdateWidget(old);
    if (!_sameReading(widget.reading, old.reading)) _card = null;
  }

  @override
  Widget build(BuildContext context) => _card ??= widget.card();
}

/// Two readings, compared a list deep.
///
/// The read model builds a fresh list for every value it holds, so two
/// readings of an effect nobody touched are equal in content and never the
/// same object. Everything else is compared with `==` — the generated types
/// carry it, and the panel's own state (the driven map) is replaced only when
/// it differs, so identity is the honest answer there.
bool _sameReading(List<Object?> a, List<Object?> b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    final one = a[i];
    final other = b[i];
    if (one is List && other is List) {
      if (!_sameReading(one, other)) return false;
    } else if (one != other) {
      return false;
    }
  }
  return true;
}

/// Rebuild just this much of the panel when the playhead moves.
///
/// Most rows here listen to the playhead for themselves (`EffectParamRowFrb`,
/// `KeyframeControlsFrb`, the transform rows). A few cannot: they sample a
/// curve in their own `build`, or — like the levels trace — ask the engine for
/// something new from `didUpdateWidget`, which only runs when the frame arrives
/// as a *property*. Those are built through this, so they keep following a
/// scrub without the panel above them following it too.
class AtPlayhead extends StatelessWidget {
  const AtPlayhead({super.key, required this.builder});

  final Widget Function(BuildContext context, int frame) builder;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int>(
        valueListenable:
            Provider.of<LumitUiState>(context, listen: false).playheadFrame,
        builder: (context, frame, _) => builder(context, frame),
      );
}

/// The ground an effect is dropped on, lit while one is over it. It lights up
/// as the dock's own drop preview does, and the edge is drawn over [child] so
/// nothing in it shifts.
class _ClipBlendRow extends StatelessWidget {
  final int? blend;
  final ValueChanged<int?> onChanged;
  const _ClipBlendRow({required this.blend, required this.onChanged});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final modes = blendModeNames();
    return Container(
      color: t.surface1,
      padding: const EdgeInsets.fromLTRB(10, 0, 10, 6),
      child: Row(
        children: [
          Text(l10n.tipBlendMode,
              style: t.small.copyWith(color: t.textSecondary)),
          const SizedBox(width: 8),
          Flexible(
            child: BareDropdown<int>(
              key: const ValueKey('fx-clip-blend'),
              dense: true,
              value: blend == null || blend! >= modes.length ? -1 : blend!,
              options: [for (var i = -1; i < modes.length; i++) i],
              label: (i) =>
                  i < 0 ? l10n.clipBlendFromLayer : engineLabel(modes[i]),
              onChanged: (i) => onChanged(i < 0 ? null : i),
            ),
          ),
        ],
      ),
    );
  }
}

class _Header extends StatelessWidget {
  final String layerName;

  final String? clipOn;

  final String? mark;

  /// Where the add button adds to. An overlap has no stack to add to.
  final ValueChanged<String>? onAdd;
  final bool Function(String)? effectFilter;

  final ValueChanged<Offset> onMenu;

  final Widget? filter;

  final VoidCallback? onFilter;
  const _Header({
    required this.layerName,
    this.clipOn,
    this.mark,
    this.onAdd,
    this.effectFilter,
    required this.onMenu,
    this.filter,
    this.onFilter,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onSecondaryTapUp: (d) => onMenu(d.globalPosition),
      child: Container(
        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
        color: t.surface1,
        child: _row(context, t),
      ),
    );
  }

  Widget _row(BuildContext context, LumitTheme t) {
    return Row(
      children: [
        SizedBox(
          width: fxStopwatchColumn,
          child: lumitIcon(LumitIcon.fx, size: iconSize, color: t.textMuted),
        ),
        const SizedBox(width: 6),
        if (filter case final well?)
          Expanded(child: well)
        else
        Expanded(
          child: Row(
            children: [
              Flexible(
                child: Text(layerName,
                    style: t.bodyPrimary, overflow: TextOverflow.ellipsis),
              ),
              if (clipOn case final layer?) ...[
                const SizedBox(width: 8),
                LumitTooltip(
                  message: layer,
                  child: HouseBadge(
                    key: const ValueKey('fx-clip-mark'),
                    label: t.kickerCase(mark ?? l10n.effectControlsClip),
                    dot: false,
                  ),
                ),
              ],
            ],
          ),
        ),
        if (onFilter case final show? when filter == null)
          rowFilterMark(context, show, key: const ValueKey('fx-filter-mark')),
        const FxKeyStripToggle(),
        const SizedBox(width: 4),
        // Its own context, so the menu drops from the *button* rather than
        // from the header row's left edge — which is where it used to land.
        if (onAdd case final add?)
          Builder(
            builder: (buttonContext) => LumitTooltip(
              message: l10n.addEffect,
              child: HouseButton(
                key: const ValueKey('fx-add'),
                small: true,
                frameless: true,
                padding: const EdgeInsets.all(1),
                onPressed: () => showAddEffectMenu(buttonContext, add, accepts: effectFilter),
                child: glyph.LumitIcon(LumitIcons.addEffect,
                    size: iconSize, colour: t.textSecondary),
              ),
            ),
          ),
      ],
    );
  }
}

class _EmptyStack extends StatelessWidget {
  final ValueChanged<String> onAdd;
  final bool Function(String)? effectFilter;
  const _EmptyStack({required this.onAdd, this.effectFilter});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Padding(
      padding: const EdgeInsets.fromLTRB(10, 2, 10, 2),
      child: fxTwoColumnRow(
        context: context,
        name: const SizedBox.shrink(),
        control: Builder(
          builder: (button) => HouseButton(
            key: const ValueKey('fx-empty-add'),
            small: true,
            onPressed: () => showAddEffectMenu(button, onAdd, accepts: effectFilter),
            child: Text(t.propertyCase(l10n.addEffect)),
          ),
        ),
      ),
    );
  }
}

/// The Add-effect menu: one row per category, each opening onto its effects
/// (Add effect → Stylise → Glow).
///
/// [context] is the *button's*, so the menu drops from it rather than from the
/// panel's left edge. The whole list used to be one 380 px scroller, which is
/// a lot of reading to find one effect.
///
/// [category] narrows the catalogue to one family: the Audio timeline's clip
/// header passes `audio`, so its add button offers everything a clip can
/// actually be heard through and nothing else. The **family**, not the
/// provenance: Lumit's own audio effects and a hosted plugin file under the
/// one Audio key, and a menu that asked where an entry came from would offer
/// half of them.
Future<void> showAddEffectMenu(BuildContext context, ValueChanged<String> onAdd,
    {String? category, bool Function(String)? accepts}) async {
  final ui = context.read<LumitUiState?>();
  if (category == null && ui != null) {
    final targets = selectedEffectTargets(ui, ui.selectedLayers.value);
    if (targets.isNotEmpty && targets.every((t) => t.audioOnly(ui))) category = 'audio';
  }
  final box = context.findRenderObject();
  if (box is! RenderBox) return;
  // Dropped from the button's left edge so a wide menu opens back across the
  // panel rather than off its right side.
  final origin = box.localToGlobal(Offset(0, box.size.height + 4));
  final catalogue = listEffects();
  await showLumitPopup<void>(
    context: context,
    position: origin,
    builder: (close) => FloatSurface(
      width: 200,
      child: _AddEffectMenu(
        close: () => close(null),
        onAdd: onAdd,
        catalogue: catalogue,
        category: category,
        accepts: accepts,
      ),
    ),
  );
}

class _AddEffectMenu extends StatefulWidget {
  final VoidCallback close;
  final ValueChanged<String> onAdd;
  final List<BridgeEffectInfo> catalogue;
  final String? category;
  final bool Function(String)? accepts;

  const _AddEffectMenu({
    required this.close,
    required this.onAdd,
    required this.catalogue,
    this.category,
    this.accepts,
  });

  @override
  State<_AddEffectMenu> createState() => _AddEffectMenuState();
}

class _AddEffectMenuState extends State<_AddEffectMenu> {
  final TextEditingController _query = TextEditingController();
  late final _groups =
      _groupEffects(widget.catalogue, widget.category, widget.accepts);
  List<BridgeEffectInfo> _found = const [];
  String _needle = '';

  @override
  void initState() {
    super.initState();
    _query.addListener(_search);
  }

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
  }

  void _search() {
    final needle = _query.text.trim().toLowerCase();
    if (needle == _needle) return;
    int rank(BridgeEffectInfo effect) {
      final label = engineLabel(effect.label).toLowerCase();
      return label.startsWith(needle)
          ? 0
          : label.contains(needle)
              ? 1
              : 2;
    }

    setState(() {
      _needle = needle;
      _found = needle.isEmpty
          ? const []
          : ([
              for (final MapEntry(:key, :value) in _groups.effects.entries)
                for (final effect in value)
                  if (effectMatches(
                      effect, _groups.headings[key] ?? key, needle))
                    effect,
            ]..sort((a, b) {
              final by = rank(a).compareTo(rank(b));
              return by != 0 ? by : byEffectLabel(a, b);
            }));
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) {
        FloatSurface.litRow(context)?.value = _found.firstOrNull?.name;
      }
    });
  }

  void _add(String name) {
    widget.close();
    widget.onAdd(name);
  }

  void _submit(String _) {
    final lit = FloatSurface.litRow(context)?.value;
    if (_found.any((effect) => effect.name == lit)) _add(lit! as String);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 2, 4, 6),
          child: HouseTextField(
            key: const ValueKey('fx-add-search'),
            controller: _query,
            autofocus: true,
            hint: l10n.search,
            onSubmitted: _submit,
            onCancelled: widget.close,
          ),
        ),
        if (_needle.isEmpty)
          ..._addEffectRows(widget.close, widget.onAdd, _groups)
        else if (_found.isEmpty)
          Padding(
            padding: const EdgeInsets.fromLTRB(
                menuRowInset, 2, menuRowInset, 6),
            child: Text(l10n.noMatches,
                style: t.small.copyWith(color: t.textMuted)),
          )
        else
          ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 320),
            child: SingleChildScrollView(
              primary: false,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final effect in _found)
                    MenuRow(
                      key: ValueKey<String>('fx-found-${effect.name}'),
                      hoverId: effect.name,
                      onPressed: () => _add(effect.name),
                      child: Text(engineLabel(effect.label)),
                    ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

typedef _EffectGroups = ({
  Map<String, List<BridgeEffectInfo>> effects,
  Map<String, String> headings,
});

_EffectGroups _groupEffects(List<BridgeEffectInfo> catalogue, String? category,
    bool Function(String)? accepts) {
  // Grouped in schema order, so the headings come out in the order the engine
  // declares. Within a heading the effects are sorted by name below.
  final grouped = <String, List<BridgeEffectInfo>>{};
  final headings = <String, String>{};
  for (final e in catalogue) {
    if (category != null && e.category != category) continue;
    if (accepts != null && !accepts(e.name)) continue;
    grouped.putIfAbsent(e.category, () => []).add(e);
    // A plugin group can arrive unheaded — audio plugins always do, an OFX
    // one that declared no grouping can — and a submenu with a blank name is
    // a door nobody can find, so the panel words it the way the browser does
    // (AP5). A named label always wins: a built-in audio effect brings the
    // engine's own Audio heading, and the plugins share it.
    if (e.categoryLabel.isNotEmpty) {
      headings[e.category] = effectHeading(e);
    } else {
      headings.putIfAbsent(e.category, () => effectHeading(e));
    }
  }
  for (final effects in grouped.values) {
    effects.sort(byEffectLabel);
  }
  return (effects: grouped, headings: headings);
}

List<Widget> _addEffectRows(VoidCallback close, ValueChanged<String> onAdd,
        _EffectGroups groups) =>
    [
      for (final entry in groups.effects.entries)
        SubmenuRow(
          key: ValueKey<String>('fx-category-${entry.key}'),
          closeParent: close,
          submenu: (dismiss) => FloatSurface(
            width: 200,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final effect in entry.value)
                  MenuRow(
                    onPressed: () {
                      dismiss();
                      onAdd(effect.name);
                    },
                    child: Text(engineLabel(effect.label)),
                  ),
              ],
            ),
          ),
          child: Text(groups.headings[entry.key] ?? entry.key),
        ),
    ];

/// One effect: its heading row and a row per declared parameter.
///
/// Drawn entirely from the read model — no bridge calls in build. The
/// heading-row ops need a live instance handle, which is fetched fresh at click
/// time (the model's data is not a handle, deliberately: frb consumes handles
/// passed by value).
class _EffectSection extends StatelessWidget {
  final BridgeEffectInstanceInfo info;

  /// The bound graph's name, for a Node graph effect: the heading wears it in
  /// place of the effect's label. Null for every other effect, and for one
  /// whose comp has gone. Resolved by the panel, so this card asks nothing.
  final String? graphName;
  final bool open;
  final VoidCallback onToggle;

  final ValueChanged<bool>? onFoldAll;

  /// Picked out of the stack, and the click that picks it. The same
  /// selection the Timeline's fold-out shows, so an effect chosen in one place
  /// is lit in the other — and Copy takes it from either.
  ///
  /// The heading follows the selection itself ([FxPick]), so a pick recolours
  /// it without this card being rebuilt. Null on the cards that take no part
  /// in the selection: a layer style, a group's header effect.
  final SectionPick? pick;
  final VoidCallback onSelect;

  /// Which of this layer's parameters a driver is wired to, by
  /// `effectId/paramId`. Read once by the panel and passed down, so a
  /// card costs no question of its own.
  final Map<String, DrivenParam>
      driven;

  /// The layer's Points inputs, by `effectId/portId`, with each port's label
  /// and what it is wired from. Read once by the panel beside [driven].
  final Map<String, ({String label, BridgeOutputRef? from})> points;

  /// The drag in flight's staged value for (effect, param), or null — overlaid
  /// on the model's value so the number under the pointer is the staged one.
  final BridgeEffectValue? Function(UuidValue effect, String param) stagedValue;

  /// This card is a **layer style** rather than a stack entry
  /// (docs/impl/layer-styles.md §6).
  ///
  /// One bit, and everything the card draws is unchanged by it: a style is an
  /// `EffectInstance`, so the heading, the enable tick, Reset, the removal
  /// cross and every parameter row are the same widgets doing the same thing.
  /// What it changes is which of the layer's two lists a command reads
  /// ([_instances]) and which three commands are absent — reorder, copy and
  /// paste, none of which nine fixed slots in a pinned order can perform.
  final bool style;

  /// This card is a placed graph's **Inputs** (docs/impl/node-graph-comp.md
  /// §5.3). The layer carries exactly one and the graph reads it whatever its
  /// switch says, so the card is its rows, Reset and nothing else.
  final bool inputs;

  final bool driver;
  final Widget? level;
  final List<Widget> lead;

  final bool drawsRows;

  /// This card is one of a Model layer's materials, which also sets [style]:
  /// fixed in place and taking no part in the selection.
  final bool material;

  /// This card sits on a **group header's** stack
  /// (docs/impl/group-effects.md §6) — the styles bit's pattern, grown its
  /// third arm. Every command still goes through [layer] (the group's first
  /// member): the engine's shared instance lookup routes a group instance to
  /// `SetGroupEffects`, so the card's remove, bypass, reorder, reset and
  /// every parameter row are the same widgets doing the same thing.
  final UuidValue? group;

  /// This card sits on a **clip's** own stack: the group bit's pattern, grown
  /// its fourth arm. Every command goes through [layer], the clip's layer,
  /// and the engine routes the instance to the clip that holds it.
  final UuidValue? clip;
  final LayerReference layer;

  /// For a Clone deformer, why its Vector mode cannot be picked here, or null
  /// where it can ([cloneVectorReason]). Read by the panel, which holds the
  /// stack.
  final ({String tip, String why})? vectorReason;

  final Set<String> hideRows;
  final Map<String, BridgeEffectValue> cameraRows;

  final BridgeEffectInstanceInfo? system;
  final Widget? systemList;

  final List<BridgeLayerEntry> allLayers;
  final CompositionReference comp;
  final int playheadFrame;
  final ValueChanged<int> onSeek;

  final VoidCallback onStackChanged;

  final bool renaming;
  final ValueChanged<String>? onRenamed;
  final VoidCallback? onRenameCancelled;

  /// Open that editor — the heading menu's Rename. `Enter` on the selected
  /// effect already did this from the keyboard (`effect.rename`); this is the
  /// mouse's way in, and it is the same way in a project item has (the same
  /// pairing, and the reason renaming came off the second click).
  final VoidCallback? onStartRename;

  /// Write a parameter — a typed value, or the release of a drag. One op.
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onWrite;

  /// A drag tick: preview it, do not commit it.
  final void Function(UuidValue effect, String param, BridgeEffectValue value)
      onLive;
  final VoidCallback? onCancelLive;

  /// Several parameters of one effect in one op — what a chained pair's
  /// proportional write commits through, so it costs one undo step.
  final void Function(UuidValue effect, Map<String, BridgeEffectValue> values)?
      onWritePair;

  final void Function(UuidValue effect, String stem)? onTogglePair;
  final void Function(UuidValue effect, String first)? onSwapColours;

  /// Whether a parameter group's twirl is open, and toggling it. Held by the
  /// panel rather than here because this card is rebuilt from the read model on
  /// every change, and a fold that reset itself each time would be unusable.
  /// The schema's `collapsed` is the default until the owner touches it.
  final bool Function(String path, bool collapsedByDefault) isGroupOpen;
  final void Function(String path, bool collapsedByDefault) onToggleGroup;

  final void Function(UuidValue effect, String param) onAction;
  final int pressed;

  final VoidCallback? onOpenShaderGraph;

  final VoidCallback? onOpenInterface;

  final VoidCallback? onDesign;

  final bool trackCorrected;

  /// Settings → "Use theme colours in effect graphs" (owner, desk test). Off
  /// by default, when a channel curve draws in its own R, G or B; on, the
  /// whole graph takes the theme. Read once by the panel and passed down, so a
  /// card asks nothing of its own in a rebuild.
  final bool themedGraphs;

  final double curvePlotSize;
  final ValueChanged<double>? onCurvePlotSize;

  /// The panel's row filter, lowercase: only the rows whose names hold it are
  /// drawn, and a group with none is left out. Empty draws every row.
  final String filter;

  const _EffectSection({
    super.key,
    required this.info,
    this.graphName,
    this.filter = '',
    required this.open,
    this.drawsRows = true,
    required this.onToggle,
    this.onFoldAll,
    this.pick,
    required this.onSelect,
    this.driven = const {},
    this.points = const {},
    this.cameraRows = const {},
    required this.stagedValue,
    this.style = false,
    this.inputs = false,
    this.material = false,
    this.driver = false,
    this.level,
    this.lead = const [],
    this.group,
    this.clip,
    this.hideRows = const {},
    this.system,
    this.systemList,
    required this.layer,
    required this.allLayers,
    this.vectorReason,
    required this.comp,
    required this.playheadFrame,
    required this.onSeek,
    required this.onStackChanged,
    required this.onWrite,
    required this.onLive,
    this.onCancelLive,
    this.onWritePair,
    this.onTogglePair,
    this.onSwapColours,
    this.renaming = false,
    this.onRenamed,
    this.onRenameCancelled,
    this.onStartRename,
    required this.isGroupOpen,
    required this.onToggleGroup,
    required this.onAction,
    required this.pressed,
    this.onOpenShaderGraph,
    this.onOpenInterface,
    this.onDesign,
    this.trackCorrected = false,
    this.themedGraphs = false,
    this.curvePlotSize = curvePlotSizeDefault,
    this.onCurvePlotSize,
  });

  _EffectSection _as(BridgeEffectInstanceInfo other) => _EffectSection(
        info: other,
        graphName: graphName,
        filter: filter,
        open: open,
        drawsRows: drawsRows,
        onToggle: onToggle,
        onSelect: onSelect,
        driven: driven,
        points: points,
        stagedValue: stagedValue,
        layer: layer,
        allLayers: allLayers,
        comp: comp,
        playheadFrame: playheadFrame,
        onSeek: onSeek,
        onStackChanged: onStackChanged,
        onWrite: onWrite,
        onLive: onLive,
        onWritePair: onWritePair,
        isGroupOpen: isGroupOpen,
        onToggleGroup: onToggleGroup,
        onAction: onAction,
        pressed: pressed,
        trackCorrected: trackCorrected,
        themedGraphs: themedGraphs,
        curvePlotSize: curvePlotSize,
        onCurvePlotSize: onCurvePlotSize,
      );

  List<Widget> _systemRows(ShareRows? named, String base, UuidValue id,
      Map<String, BridgeEffectValue> values) {
    final groups = cachedListParameterGroups(info.name);
    final top = {
      for (final g in groups.takeWhile((g) => g.label.isEmpty)) ...g.params,
    };
    final every = {for (final p in _rows) p.id};
    final scene = {...particulateShared, ...particulateAir}..removeAll(top);
    final sys = system ?? info;
    final own = {for (final v in sys.values) v.id: v.value};
    final head = sys.id == info.id;
    final inAir = head || own['atmosphere_shared'] == const BridgeEffectValue.bool(true);
    final owner = layer.internallayerId.toString();
    return [
      ..._paramRows(named, base, id, values, hide: every.difference(top)),
      systemList!,
      ..._as(sys)._paramRows(
          named, named == null ? '' : effectPath(owner, '${sys.id}'), sys.id, own,
          hide: {
            ...top,
            ...particulateShared,
            if (inAir) ...particulateAir,
            if (head) 'atmosphere_shared',
          }),
      ..._paramRows(named, base, id, values, hide: every.difference(scene)),
    ];
  }

  EffectCommands get _commands => EffectCommands(
        info: info,
        layer: layer,
        comp: comp,
        onStackChanged: onStackChanged,
        style: style,
        inputs: inputs,
        material: material,
        driver: driver,
        group: group,
        clip: clip,
      );

  List<BridgeEffectInstance> _instances() => _commands.instances();

  List<BridgeParamInfo> get _rows => _commands.rows;

  /// What the Compositing fold holds: the Mix and Matte rows nearly every
  /// effect ends with, and the Blend, Invert and Channel that go with them,
  /// each a row of its own ([compositingRowsOf]).
  List<BridgeParamInfo> get _compositingRows {
    final hidden = info.hiddenRows.toSet();
    return compositingRowsOf([
      for (final p in _rows)
        if (!hidden.contains(p.id)) p,
    ], {
      for (final g in cachedListParameterGroups(info.name)) ...g.params,
    });
  }

  String get _compositingPath => 'fx-compositing-${info.id}';

  bool _onModelLayer(BuildContext context) =>
      Provider.of<LumitUiState>(context, listen: false)
          .model
          .byId(layer.internallayerId)
          ?.info
          .kind ==
      BridgeLayerKind.model;

  void _resetMaterialRow(String param) {
    for (final instance in _instances()) {
      if (instance.id() != info.id) continue;
      try {
        layer.resetMaterialRow(material: instance, param: param);
      } catch (_) {
      }
    }
    onStackChanged();
  }

  /// Chain or unchain a vector pair.
  ///
  /// Staged onto a fresh handle and committed with the stack, exactly as a
  /// rename is: one `SetLayerEffects`, one undo step, the shape every effect
  /// edit has. The **proportional drag itself never comes here** — that is
  /// arithmetic the row does while a gesture is live, and the document's
  /// business is only which pairs are tied together.
  void _togglePairLink(String stem) {
    if (onTogglePair case final staged?) return staged(info.id, stem);
    final stack = _instances();
    for (final instance in stack) {
      if (instance.id() != info.id) continue;
      // The engine answers whether anything moved, so a toggle that would
      // undo to itself commits nothing.
      if (!instance.setPairLinked(
          stem: stem, linked: !info.linkedPairs.contains(stem))) {
        return;
      }
      try {
        _commands.commit(layer, stack);
      } catch (_) {
        // The stack changed under us; re-reading is the recovery.
      }
      break;
    }
    onStackChanged();
  }

  void _swapColours(String first) {
    if (onSwapColours case final staged?) return staged(info.id, first);
    final stack = _instances();
    for (final instance in stack) {
      if (instance.id() != info.id) continue;
      try {
        instance.swapColours(id: first);
        _commands.commit(layer, stack);
      } catch (_) {
      }
      break;
    }
    onStackChanged();
  }

  @override
  Widget build(BuildContext context) {
    final id = info.id;
    final values = {
      for (final v in info.values) v.id: v.value,
      ...cameraTaken(info, cameraRows),
    };
    // What this effect and its rows are called in a shared project: the path
    // the Timeline gives them, so a row taken in hand in either panel is
    // marked in both. Null while the project is not shared.
    final share = ShareRows.maybeOf(context);
    final named = share != null && share.active ? share : null;
    final owner = layer.internallayerId.toString();
    final base = named == null
        ? ''
        : _rowPathBase(id) ?? effectPath(owner, '$id');

    // The effect's own display, read at `at` — the Levels histogram traces the
    // frame under the playhead, so this one *is* rebuilt on a scrub, alone.
    // Whether there is a display at all is a question about the effect's name,
    // never about the frame, so the `if` below may ask it at any frame.
    Widget? displayAt(int at) => customEffectDisplay(
          info.name,
          effectId: id,
          clip: clip,
          values: {
            for (final p in info.values) p.id: stagedValue(id, p.id) ?? p.value,
          },
          comp: comp,
          layer: layer,
          playheadFrame: at,
          onWrite: onWrite,
          onLive: onLive,
          onChanged: onStackChanged,
          pressed: pressed,
          trackCorrected: trackCorrected,
          themedGraphs: themedGraphs,
        );

    final section = FxSection(
      title: (material && info.customName != null
              ? engineLabel(info.customName!)
              : info.customName) ??
          graphName ??
          effectLabelOf(info.name),
      open: open,
      onToggle: onToggle,
      pick: pick,
      theirs: named == null ? const [] : named.under(base),
      onSelect: onSelect,
      renaming: renaming,
      onRenamed: onRenamed,
      onRenameCancelled: onRenameCancelled,
      twirlKey: ValueKey<String>('fx-twirl-$id'),
      // Bypassed draws as a dashed outline round the heading (docs/15 §5), not
      // as a faded stack: the values stay readable while the effect is off.
      enabled: info.enabled,
      summaryKeys: [
        for (final v in info.values)
          if (v.value
              case BridgeEffectValue_Float(
                    field0: BridgeScalar_Keyframed(:final field0)) ||
                  BridgeEffectValue_Seed(
                    field0: BridgeScalar_Keyframed(:final field0)))
            ...field0
          else if (v.value case BridgeEffectValue_Colour(:final field0))
            for (final channel in [field0.r, field0.g, field0.b, field0.a])
              if (channel case BridgeScalar_Keyframed(:final field0)) ...field0,
      ],
      // **A target you can hit** (owner, desk test). The checkbox's own 14px
      // box is what a settings page wants; here it is the control reached
      // for most, and it was being missed. The whole stopwatch column, for
      // the whole height of the heading, switches the effect, and the mark
      // inside is drawn a step larger so it holds its own beside the
      // heading's capitals (see `fxEnableHitWidth`), and a drag off it sets
      // every switch it crosses to what this one just became (item 6.2).
      // No tooltip, as on the node box: the tick is the state, and the menu
      // names it Bypass.
      leading: inputs
          ? null
          : fxEnableSwitch(
              id: '$id',
              on: info.enabled,
              onChanged: (on) => _commands.setEnabled(context, on),
            ),
      actions: [
        if (_commands.canOpenNativeEditor)
          fxTextAction(
            context,
            label: l10n.audioPluginEditor,
            tip: l10n.audioPluginWindow,
            keyName: 'fx-native-editor-$id',
            onPressed: () => _commands.openNativeEditor(context),
          ),
        if (onDesign case final open?)
          fxTextAction(
            context,
            label: l10n.particleDesign,
            tip: l10n.particleDesignerTitle,
            keyName: 'fx-design-$id',
            onPressed: open,
          ),
        if (onOpenInterface case final open?)
          fxTextAction(
            context,
            label: l10n.lfxInterface,
            tip: l10n.tipLfxInterface,
            keyName: 'fx-interface-$id',
            onPressed: () {
              onSelect();
              open();
            },
          ),
      ],
      // What this effect cost in the last measured frame, the same number
      // its row in the Timeline shows, from the same measurement (docs/13
      // §7.1). Blank unless the Timeline's render-time column is measuring,
      // so this panel neither turns the cost on nor shows a stale figure.
      status: inputs
          ? null
          : driver
              ? level
              : TimingsCell(effectId: '$id'),
      hoverActions: [
        if (material || !_commands.atDefault)
          _headingButton(
            context,
            mark: LumitIcons.reset,
            tip: l10n.tipResetParameters,
            key: 'fx-reset-$id',
            onPressed: () => _commands.reset(context),
          ),
        if (!inputs && !material)
          _headingButton(
            context,
            mark: LumitIcons.close,
            tip: l10n.tipRemove,
            key: 'fx-remove-$id',
            onPressed: () {
              final settle = keepFocusNear(context);
              _commands.remove(context);
              settle();
            },
          ),
      ],
      // Drag the heading to move the effect (docs/07 §6): the gesture the rest
      // of the application already uses to reorder a list, and the one the
      // owner asked for.
      // A style is not draggable: its place in the list is Photoshop's, not
      // the user's (docs/impl/layer-styles.md §2).
      dragKey: style || inputs || driver ? null : '$id',
      onDropped: (from, after) {
        fxMoveEffect(layer, _instances(), from, '$id', after);
        onStackChanged();
      },
      onContextMenu: (at) => _commands.showMenu(
        context,
        at,
        onStartRename: onStartRename,
        onFoldAll: onFoldAll,
        compositing: inputs || _compositingRows.isEmpty
            ? null
            : (
                open: isGroupOpen(_compositingPath, true),
                toggle: () => onToggleGroup(_compositingPath, true),
              ),
      ),
      rows: [
        // Above everything, because it is the reason the rows beneath it are
        // not doing anything (docs/12 §1, §2.3). An effect that is behaving
        // draws none of this.
        if (effectBadgeRow(context,
                id: '$id',
                reason: info.badgeReason ??
                    (vectorReason != null &&
                            info.values.any((v) =>
                                v.id == 'mode' &&
                                v.value == const BridgeEffectValue.choice(1))
                        ? 'clone_vector_reads_picture'
                        : null),
                detail: info.badgeDetail ?? vectorReason?.why)
            case final badge?)
          badge,
        ...lead,
        if (displayAt(playheadFrame) != null)
          AtPlayhead(builder: (context, at) => displayAt(at)!),
        if (onOpenShaderGraph case final open?)
          fxTwoColumnRow(
            context: context,
            name: const SizedBox.shrink(),
            keyframeControls: null,
            control: HouseButton(
              key: ValueKey<String>('fx-open-graph-$id'),
              small: true,
              onPressed: open,
              child: Text(engineLabel('Open graph'),
                  style: ThemeScope.of(context).theme.body),
            ),
          ),
        // A Points input takes a wire rather than a value, so it has no
        // parameter row of its own.
        for (final input in points.entries)
          if (input.key.startsWith('$id/'))
            _pointsRow(context, input.key.substring('$id/'.length),
                input.value.label, input.value.from),
        if (drawsRows)
          ...(systemList == null
              ? _paramRows(named, base, id, values,
                  onEditTexture: material && _onModelLayer(context)
                      ? () => _commands.editTexture(context)
                      : null,
                  onChooseTexture: material && _onModelLayer(context)
                      ? () => _commands.chooseTexture(context)
                      : null)
              : _systemRows(named, base, id, values)),
      ],
    );
    if (style || inputs || material || driver || group != null) return section;
    final target = (layer: layer, clip: clip);
    return FxDropZone<Object>(
      accepts: (data) => graphEffectDrop(data) && target.acceptsGraph(context.read<LumitUiState>()),
      onDropped: (data, after) async {
        final stack = _instances();
        final index = stack.indexWhere((fx) => fx.id() == id);
        if (index < 0) return;
        final slot = after ? index + 1 : index;
        final ui = context.read<LumitUiState>();
        if (await applyGraphDrop(context.read<LumitState>(), ui, target, data,
            before: slot < stack.length ? stack[slot].id() : null) && context.mounted) {
          onStackChanged();
        }
      },
      child: section,
    );
  }

  /// A Points input's row: what it is wired to, picked from the effects above
  /// this one that hand points out.
  ///
  /// The list is read when the menu opens, as the layer picker's is. Which
  /// effects sit above is a position, and a card can outlive one.
  Widget _pointsRow(BuildContext context, String port, String label,
      BridgeOutputRef? from) {
    final t = ThemeScope.of(context).theme;
    final layer = clip == null ? this.layer : this.layer.forGraph(clip);
    final node = BridgeNodeRef.effect(info.id);
    final to = BridgeInputRef.param(node: node, port: port);
    return fxTwoColumnRow(
      context: context,
      name: Text(t.propertyCase(engineLabel(label)),
          style: t.body, overflow: TextOverflow.ellipsis),
      control: SizedBox(
        width: choiceCellWidth,
        child: BareLazyDropdown<BridgeOutputRef?>(
          key: ValueKey<String>('fx-points-${info.id}-$port'),
          // Ticked by the wire itself: two effects can share a name.
          value: from,
          // A wire from a driver in the graph is named here too, though the
          // list only offers the stack.
          label: driven['${info.id}/$port']?.driver ?? l10n.none,
          options: () => [
            (null, l10n.none),
            for (final n
                in layer.getGraph().nodes.takeWhile((n) => n.node != node))
              if (n.node case BridgeNodeRef_Effect(:final field0))
                for (final o in n.outputs)
                  if (o.portType == BridgePortType.points)
                    (
                      BridgeOutputRef.effectData(effect: field0, port: o.id),
                      n.customName ?? engineLabel(n.label)
                    ),
          ],
          onChanged: (from) {
            // The wiring is read, changed and written back whole, so the pick
            // is one undo step.
            try {
              final w = layer.getGraph().wiring;
              layer.setGraph(
                drivers: layer.getGraphDrivers(),
                wiring: BridgeGraphWiring(
                  edges: [
                    for (final e in w.edges)
                      if (e.to != to) e,
                    if (from != null) BridgeGraphEdge(from: from, to: to),
                  ],
                  layout: w.layout,
                  exposed: w.exposed,
                  groups: w.groups,
                  outUnwired: w.outUnwired,
                ),
              );
            } catch (_) {
              // The graph changed under us, or the edit was refused. Reading
              // it again is the recovery.
            }
            onStackChanged();
          },
        ),
      ),
    );
  }

  VoidCallback? _resetRows(UuidValue id, List<BridgeParamInfo> rows) {
    final held = {for (final v in info.values) v.id: v.value};
    final values = <String, BridgeEffectValue>{
      for (final p in rows)
        if (defaultEffectValue(p.kind) case final fallback?)
          if (!isDefaultEffectValue(held[p.id], fallback,
              owner: layer.internallayerId))
            p.id: fallback,
    };
    final write = onWritePair;
    if (values.isEmpty || write == null) return null;
    return () {
      for (final v in layer.seededDefaults(effect: id)) {
        if (values.containsKey(v.id)) values[v.id] = v.value;
      }
      write(id, values);
    };
  }

  String? _rowPathBase(UuidValue id) {
    final owner = layer.internallayerId.toString();
    return driver
        ? driverPath(layer.graphTarget.path, '$id')
        : inputs
        ? inputsPath(owner)
        : material
            ? modelMaterialPath(owner, '$id')
            : style
                ? stylePath(owner, '$id')
                : group != null
                    ? effectPath(groupFoldPrefix(group!), '$id')
                    : clip != null
                        ? effectPath(clipFoldPrefix(clip!), '$id')
                        : null;
  }

  /// The parameter rows, folded through the schema's groups (docs/08 §1.2)
  /// and the `_x`/`_y` point-pair convention (docs/07 §6.1):
  ///
  /// - a labelled group renders as a sub-twirl at its first member's
  ///   position, its members inside;
  /// - an empty-label group renders its members in place, headerless — the
  ///   conditional-run shape;
  /// - a group with `visible_when` is skipped entirely (members included)
  ///   while the named sibling Choice holds a different value;
  /// - two adjacent Float params `foo_x`, `foo_y` fold into one point row
  ///   (with the position dropper for the declared %-of-frame pairs).
  List<Widget> _paramRows(ShareRows? named, String base, UuidValue id,
      Map<String, BridgeEffectValue> values,
      {Set<String> hide = const {}, VoidCallback? onEditTexture,
      VoidCallback? onChooseTexture}) {
    Widget marked(String param, String? other, Widget row) => named == null
        ? row
        : named.row('$base/$param', row,
            also: other == null ? null : '$base/$other');

    // A plugin hides and shows its own rows, and the instance says which
    // are hidden right now. A group with nothing left to show is not drawn.
    final hidden = {...info.hiddenRows, ...hideRows, ...hide};
    final hiding =
        info.hideDisabledRows && filter.isEmpty && !showAllEffectRows;
    if (hiding) {
      final off = disabledParams(info.name, {
        for (final p in _rows)
          if ((stagedValue(id, p.id) ?? values[p.id]) case final v?) p.id: v,
      });
      hidden.addAll([
        for (final p in _rows)
          if (off.contains(p.id) && p.kind is! BridgeParamKind_Action) p.id,
      ]);
    }
    final params = [
      for (final p in _rows)
        if (!hidden.contains(p.id) &&
            (p.id != 'colour_mixing' ||
                showColourMixingRows ||
                values[p.id] is! BridgeEffectValue_Choice ||
                (values[p.id] as BridgeEffectValue_Choice).field0 != 0) &&
            (filter.isEmpty ||
                engineLabel(p.label).toLowerCase().contains(filter)))
          p,
    ];
    final groups = cachedListParameterGroups(info.name);
    final byFirstMember = <String, List<BridgeParamGroup>>{};
    final memberOf = <String, BridgeParamGroup>{};
    for (final g in groups) {
      final members = [
        for (final m in g.params)
          if (!hidden.contains(m)) m,
      ];
      if (members.isNotEmpty) (byFirstMember[members.first] ??= []).add(g);
      for (final m in members) {
        memberOf[m] = g;
      }
    }
    bool groupVisible(BridgeParamGroup g) => paramGroupVisible(g, values);
    bool shownIn(String id) =>
        groups.any((g) => g.params.contains(id) && groupVisible(g));

    // Which rows another parameter has taken over (`EnabledWhen`).
    // Judged on what the panel is SHOWING, staged drag included, so ticking a
    // checkbox greys its dependent row on the spot rather than after the commit
    // round-trips.
    final shown = {
      for (final p in _rows)
        if ((stagedValue(id, p.id) ?? values[p.id]) case final v?) p.id: v,
    };
    final disabled = {
      ...disabledParams(info.name, shown),
      ...info.disabledRows,
      ...cameraTaken(info, cameraRows).keys,
    };
    final whyDisabled = disabledReasons(info.name, shown);

    // A Layer picker carries its Channel and Invert beside it, and no rider
    // gets a row of its own. The Mix and the Matte carry nothing: their rows
    // are in the Compositing fold. [paramRidersFor] holds the rule, so the box
    // on the node graph canvas folds by the same one.
    List<BridgeParamInfo> ridersFor(BridgeParamInfo p) =>
        paramRidersFor(params, p);

    final compositing = [
      for (final p in _compositingRows)
        if (!hide.contains(p.id)) p,
    ];

    final folded = <String>{
      for (final p in params)
        for (final r in ridersFor(p)) r.id,
      for (final p in compositing) p.id,
    };

    // What a control of the composition's graphics template can name here:
    // a row of the layer's own stack or styles, and on a copy's card the
    // control of the template placed there. Nothing on any other card.
    final owner = layer.internallayerId;
    final onStack = !material && !driver && group == null && clip == null;
    final copy = !inputs
        ? null
        : allLayers
            .where((e) => e.layer.internallayerId == owner)
            .firstOrNull
            ?.info
            .copy;

    VoidCallback? swapFor(
        BridgeParamInfo param, BridgeParamInfo? next) {
      if (next == null ||
          folded.contains(next.id) ||
          driven['$id/${param.id}'] != null ||
          driven['$id/${next.id}'] != null ||
          !cachedListColourPairs(info.name)
              .any((p) => p.first == param.id && p.second == next.id)) {
        return null;
      }
      return () => _swapColours(param.id);
    }

    Widget rowFor(BridgeParamInfo param) {
      return marked(
          param.id,
          null,
          EffectParamRowFrb(
        key: ValueKey<String>('fx-row-$id-${param.id}'),
        controlRow: effectControlRow(owner, id, param,
            inputs: inputs, copy: copy, elsewhere: !onStack),
        effectId: id,
        param: param,
        value: stagedValue(id, param.id) ?? values[param.id],
        comp: comp,
        ownerLayerId: layer.internallayerId,
        ownerLayers: allLayers,
        playheadFrame: playheadFrame,
        onSeek: onSeek,
        onWrite: onWrite,
        onLive: onLive,
        onCancelLive: onCancelLive,
        onWritePair: onWritePair,
        pairSource: info,
        twoColumn: true,
        enabled: !disabled.contains(param.id),
        disabledReason: whyDisabled[param.id],
        optionNote: (i) => optionNoteOf(info.name, param.id, i),
        optionReason: info.name == 'clone_deformer' && param.id == 'mode'
            ? (i) => i == 1 ? vectorReason?.tip : null
            : null,
        offBecause: waitsForSimulate(info.name, param.id, shown)
            ? l10n.fxNeedsSimulate
            : null,
        // The effect's other values, for a control whose behaviour
        // depends on a sibling (the depth-of-field dropper reads the
        // effect's own `depth` layer).
        siblings: values,
        riders: [
          for (final r in ridersFor(param))
            (r, stagedValue(id, r.id) ?? values[r.id]),
        ],
        onAction: onAction,
        driven: driven['$id/${param.id}'],
        onReset: material ? () => _resetMaterialRow(param.id) : null,
        onEditTexture:
            param.id == 'base_colour_layer' ? onEditTexture : null,
        onChooseTexture:
            param.id == 'base_colour_layer' ? onChooseTexture : null,
        rowPath: base.isEmpty ? _rowPathBase(id) == null ? null : '${_rowPathBase(id)}/${param.id}' : '$base/${param.id}',
      ));
    }

    // **The curve fold** (docs/08 §3.30). A run of neighbouring Curve
    // parameters is one editor with a tab each, not one plot per row: five
    // stacked squares would be five times the height and would still make the
    // user compare shapes across them. The same folding the `_x`/`_y` point
    // pair takes, over as many parameters as declare a curve in a row.
    // Greyed like a row when a switch has taken every curve in it out of
    // play, as Vary points' colour ramp is until it is switched on.
    Widget curveEditor(List<BridgeParamInfo> run) => dimmedIf(
        run.every((p) => disabled.contains(p.id)),
        CurveChannelEditor(
          key: ValueKey<String>('fx-curves-$id-${run.first.id}'),
          keyPrefix: 'fx-curves-$id',
          labels: [for (final p in run) engineLabel(p.label)],
          channelColours: themedGraphs
              ? null
              : [for (final p in run) curveChannelColour(p.id)],
          curves: [
            for (final p in run)
              switch (stagedValue(id, p.id) ?? values[p.id]) {
                BridgeEffectValue_Curve(:final field0) => curvePointsOf(field0),
                _ => curveIdentity,
              },
          ],
          resetTip: l10n.tipResetCurve,
          rests: [
            for (final p in run)
              if (p.kind case BridgeParamKind_Curve(:final default_))
                curvePointsOf(default_)
              else
                curveIdentity,
          ],
          plotSize: curvePlotSize,
          onPlotSize: onCurvePlotSize,
          onLive: (c, points) => onLive(id, run[c].id, curveValue(points)),
          onCommit: (c, points) => onWrite(id, run[c].id, curveValue(points)),
        ));

    // Fold a run of params into rows, pairing x/y neighbours and gathering
    // curve runs. Both folds live here rather than only in the outer walk,
    // because a schema is free to put them inside a **group** — Particulate's
    // two over-life curves sit under the Particle kicker, and before this they
    // came out as two stacked plots, which is the shape the curve fold
    // exists to prevent.
    List<Widget> foldRows(List<BridgeParamInfo> run, {bool lined = true}) {
      final out = <Widget>[];
      var i = 0;
      while (i < run.length) {
        final param = run[i];
        if (param.kind is BridgeParamKind_Curve) {
          final curves = <BridgeParamInfo>[];
          while (i < run.length && run[i].kind is BridgeParamKind_Curve) {
            curves.add(run[i]);
            i += 1;
          }
          out.add(curveEditor(curves));
          continue;
        }
        if (folded.contains(param.id)) {
          i += 1;
          continue;
        }
        final next = i + 1 < run.length ? run[i + 1] : null;
        final isPair = next != null &&
            param.id.endsWith('_x') &&
            next.id == '${param.id.substring(0, param.id.length - 2)}_y' &&
            param.kind is BridgeParamKind_Float &&
            next.kind is BridgeParamKind_Float &&
            !drivenByExpression(stagedValue(id, param.id) ?? values[param.id]) &&
            !drivenByExpression(stagedValue(id, next.id) ?? values[next.id]);
        if (isPair) {
          final stem = pairStemOf(info.name, param.id);
          out.add(marked(
              param.id,
              next.id,
              EffectPointRowFrb(
            rowPath: base.isEmpty ? _rowPathBase(id) == null ? null : '${_rowPathBase(id)}/${param.id}' : '$base/${param.id}',
            key: ValueKey<String>('fx-row-$id-${param.id}-pair'),
            controlRow: !onStack
                ? null
                : inputs
                    ? copyControlRow(owner, copy, param.id)
                    : pointControlRow(owner, id, param, next,
                        engineLabel(pointStem(param.label))),
            ownerLayerId: layer.internallayerId,
            isPoint: pairIsPoint(info.name, param.id),
            effectId: id,
            xParam: param,
            yParam: next,
            xValue: stagedValue(id, param.id) ?? values[param.id],
            yValue: stagedValue(id, next.id) ?? values[next.id],
            comp: comp,
            playheadFrame: playheadFrame,
            onSeek: onSeek,
            onWrite: onWrite,
            onLive: onLive,
            onWritePair: onWritePair,
            twoColumn: true,
            // A point is one row over two parameters, so it goes quiet only
            // when both halves have been taken over — which is how the schema
            // declares them.
            enabled:
                !disabled.contains(param.id) || !disabled.contains(next.id),
            // The chain. The stem is the schema's key for the pair,
            // and which pairs are tied is on the instance, so both come out of
            // data the card already holds — no call rides this rebuild.
            linked: stem != null && info.linkedPairs.contains(stem),
            onToggleLink: stem == null ? null : () => _togglePairLink(stem),
            canSetExpression: true,
          )));
          i += 2;
        } else if (swapFor(param, next) case final swap?) {
          out.add(_SwapPair(
            first: rowFor(param),
            second: rowFor(next!),
            swapKey: 'fx-swap-${param.id}',
            swap: swap,
            lined: lined,
          ));
          i += 2;
        } else {
          out.add(rowFor(param));
          i += 1;
        }
      }
      return out;
    }

    final rows = <Widget>[];
    // The folds that start shut go after the loose rows, shut or open, so what
    // follows one never reads as what's inside it and its twirl stays put.
    final tucked = <Widget>[];
    var i = 0;
    while (i < params.length) {
      final param = params[i];

      if (param.kind is BridgeParamKind_Curve &&
          !byFirstMember.containsKey(param.id)) {
        final run = <BridgeParamInfo>[];
        while (i < params.length && params[i].kind is BridgeParamKind_Curve) {
          run.add(params[i]);
          i += 1;
        }
        rows.add(curveEditor(run));
        continue;
      }

      final starting = byFirstMember[param.id] ?? const [];
      final group =
          starting.where(groupVisible).firstOrNull ?? starting.firstOrNull;
      if (group != null) {
        final open = groupVisible(group);
        final run = <BridgeParamInfo>[];
        while (i < params.length &&
            group.params.contains(params[i].id) &&
            (open || !shownIn(params[i].id))) {
          run.add(params[i]);
          i += 1;
        }
        if (!groupVisible(group)) continue;
        if (group.label.isEmpty) {
          rows.addAll(foldRows(run));
        } else if (hiding &&
            run.length == 1 &&
            run.single.id == group.params.first) {
          final p = run.single;
          (group.collapsed ? tucked : rows).addAll(foldRows([
            BridgeParamInfo(
                id: p.id,
                label: group.label,
                unit: p.unit,
                derived: p.derived,
                kind: p.kind),
          ]));
        } else {
          final path = 'fx-group-$id-${group.label}';
          (group.collapsed ? tucked : rows).add(_ParamGroupSection(
            key: ValueKey<String>(path),
            label: engineLabel(group.label),
            open: filter.isNotEmpty || isGroupOpen(path, group.collapsed),
            onToggle: () => onToggleGroup(path, group.collapsed),
            onReset: _resetRows(id, run),
            rows: foldRows(run, lined: false),
          ));
        }
      } else if (memberOf.containsKey(param.id)) {
        // A group member reached out of order (a schema whose group is not
        // contiguous): render it plainly rather than losing it — unless it is
        // a rider already drawn on its picker's or slider's row.
        if (!folded.contains(param.id) && shownIn(param.id)) {
          rows.add(rowFor(param));
        }
        i += 1;
      } else {
        final flat = <BridgeParamInfo>[param];
        i += 1;
        while (i < params.length &&
            !byFirstMember.containsKey(params[i].id) &&
            !memberOf.containsKey(params[i].id) &&
            flat.length < 2 &&
            (param.id.endsWith('_x') || swapFor(param, params[i]) != null)) {
          flat.add(params[i]);
          i += 1;
        }
        rows.addAll(foldRows(flat));
      }
    }
    rows.addAll(tucked);
    if (compositing.isNotEmpty) {
      final path = _compositingPath;
      final open = isGroupOpen(path, true);
      // Always there, shut or open, as the Timeline and a node box list it:
      // an effect's Mix and Matte are found in the same place in all three.
      // Shut, what is off its default is said beside the heading, so a mix or
      // a matte is never hidden.
      final summary =
          open ? null : _compositingSummary(compositing, ridersFor, shown);
      rows.add(_ParamGroupSection(
          headerKey: ValueKey<String>(path),
          label: l10n.fxFoldCompositing,
          open: open,
          onToggle: () => onToggleGroup(path, true),
          onReset: _resetRows(id, [
            for (final p in compositing) ...[p, ...ridersFor(p)],
          ]),
          summary: summary,
          rows: [for (final p in compositing) rowFor(p)],
      ));
    }
    return rows;
  }

  /// What a shut Compositing fold says about its rows: the mix, the blend and
  /// the matte, each only when it is off its default. `50% · Screen · matte:
  /// Title`, or null when there is nothing to say.
  String? _compositingSummary(
    List<BridgeParamInfo> hosts,
    List<BridgeParamInfo> Function(BridgeParamInfo) ridersFor,
    Map<String, BridgeEffectValue> shown,
  ) {
    final parts = <String>[];
    for (final host in hosts) {
      final value = shown[host.id];
      if (value != defaultEffectValue(host.kind)) {
        switch (value) {
          case BridgeEffectValue_Float(
              field0: BridgeScalar_Static(:final field0)
            ):
            final whole = field0 == field0.roundToDouble();
            parts.add('${field0.toStringAsFixed(whole ? 0 : 1)}'
                '${l10n.unitSymbolPercent}');
          case BridgeEffectValue_Float():
            parts.add(l10n.animated);
          case BridgeEffectValue_Layer(:final field0?):
            parts.add(l10n.fxCompositingMatte(allLayers
                    .where((l) => l.layer.internallayerId == field0)
                    .map((l) => l.info.name)
                    .firstOrNull ??
                l10n.missingLayer));
          default:
        }
      }
      if (host.id != 'blend') continue;
      if ((host.kind, shown[host.id])
          case (
            BridgeParamKind_Choice(:final options, :final default_),
            BridgeEffectValue_Choice(:final field0)
          ) when field0 != default_ && field0 < options.length) {
        parts.add(engineLabel(options[field0]));
      }
    }
    return parts.isEmpty ? null : parts.join(' · ');
  }

  Widget _headingButton(
    BuildContext context, {
    required String mark,
    required String tip,
    required String key,
    required VoidCallback onPressed,
  }) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: tip,
      child: HouseButton(
        key: ValueKey<String>(key),
        frameless: true,
        small: true,
        padding: const EdgeInsets.all(1),
        onPressed: onPressed,
        child: glyph.LumitIcon(mark, size: 14, colour: t.textMuted),
      ),
    );
  }
}

/// One collapsible parameter group inside an effect's card (docs/08 §1.2):
/// a small twirl header, its member rows indented under it. Whether it is
/// open is the panel's, so it survives the card being rebuilt.
List<Widget> effectRowsFor({
  required BridgeEffectInstanceInfo info,
  required Map<String, BridgeEffectValue> values,
  required Set<String> hide,
  required LayerReference layer,
  required CompositionReference comp,
  required List<BridgeLayerEntry> allLayers,
  required int frame,
  required ValueChanged<int> onSeek,
  required void Function(UuidValue effect, String param, BridgeEffectValue value)
      onWrite,
  required void Function(UuidValue effect, String param, BridgeEffectValue value)
      onLive,
  required void Function(UuidValue effect, Map<String, BridgeEffectValue> values)
      onWritePair,
  void Function(UuidValue effect, String stem)? onTogglePair,
  void Function(UuidValue effect, String first)? onSwapColours,
  required bool Function(String path, bool collapsedByDefault) isGroupOpen,
  required void Function(String path, bool collapsedByDefault) onToggleGroup,
}) =>
    _EffectSection(
      info: info,
      open: true,
      onToggle: () {},
      onSelect: () {},
      stagedValue: (_, param) => values[param],
      layer: layer,
      allLayers: allLayers,
      comp: comp,
      playheadFrame: frame,
      onSeek: onSeek,
      onStackChanged: () {},
      onWrite: onWrite,
      onLive: onLive,
      onWritePair: onWritePair,
      onTogglePair: onTogglePair,
      onSwapColours: onSwapColours,
      isGroupOpen: isGroupOpen,
      onToggleGroup: onToggleGroup,
      onAction: (_, __) {},
      pressed: 0,
    )._paramRows(null, '', info.id, values, hide: hide);

class _ParamGroupSection extends StatelessWidget implements FoldsItsOwnRows {
  final String label;
  final bool open;
  final VoidCallback onToggle;
  final List<Widget> rows;

  final String? summary;
  final Key? headerKey;

  final VoidCallback? onReset;
  const _ParamGroupSection({
    super.key,
    required this.label,
    required this.open,
    required this.onToggle,
    required this.rows,
    this.summary,
    this.headerKey,
    this.onReset,
  });

  @override
  Widget build(BuildContext context) {
    final locked = ReadOnlyRows.of(context);
    final onReset = locked ? null : this.onReset;
    return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // The shared header row, so a group's twirl sits in the stopwatch
          // column and its label starts where every other label does. The
          // members are NOT indented: the straight label edge runs the
          // whole panel, and a fold says what it is with its kicker.
          fxGroupHeaderRow(
            context,
            label: label,
            open: open,
            onToggle: onToggle,
            summary: summary,
            key: headerKey,
            onContextMenu: (at) => showMenuAt<void>(
              context: context,
              position: at,
              rows: (close) => [
                MenuRow(
                  onPressed: () {
                    close(null);
                    onToggle();
                  },
                  child: MenuLabel(open ? l10n.fxMenuCollapse : l10n.fxMenuExpand),
                ),
                const MenuDivider(),
                MenuRow(
                  enabled: onReset != null,
                  onPressed: () {
                    close(null);
                    onReset?.call();
                  },
                  child: MenuLabel(l10n.reset, enabled: onReset != null),
                ),
              ],
            ),
          ),
          OpenReveal(
            open: open,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [for (final row in rows) lockedRow(locked, row)],
            ),
          ),
        ],
      );
  }
}

class _SwapPair extends StatefulWidget {
  final Widget first;
  final Widget second;
  final String swapKey;
  final VoidCallback swap;
  final bool lined;

  const _SwapPair({
    required this.first,
    required this.second,
    required this.swapKey,
    required this.swap,
    required this.lined,
  });

  @override
  State<_SwapPair> createState() => _SwapPairState();
}

class _SwapPairState extends State<_SwapPair> {
  final link = LayerLink();

  @override
  Widget build(BuildContext context) {
    final _SwapPair(:first, :second, :swapKey, :swap, :lined) = widget;
    final t = ThemeScope.of(context).theme;
    final strip = FxKeyStripScope.widthOf(context);
    return LayoutBuilder(builder: (context, c) {
      final at = fxKeyColumnWidth +
          4 +
          fxLabelWidthFor(c.maxWidth - strip) +
          6 +
          colourSwatchWidth +
          colourSwatchGap +
          dropperWidth +
          4;
      Widget line() => SizedBox(
          height: 1, child: lined ? ColoredBox(color: t.hairline) : null);
      final between = SizedBox(
        height: lined ? 5 : 0,
        child: OverflowBox(
          maxWidth: c.maxWidth + 20,
          minWidth: c.maxWidth + 20,
          child: Row(children: [
            SizedBox(width: 10 + at, child: line()),
            CompositedTransformTarget(
                link: link, child: const SizedBox(width: 18, height: 1)),
            Expanded(child: line()),
          ]),
        ),
      );
      return Stack(children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [first, between, second],
        ),
        Positioned(
          left: 0,
          top: 0,
          child: CompositedTransformFollower(
            link: link,
            targetAnchor: Alignment.center,
            followerAnchor: Alignment.center,
            child: LumitTooltip(
              message: l10n.tipSwapColours,
              child: HoverMark(
                swells: true,
                builder: (context, lit) => GestureDetector(
                  key: ValueKey<String>(swapKey),
                  behavior: HitTestBehavior.opaque,
                  onTap: swap,
                  child: SizedBox(
                    width: 18,
                    height: 18,
                    child: Center(
                      child: glyph.LumitIcon(
                        LumitIcons.swap,
                        size: iconSize,
                        colour: Color.lerp(t.textSecondary, t.textPrimary, lit),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ]);
    });
  }
}

class TransformCard extends StatelessWidget {
  final LayerReference layer;
  final ClipArtworkBinding? artwork;
  final BridgeClip? placement;
  final CompositionReference comp;
  final BridgeTransform transform;
  final bool threeD;

  final BridgeAxisModes axisModes;

  /// What the layer is, and - on a camera - how it aims: which rows the
  /// section shows, and whether its heading carries a solve-link badge. A
  /// Camera is the one kind whose transform can be **derived** rather than
  /// held, which is what the badge says.
  final BridgeLayerKind kind;
  final bool twoNode;
  final BridgeLightSettings? light;
  final bool acceptsLights;
  final BridgeMaterialSettings? material;

  bool get isCamera => kind == BridgeLayerKind.camera;

  final bool corrected;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final bool open;
  final VoidCallback onToggle;

  const TransformCard({
    super.key,
    required this.layer,
    this.artwork,
    this.placement,
    required this.comp,
    required this.transform,
    required this.threeD,
    required this.axisModes,
    required this.kind,
    required this.twoNode,
    required this.light,
    required this.acceptsLights,
    required this.material,
    required this.corrected,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    required this.open,
    required this.onToggle,
    this.ownColour = true,
    this.filter = '',
  });

  final bool ownColour;
  final String filter;

  @override
  Widget build(BuildContext context) {
    final share = ShareRows.maybeOf(context);
    final named = share != null && share.active ? share : null;
    final owner = layer.internallayerId.toString();
    final ui = context.read<LumitUiState>();
    final path = placement == null
        ? artwork?.placement.propertyPath(transformPath(owner)) ?? transformPath(owner)
        : effectPath(clipFoldPrefix(placement!.id), '${placement!.transformEffect ?? placement!.id}');
    final title = engineLabel('Transform');
    final needle = title.toLowerCase().contains(filter) ? '' : filter;
    final rows = TransformRowsFrb(
      comp: comp,
      layer: layer,
      artwork: artwork,
      placement: placement,
      transform: transform,
      threeD: threeD,
      kind: kind,
      twoNode: twoNode,
      light: light,
      acceptsLights: acceptsLights,
      material: material,
      axisModes: axisModes,
      playheadFrame: playheadFrame,
      onSeek: onSeek,
      onChanged: onChanged,
      twoColumn: true,
      ownColour: ownColour,
      filter: needle,
    ).rows(context);
    final crop = artwork == null && const {
      BridgeLayerKind.footage, BridgeLayerKind.solid, BridgeLayerKind.precomp,
      BridgeLayerKind.sequence, BridgeLayerKind.text, BridgeLayerKind.shape,
    }.contains(kind) && (needle.isEmpty || engineLabel('Crop').toLowerCase().contains(needle));
    if (rows.isEmpty && !crop) return const SizedBox.shrink();
    return FxSection(
        title: title,
        open: open || needle.isNotEmpty,
        onSelect: () => ui.focusPictureProperty(path),
        pick: PropertyPick(ui.selectedProperties, path),
        onToggle: onToggle,
        onContextMenu: (at) => showTransformMenu(context, at,
            placement == null ? layer : layer.forGraph(placement!.id),
            artwork: artwork, onChanged: onChanged),
        // A solve-linked camera says so where its numbers are, because that is
        // where the surprise would otherwise be: the rows below are still
        // editable, but what they hold is a correction on top of the solve
        // rather than a pose. Convert to keyframes
        // sits beside the badge — it is the one command that ends the link,
        // and it belongs next to the thing it ends.
        actions: [
          if (placement case final clip?)
            HouseButton(
              small: true,
              onPressed: () => resetPlacement(layer, clip, onChanged),
              child: Text(l10n.reset),
            ),
          // Expanded, as the render-time cell beside an effect's Reset is, and
          // for the same reason: a heading's action row lays its children out
          // unbounded, so a badge that carries a sentence has to be told how
          // much room it has before it can clip it.
          if (isCamera)
            Expanded(
              // Its own listener: the badge reads the solve under the playhead,
              // and the card around it no longer redraws on a scrub.
              child: AtPlayhead(
                builder: (context, at) => CameraLinkBadge(
                  key: ValueKey<String>('tf-link-${layer.internallayerId}'),
                  camera: layer,
                  playheadFrame: at,
                  corrected: corrected,
                  onChanged: onChanged,
                ),
              ),
            ),
        ],
        theirs: named == null ? const [] : named.under(transformPath(owner)),
        rows: [
          if (placement?.placementTransform != null && l10n.clipPictureSizing.toLowerCase().contains(needle))
            clipSizingRow(context, layer, placement!, onChanged),
          for (final row in rows)
            named != null && row is TransformRowFrb
                ? named.row(transformGroupPath(owner, row.group), row)
                : row,
          if (crop) _TransformCrop(
            key: ValueKey((layer, placement?.id)),
            comp: comp, layer: layer, clip: placement, onChanged: onChanged,
            onSeek: onSeek, playhead: playheadFrame, filtered: needle.isNotEmpty,
          ),
        ],
      );
  }
}

/// The colour a curve channel is drawn in, or null for the ones that take the
/// theme's own (owner, desk test).
///
/// Curves and Levels both declare their channels as `red`, `green` and `blue`
/// beside a `master` — so the schema's own ids answer this, and an effect that
/// grows a fourth channel one day is coloured without a table here being
/// remembered. The three are [ScopeColours.standard]'s, which is where every
/// other channel reading in the application takes its red from: a histogram
/// hump and a Curves tab that disagreed about what red looks like would be two
/// pictures of the same channel.
Color? curveChannelColour(String paramId) => switch (paramId) {
      'red' => ScopeColours.standard.red,
      'green' => ScopeColours.standard.green,
      'blue' => ScopeColours.standard.blue,
      _ => null,
    };

bool _simulating(Map<String, BridgeEffectValue> values) {
  final on = values['simulate'];
  return on is BridgeEffectValue_Bool && on.field0;
}
bool _choiceIs(BridgeEffectValue? value, int option) =>
    value is BridgeEffectValue_Choice && value.field0 == option;
bool _namesALayer(BridgeEffectValue? value) =>
    value is BridgeEffectValue_Layer && value.field0 != null;

/// The display an effect draws *above* its rows, or null for the effects that
/// draw none — which is nearly all of them.
///
/// **Levels is the one that claims it**: a histogram of the frame with
/// its input handles over it and the output range beneath, which is not a list
/// of numbered rows and would be the wrong control forced into one. The numbers
/// keep their rows underneath, unchanged; this is presentation, and it writes
/// through the same two callbacks every row writes through.
///
/// Curves does *not* come through here, even though it is the other effect with
/// a shape for a value. Its five channel curves are five declared parameters
/// that fold into one tabbed editor, exactly as an `_x`/`_y` pair folds into one
/// point row — a fold, not a display, and `_paramRows` is where folds live.
Widget? customEffectDisplay(
  String matchName, {
  required UuidValue effectId,
  UuidValue? clip,
  required Map<String, BridgeEffectValue> values,
  required CompositionReference comp,
  required LayerReference layer,
  required int playheadFrame,
  required void Function(UuidValue, String, BridgeEffectValue) onWrite,
  required void Function(UuidValue, String, BridgeEffectValue) onLive,
  required VoidCallback onChanged,
  required int pressed,
  bool trackCorrected = false,
  bool themedGraphs = false,
}) =>
    switch (matchName) {
      'levels' => LevelsDisplayFrb(
          key: ValueKey<String>('fx-levels-display-$effectId'),
          effectId: effectId,
          values: values,
          comp: comp,
          playheadFrame: playheadFrame,
          onWrite: onWrite,
          onLive: onLive,
          channelColours: themedGraphs
              ? null
              : [for (final c in levelsChannels) curveChannelColour(c)],
        ),
      // Camera track's display is a *status*, not a control: how far
      // an analysis running elsewhere has got, and what its solve came to. It
      // writes no parameter, which is why it takes neither callback.
      'camera_track' => CameraTrackDisplayFrb(
          key: ValueKey<String>('fx-camera-track-display-$effectId'),
          layer: layer,
          onChanged: onChanged,
          pressed: pressed,
          corrected: trackCorrected,
        ),
      'stabilise' => StabiliseDisplayFrb(
          key: ValueKey<String>('fx-stabilise-display-$effectId'),
          layer: layer,
          effectId: effectId,
          reverse: _choiceIs(values['mode'], 1),
          onChanged: onChanged,
          pressed: pressed,
        ),
      // Planar track's display is the same kind of thing and not the same
      // thing: a status, but about a *surface* rather than a camera,
      // and filed under this instance rather than under the media — which is
      // why it is the one custom display that needs its effect's own id.
      // Track points reports through the same status, so it shares the line.
      'planar_track' || 'track_points' => PlanarTrackDisplayFrb(
          key: ValueKey<String>('fx-planar-track-display-$effectId'),
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
        ),
      'bake_points' => PlanarTrackDisplayFrb(
          key: ValueKey<String>('fx-planar-track-display-$effectId'),
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
          bake: true,
        ),
      'particulate' => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            PlanarTrackDisplayFrb(
              key: ValueKey<String>('fx-planar-track-display-$effectId'),
              layer: layer,
              effectId: effectId,
              onChanged: onChanged,
              pressed: pressed,
              bake: true,
            ),
            ParticleCountLine(
              key: ValueKey<String>('fx-particle-count-$effectId'),
              effectId: effectId,
              frame: playheadFrame,
            ),
            if (values['in_scene'] == const BridgeEffectValue.bool(false))
              Builder(
                builder: (context) => fxTwoColumnRow(
                  context: context,
                  name: const SizedBox.shrink(),
                  keyframeControls: null,
                  control: HouseButton(
                    key: ValueKey<String>('fx-particles-layer-$effectId'),
                    small: true,
                    onPressed: () => newLayerFrb(
                        context,
                        context.read<LumitUiState>(),
                        comp,
                        'layer.new.particles'),
                    child: Text(l10n.keyNewParticlesLayer,
                        style: ThemeScope.of(context).theme.body),
                  ),
                ),
              ),
          ],
        ),
      'particulate' || 'smoke' when _simulating(values) => PlanarTrackDisplayFrb(
          key: ValueKey<String>('fx-planar-track-display-$effectId'),
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
          bake: true,
        ),
      // The Roto brush's is a status too, with one control in it: the
      // base frame the propagation runs outward from, which is the one thing
      // about a matte that is neither a parameter nor a stroke — it is *which
      // frame* the strokes are read from, and moving it retires the run.
      'roto_brush' => RotoDisplayFrb(
          key: ValueKey<String>('fx-roto-display-$effectId'),
          layer: layer,
          clip: clip,
          effectId: effectId,
          playheadFrame: playheadFrame,
          onChanged: onChanged,
          pressed: pressed,
        ),
      // Depth's is a status about a shot read by a model: how far the reading
      // covers, and what read it. Filed under this instance, like the Roto
      // brush's and for the same reason: two of them on one clip on different
      // models are two answers, not one.
      'depth' => PlaneDisplayFrb(
          key: ValueKey<String>('fx-depth-display-$effectId'),
          card: PlaneCard.depth,
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
        ),
      'depth_points' when !_namesALayer(values['depth_layer']) => PlaneDisplayFrb(
          key: ValueKey<String>('fx-depth-points-display-$effectId'),
          card: PlaneCard.depth,
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
        ),
      'remove_background' => PlaneDisplayFrb(
          key: ValueKey<String>('fx-remove-background-display-$effectId'),
          card: PlaneCard.matte,
          layer: layer,
          effectId: effectId,
          onChanged: onChanged,
          pressed: pressed,
        ),
      'denoise' => DenoiseDisplayFrb(
          key: ValueKey<String>('fx-denoise-display-$effectId'),
          layer: layer,
          effectId: effectId,
          comp: comp,
          playheadFrame: playheadFrame,
          values: values,
          pressed: pressed,
          onChanged: onChanged,
        ),
      final name when repairEffects.contains(name) => RepairDisplayFrb(
          key: ValueKey<String>('fx-repair-display-$effectId'),
          comp: comp,
          layer: layer,
          effectId: effectId,
          matchName: name,
          playheadFrame: playheadFrame,
          values: values,
          pressed: pressed,
        ),
      _ => null,
    };

/// The calm badge an effect wears when the last frame it drew was not its own
/// work, or when this build has never heard of it at all (docs/12 §1, §2.3).
///
/// Four things it can say, and the engine sends a **key** for each rather than a
/// sentence, so the words are the user's own: the plugin failed, the
/// plugin is switched off, the plugin is not installed on this machine, or the
/// effect came from a newer Lumit. Where the engine or the plugin has words of
/// its own about a failure they go underneath, verbatim — it is somebody else's
/// sentence about somebody else's code and translating it would be inventing.
///
/// Never an alarm and never red: the comp is still compositing, the effect is
/// rendering as identity, and the values below are still readable and still
/// saved. `null` — no badge, no row — is the ordinary case and costs nothing.
///
/// A free function rather than a widget class so a test can pump exactly this
/// and nothing else.
Widget? effectBadgeRow(
  BuildContext context, {
  required String id,
  String? reason,
  String? detail,
}) {
  if (reason == null) return null;
  final sentence = effectBadge(reason, detail);
  if (sentence == null) return null;
  final t = ThemeScope.of(context).theme;
  return Padding(
    key: ValueKey<String>('fx-badge-$id'),
    padding: const EdgeInsets.symmetric(vertical: 2),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          sentence,
          key: ValueKey<String>('fx-badge-reason-$id'),
          style: t.small.copyWith(color: t.textSecondary),
        ),
        if (detail != null && detail.isNotEmpty && reason != 'lfx_missing')
          Text(
            reason == 'classic_lost'
                ? detail.split(', ').map((label) => engineLabel(label)).join(', ')
                : detail,
            key: ValueKey<String>('fx-badge-detail-$id'),
            style: t.small.copyWith(color: t.textMuted),
          ),
      ],
    ),
  );
}
