// What can be done to one effect, and the menu that offers it. The heading in
// Effect controls, the heading in the Timeline's fold-out and the box on the
// layer's graph all come here, so one effect has one menu wherever it is shown.

import 'dart:io';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/audio_editor.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect_presets.dart'
    show listPresetsFor;
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgeNodeRef;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/routes.dart';
import 'package:lumit_flutter/src/rust/api/template.dart' show BridgeRowKind;
import 'package:lumit_flutter/src/rust/api/model_texture.dart'
    show BridgeTextureNames;
import 'package:lumit_flutter/src/rust/api/model.dart'
    show listMaterialPresets, materialPreset;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../state/clipboard.dart';
import '../state/effect_target.dart';
import '../state/external_links.dart';
import '../state/file_dialogs.dart' show pickPicture;
import '../state/layer_bounds.dart' show geometryOptionsNames;
import '../state/workspace.dart' show writeWhole;
import '../widgets/controls.dart';
import 'control_rows.dart' show layerControlRow;
import 'drive_chain.dart' show removeDriver;
import 'effect_param_row_frb.dart';
import 'graph_instance_actions.dart' show detachGraph;
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'param_row_menu.dart' show menuGroups;
import 'preset_save.dart' show askPresetName, presetPathFor;

typedef PickedEffect = ({
  LayerReference layer,
  BridgeEffectInstanceInfo info,
  bool style,
});

bool isAudioPlugin(BridgeEffectInstanceInfo effect) =>
    effect.name.startsWith('vst3:') || effect.name.startsWith('clap:');

/// One effect, on whichever list holds it, and everything its menu can do.
///
/// Holds no handles. Each command reads the list as it stands when it runs, as
/// frb consumes a handle passed by value and a neighbour can have gone since.
class EffectCommands {
  const EffectCommands({
    required this.info,
    required this.layer,
    required this.comp,
    required this.onStackChanged,
    this.style = false,
    this.inputs = false,
    this.material = false,
    this.driver = false,
    this.group,
    this.picked,
    UuidValue? clip,
  }) : _clip = clip;

  final BridgeEffectInstanceInfo info;

  /// The layer writes go through. For a group's effect that's the group's first
  /// member, and the engine routes it to the group's own list.
  final LayerReference layer;
  final CompositionReference comp;

  final VoidCallback onStackChanged;

  /// A layer style, which keeps a fixed place in a fixed list.
  final bool style;

  /// A placed graph's Inputs: its rows and a Reset, nothing else.
  final bool inputs;

  final bool material;

  final bool driver;

  final UuidValue? group;
  final UuidValue? _clip;
  UuidValue? get clip => _clip ?? layer.graphClip;

  final List<PickedEffect> Function()? picked;

  bool get onStack =>
      !style && !inputs && !driver && group == null && clip == null;

  bool get canOpenNativeEditor =>
      !kIsWeb && const {TargetPlatform.windows, TargetPlatform.linux, TargetPlatform.macOS}.contains(defaultTargetPlatform) &&
      (onStack || clip != null) &&
      isAudioPlugin(info);

  void openNativeEditor(BuildContext context) {
    if (!canOpenNativeEditor) return;
    final theme = ThemeScope.of(context).theme;
    final chrome = BridgeAudioEditorChrome(
      surface: theme.m.panel.toARGB32(),
      text: theme.m.ink.toARGB32(),
      border: theme.m.lineStrong.toARGB32(),
      pressed: theme.m.over(theme.m.panel, theme.m.press.a).toARGB32(),
      closeLabel: l10n.close,
    );
    context.read<LumitUiState>().audioPluginEditors.open(comp, layer, info.id, clip, chrome);
  }

  List<BridgeEffectInstance> instances() {
    if (driver) return layer.getGraphDrivers();
    if (clip case final c?) {
      return layer.getClipEffects(clip: c, onCompClock: true);
    }
    return switch (group) {
      final g? => comp.getGroupEffects(group: g),
      null when inputs => graphInputsOf(layer),
      null when material => layer.getMaterials(),
      null => style ? layer.getStyles() : layer.getEffects(),
    };
  }

  void commit(LayerReference on, List<BridgeEffectInstance> stack) => driver
      ? on.setGraph(drivers: stack, wiring: on.getGraph().wiring)
      : on.setEffects(effects: stack);

  /// This effect and the rest of the picked run it's part of, in stack order.
  /// A style, the Inputs and a group's or a clip's effect are never in a run.
  List<PickedEffect> _run(BuildContext context, {bool here = false}) {
    final held = here ? const <PickedEffect>[] : picked?.call() ?? const [];
    if (held.any((p) => p.info.id == info.id)) return held;
    final alone = [(layer: layer, info: info, style: style)];
    if (driver || !onStack && clip == null) return alone;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final ids = ui.effectsToCopy(layer, info.id);
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    final selected = entry?.info.clips.where((c) => c.id == clip).firstOrNull;
    final effects = clip == null
        ? entry?.info.effects ?? const <BridgeEffectInstanceInfo>[]
        : selected != null && selected.controlsLoaded
            ? selected.effects
            : instances().map((fx) => fx.getInfo());
    final run = [
      for (final e in effects)
        if (ids.contains(e.id)) (layer: layer, info: e, style: false),
    ];
    return run.any((p) => p.info.id == info.id) ? run : alone;
  }

  List<(LayerReference, BridgeEffectInstance)> _handles(BuildContext context,
      {bool here = false}) {
    final run = _run(context, here: here);
    if(clip!=null) return [for(final e in instances())if(run.any((p)=>p.info.id==e.id()))(layer,e)];
    if (run.length == 1) {
      return [
        for (final e in instances())
          if (e.id() == info.id) (layer, e),
      ];
    }
    return [
      for (final (on, style) in {for (final p in run) (p.layer, p.style)})
        for (final e in style ? on.getStyles() : on.getEffects())
          if (run.any((p) => p.info.id == e.id())) (on, e),
    ];
  }

  /// Every row this instance draws: those its effect declares, then those its
  /// own state derives. The Inputs are only the graph's own rows.
  List<BridgeParamInfo> get rows => relistedRows(
        inputs ? info.derivedParams : instanceParameters(info),
        info.rowOptions,
      );

  bool get atDefault => _atDefault(info, layer, rows);

  bool _runAtDefault(BuildContext context) => _run(context).every((p) =>
      p.info.id == info.id
          ? atDefault
          : _atDefault(p.info, p.layer, instanceParameters(p.info)));

  static bool _atDefault(BridgeEffectInstanceInfo info, LayerReference layer,
      List<BridgeParamInfo> rows) {
    final held = {for (final v in info.values) v.id: v.value};
    for (final param in rows) {
      final fallback = defaultEffectValue(param.kind);
      final value = held[param.id];
      if (fallback != null &&
          value != null &&
          !isDefaultEffectValue(value, fallback,
              owner: layer.internallayerId)) {
        return false;
      }
    }
    return true;
  }

  /// Run [op] on each of the handles, in stack order, as one undo step.
  void withEach(BuildContext context,
      void Function(LayerReference layer, BridgeEffectInstance effect) op,
      {bool reversed = false, bool here = false, String? name}) {
    final handles = _handles(context, here: here);
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      for (final (on, handle) in reversed ? handles.reversed : handles) {
        try {
          op(on, handle);
        } catch (_) {}
      }
    }, name: name);
  }

  /// On or off. All of them take this effect's new state rather than each
  /// flipping its own, so a run of mixed ticks comes out even.
  void setEnabled(BuildContext context, bool on) {
    if (driver) {
      final stack = instances();
      for (final e in stack.where((e) => e.id() == info.id)) {
        e.setEnabled(enabled: on);
      }
      try {
        commit(layer, stack);
      } catch (_) {}
      onStackChanged();
      return;
    }
    withEach(context, (layer, e) => layer.setEffectEnabled(effect: e, enabled: on));
    onStackChanged();
  }

  /// The name, staged on a fresh handle and committed with the list: one op, and
  /// one undo step. An empty name goes back to the effect's own.
  void rename(String name) {
    final stack = instances();
    for (final instance in stack) {
      if (instance.id() != info.id) continue;
      instance.setCustomName(name: name);
      try {
        commit(layer, stack);
      } catch (_) {
        // The stack changed under us; re-reading is the recovery.
      }
      break;
    }
    onStackChanged();
  }

  /// Every parameter back to where a new effect on this layer starts, with any
  /// curve dropped, as one op. A material goes back to its file.
  void reset(BuildContext context) {
    if (material) {
      for (final e in instances().where((e) => e.id() == info.id)) {
        layer.removeEffect(effect: e);
      }
      onStackChanged();
      return;
    }
    final run = _run(context);
    final ids = {for (final p in run) p.info.id};
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      for (final (on, style) in {for (final p in run) (p.layer, p.style)}) {
        try {
          final stack = run.length == 1
              ? instances()
              : style
                  ? on.getStyles()
                  : on.getEffects();
          for (final instance in stack) {
            final now = instance.getInfo();
            if (!ids.contains(now.id) && !ids.contains(now.partOf)) continue;
            final params = now.id == info.id ? rows : instanceParameters(now);
            // A point a new effect centres on its layer goes back to that centre.
            final seeded = {
              for (final v in on.seededDefaults(effect: now.id)) v.id: v.value
            };
            for (final param in params) {
              if (seeded[param.id] ?? defaultEffectValue(param.kind)
                  case final value?) {
                instance.setValue(id: param.id, value: value);
              }
            }
          }
          commit(on, stack);
        } catch (_) {
          // The stack changed under us; re-reading is the recovery.
        }
      }
    });
    onStackChanged();
  }

  void remove(BuildContext context, {bool here = false}) {
    if (driver) {
      asOneUndoStep(
        context.read<LumitState>().project,
        () => removeDriver(layer, info.id),
        name: deleteStepName([info.customName ?? effectLabelOf(info.name)]),
      );
      onStackChanged();
      return;
    }
    final names = [
      for (final (_, e) in _handles(context, here: here))
        e.getInfo().customName ?? effectLabelOf(e.getInfo().name),
    ];
    withEach(context, (layer, e) => layer.removeEffect(effect: e),
        here: here, name: deleteStepName(names));
    onStackChanged();
  }

  void _applyPreset(BuildContext context, int preset) {
    final at = Provider.of<LumitUiState>(context, listen: false)
        .playheadFrame
        .value;
    withEach(context, (layer, e) {
      if (e.getInfo().name != info.name) return;
      layer.applyEffectPreset(effect: e, preset: preset, atFrame: at);
    });
    onStackChanged();
  }

  Future<void> _applySavedEffect(BuildContext context, String path) async {
    final app = Provider.of<LumitState>(context, listen: false);
    final at = Provider.of<LumitUiState>(context, listen: false)
        .playheadFrame
        .value;
    final String text;
    try {
      text = await readEffectPreset(path: path);
    } catch (error) {
      app.postNotice(l10n.presetFileNotPreset, error: true, cause: error);
      return;
    }
    if (!context.mounted) return;
    withEach(context, (layer, e) {
      if (e.getInfo().name != info.name) return;
      try {
        layer.applySavedPreset(effect: e, text: text, atFrame: at);
        layer.standOnEmitter(atFrame: at);
      } catch (_) {}
    });
    onStackChanged();
  }

  Future<void> _applySaved(LumitState app, String path, int at) async {
    try {
      final text = await readEffectPreset(path: path);
      for (final instance in instances()) {
        if (instance.id() == info.id) {
          layer.applyMaterialPreset(material: instance, text: text, atFrame: at);
        }
      }
    } catch (error) {
      app.postNotice(l10n.presetFileNotPreset, error: true, cause: error);
      return;
    }
    onStackChanged();
  }

  Future<void> chooseTexture(BuildContext context) async {
    final path = await pickPicture();
    if (path == null || !context.mounted) return;
    final app = Provider.of<LumitState>(context, listen: false);
    final material =
        instances().where((e) => e.id() == info.id).firstOrNull;
    if (material == null) return;
    try {
      await layer.chooseTexture(
          material: material, path: path, names: _textureNames(context));
      onStackChanged();
    } catch (error) {
      app.postNotice(l10n.chooseTextureFailed, error: true, cause: error);
    }
  }

  BridgeEffectInstance? _textureMaterial(BuildContext context) {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final material =
        instances().where((e) => e.id() == info.id).firstOrNull;
    if (material == null) return null;
    if (material.getValue(id: 'base_colour_layer')
        case BridgeEffectValue_Layer(:final field0?)) {
      final kind = ui.model.byId(field0)?.info.kind;
      if (kind != null && kind != BridgeLayerKind.precomp) {
        app.postNotice(l10n.editTextureNotComp);
        return null;
      }
    }
    return material;
  }

  BridgeTextureNames _textureNames(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final name = info.customName ?? effectLabelOf(info.name);
    final model = (ui.model.byId(layer.internallayerId)?.info.name ?? name)
        .replaceFirst(RegExp(r'\.[A-Za-z0-9]{1,5}$'), '');
    return BridgeTextureNames(
      folder: l10n.editTextureFolder(model),
      comp: l10n.editTextureName(name),
      picture: l10n.editTexturePicture(name),
      lines: l10n.editTextureLines(name),
    );
  }

  Future<void> editTexture(BuildContext context) async {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final material = _textureMaterial(context);
    if (material == null) return;
    try {
      final made = await layer.editTexture(
          material: material, names: _textureNames(context));
      onStackChanged();
      ui.setSelectedComp(made);
    } catch (error) {
      app.postNotice(l10n.editTextureFailed, error: true, cause: error);
    }
  }

  bool _copy(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    try {
      ui.copyEffectsToClipboard(
        layer.copyEffects(effects: ui.effectsToCopy(layer, info.id)),
      );
      return true;
    } catch (_) {
      return false;
    }
  }

  Future<void> _savePreset(BuildContext context) async {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final kind = material ? 'lummat' : 'lumfx';
    final named = await askPresetName(
        context, ui.workspace, info.customName ?? effectLabelOf(info.name));
    if (named == null || !context.mounted) return;
    final path = await presetPathFor(context, named,
        extension: kind, material: material);
    if (path == null) return;
    final name = path.split(RegExp(r'[/\\]')).last.replaceAll('.$kind', '');
    try {
      writeWhole(File(path), material
          ? materialPreset(
              material: instances().firstWhere((e) => e.id() == info.id),
              name: name)
          : layer.forGraph(clip).savePreset(name: name, only: info.id));
    } catch (error) {
      if (context.mounted) {
        Provider.of<LumitState>(context, listen: false)
            .postNotice(l10n.particleSaveFailed, error: true, cause: error);
      }
      return;
    }
    ui.presetsChanged.value++;
    if (context.mounted) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(l10n.presetSavedNotice, done: true);
    }
  }

  /// Put [text] on the stack just below this effect, or below the picked run
  /// it's part of, as one undo step. Effects copied elsewhere arrive timed to
  /// the playhead, and [atFrame] is that frame.
  void _pasteBelow(BuildContext context, String text, int atFrame) {
    final project = Provider.of<LumitState>(context, listen: false).project;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final run = ui.effectsToCopy(layer, info.id).toSet();
    try {
      asOneUndoStep(project, () {
        final target = (layer: layer, clip: clip);
        final before = target.instances();
        final was = {for (final e in before) e.id()};
        var to = 0;
        for (final (i, e) in before.indexed) {
          if (run.contains(e.id())) to = i + 1;
        }
        target.paste(text, atFrame);
        for (final e in target.instances()) {
          if (was.contains(e.id())) continue;
          layer.reorderEffect(effect: e, newIndex: to);
          to += 1;
        }
      });
    } catch (_) {
    }
    onStackChanged();
  }

  void duplicate(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    try {
      final target = (layer: layer, clip: clip);
      asOneUndoStep(context.read<LumitState>().project, () => ui.setEffectSelection(layer,
          target.duplicate(ui.effectsToCopy(layer, info.id)), clip: clip));
    } catch (_) {
      return;
    }
    onStackChanged();
  }

  /// The effect's menu at [at]: the same rows in the same order from its
  /// heading in Effect controls, its heading in the Timeline and its box on
  /// the layer's graph. An instance that has gone has none.
  ///
  /// [onStartRename] opens the surface's own name editor, [onFoldAll] twirls
  /// the whole stack, and [compositing] is the Compositing fold where the
  /// heading has one. Each is left out where the surface has no such thing.
  /// [box] is what the box adds, and from the box the reveal goes the other
  /// way, to Effect controls.
  void showMenu(
    BuildContext context,
    Offset at, {
    VoidCallback? onStartRename,
    ValueChanged<bool>? onFoldAll,
    ({bool open, VoidCallback toggle})? compositing,
    EffectBoxRows Function(VoidCallback close)? box,
  }) {
    final stack = instances();
    final index = stack.indexWhere((e) => e.id() == info.id);
    if (index < 0) return;
    final count = stack.length;
    final id = info.id;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final run = onStack ? ui.effectsToCopy(layer, id).toSet() : {id};
    final picks = [
      for (final (i, e) in stack.indexed)
        if (run.contains(e.id())) i
    ];
    final (first, last) = (picks.first, picks.last);
    final locked =
        ui.model.byId(layer.internallayerId)?.info.switches.locked ?? false;
    BridgeSidechainOptions? sidechain;
    if (onStack && info.audio && !locked) {
      try {
        sidechain = layer.audioSidechainOptions(effect: info.id);
      } catch (_) {}
    }
    final presets = [
      for (final instance in stack)
        if (!driver && instance.id() == info.id) ...instance.presetNames(),
    ];
    final saved = material
        ? listMaterialPresets()
        : style || inputs || driver
            ? const <BridgePresetInfo>[]
            : listPresetsFor(name: info.name);
    final onList = !driver && (onStack || clip != null);
    final pastable = onList && ui.clipboard.kind == ClipboardKind.effects;
    // Whether the effect is on, as a control of the composition's graphics
    // template. Only an effect of the layer's own stack or styles can be
    // named, and nothing inside a node graph.
    final controls = ui.templateControls;
    final onOff = inputs ||
            material ||
            driver ||
            group != null ||
            clip != null ||
            !controls.offers(comp)
        ? null
        : layerControlRow(BridgeRowKind.effectOn, layer.internallayerId,
            info.customName ?? effectLabelOf(info.name),
            owner: info.id);
    final isControl = onOff != null && controls.controlFor(onOff) != null;
    final copies = !style && !inputs && !material && !driver;
    final effectInfo = inputs
        ? null
        : effectSchema
            .effectsFor(info.name)
            .where((e) => e.name == info.name)
            .firstOrNull;
    final manual = effectInfo == null
        ? null
        : effectManualUrl(
            name: effectInfo.name,
            category: effectInfo.category,
            label: effectInfo.label,
            namespace: effectInfo.namespace,
          );
    void move(int to) {
      // **The order several picked effects land in**. Each one is
      // taken out of the stack and put back *at* `to`, so the last one moved
      // ends up in front of the others: an upward move therefore takes the
      // bottom-most first and a downward one the topmost, and either way the
      // run arrives together with its own order intact.
      withEach(context, (layer, e) => layer.reorderEffect(effect: e, newIndex: to),
          reversed: to <= index, here: true);
      onStackChanged();
    }

    final resting = _runAtDefault(context);
    showLumitPopup<void>(
      context: context,
      position: at,
      builder: (close) {
        void done() => close(null);
        MenuRow row(String name, String label, VoidCallback run,
                {String? action, bool? ticked, bool enabled = true}) =>
            MenuRow(
              key: ValueKey<String>('fx-menu-$name-$id'),
              enabled: enabled,
              onPressed: () {
                done();
                run();
              },
              child: MenuLabel(label,
                  action: action, ticked: ticked, enabled: enabled),
            );
        final extra = box?.call(done);
        return FloatSurface(
          width: 210,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: menuGroups([
              [
                if (!inputs)
                  row('bypass', l10n.fxBypass,
                      () => setEnabled(context, !info.enabled),
                      ticked: !info.enabled, enabled: !locked),
                if (sidechain case final options?)
                  _sidechainMenu(context, done, options),
                if (canOpenNativeEditor)
                  row('native-editor', l10n.audioPluginWindow,
                      () => openNativeEditor(context), enabled: !locked),
                if (onStartRename case final start?)
                  row('rename', l10n.rename, start,
                      action: 'effect.rename',
                      enabled: !locked),
                if (material &&
                    ui.model.byId(layer.internallayerId)?.info.kind ==
                        BridgeLayerKind.model) ...[
                  row('edit-texture', l10n.editTexture,
                      () => editTexture(context), enabled: !locked),
                  row('choose-texture', l10n.chooseTexture,
                      () => chooseTexture(context), enabled: !locked),
                ],
                if (!material)
                  row('reset', l10n.reset, () => reset(context),
                      enabled: !resting && !locked),
                if (onOff != null)
                  row(
                      'control',
                      l10n.controlsEffectOnOff,
                      () => isControl
                          ? controls.remove([onOff])
                          : controls.add([onOff]),
                      ticked: isControl),
              ],
              extra?.own ?? const [],
              [
                if (copies) ...[
                  row('cut', l10n.menuCut, () {
                    if (_copy(context)) remove(context, here: true);
                  }, action: 'edit.cut', enabled: !locked),
                  row('copy', l10n.menuCopy, () => _copy(context),
                      action: 'edit.copy'),
                ],
                if (onList) ...[
                  row(
                    'paste',
                    l10n.menuPaste,
                    () => _pasteBelow(context, ui.clipboard.text!,
                        ui.playheadFrame.value),
                    action: 'edit.paste',
                    enabled: pastable && !locked,
                  ),
                  row('duplicate', l10n.menuDuplicate,
                      () => duplicate(context),
                      action: 'effect.duplicate',
                      enabled: !locked),
                ],
              ],
              // Only the moves this effect can make are listed: nine named
              // slots in a pinned order have nowhere to move to.
              [
                if (!style && !inputs && !driver && count > 1 && !locked)
                  SubmenuRow(
                    key: ValueKey<String>('fx-menu-move-$id'),
                    closeParent: done,
                    submenu: (dismiss) {
                      MenuRow step(String name, String label, int to) => MenuRow(
                            key: ValueKey<String>('fx-menu-$name-$id'),
                            onPressed: () {
                              dismiss();
                              move(to);
                            },
                            child: Text(label),
                          );
                      return FloatSurface(
                        width: 170,
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            if (first > 0)
                              step('up', l10n.moveUp, first - 1),
                            if (last >= picks.length)
                              step('top', l10n.moveToTop, 0),
                            if (last < count - 1)
                              step('down', l10n.moveDown, last + 1),
                            if (first < count - picks.length)
                              step('bottom', l10n.moveToBottom, count - 1),
                          ],
                        ),
                      );
                    },
                    child: MenuLabel(l10n.fxMenuMove),
                  ),
                ...?extra?.arrange,
              ],
              [
                if ((presets.isNotEmpty || saved.isNotEmpty) && !locked)
                  SubmenuRow(
                    key: ValueKey<String>('fx-menu-presets-$id'),
                    closeParent: done,
                    submenu: (dismiss) => FloatSurface(
                      width: 190,
                      child: Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          for (final (i, name) in presets.indexed)
                            MenuRow(
                              key: ValueKey<String>('fx-menu-preset-$id-$i'),
                              onPressed: () {
                                dismiss();
                                _applyPreset(context, i);
                              },
                              child: Text(engineLabel(name)),
                            ),
                          if (presets.isNotEmpty && saved.isNotEmpty)
                            const MenuDivider(),
                          for (final (i, preset) in saved.indexed)
                            MenuRow(
                              key: ValueKey<String>('fx-menu-saved-$id-$i'),
                              onPressed: () {
                                dismiss();
                                if (material) {
                                  _applySaved(
                                      Provider.of<LumitState>(context,
                                          listen: false),
                                      preset.path,
                                      ui.playheadFrame.value);
                                } else {
                                  _applySavedEffect(context, preset.path);
                                }
                              },
                              child: Text(preset.name),
                            ),
                        ],
                      ),
                    ),
                    child: MenuLabel(l10n.effectPresets),
                  ),
                if ((!style || material) &&
                    !inputs &&
                    !driver &&
                    group == null &&
                    !geometryOptionsNames.contains(info.name))
                  row('save-preset', l10n.savePresetEllipsis,
                      () => _savePreset(context)),
                if (manual case final url?)
                  row('manual', l10n.fxMenuManual, () async {
                    if (await openExternalLink(url)) return;
                    if (context.mounted) {
                      Provider.of<LumitState>(context, listen: false)
                          .postNotice(l10n.couldNotOpen(url), error: true);
                    }
                  }),
              ],
              [
                ...?extra?.view,
                if (box == null && !inputs && group == null && info.nodeGraphComp != null)
                  row('independent', l10n.graphMakeIndependent,
                      () => detachGraph(context, comp, layer.forGraph(clip), id),
                      enabled: !locked),
                if ((onStack || clip != null || driver) && !style && !material && !inputs)
                  box == null
                      ? row(
                          'reveal-graph',
                          l10n.fxMenuRevealGraph,
                          () => ui.revealBox(
                              layer.forGraph(clip),
                              driver
                                  ? BridgeNodeRef.driver(info.id)
                                  : BridgeNodeRef.effect(info.id)))
                      : row('reveal-controls', l10n.graphRevealEffect,
                          () => ui.revealEffectCard(layer, info.id)),
              ],
              [
                if (compositing case final fold?)
                  row(
                    'compositing',
                    l10n.fxFoldCompositing,
                    fold.toggle,
                    ticked: fold.open,
                  ),
                if (onFoldAll case final fold?) ...[
                  row('expand', l10n.fxMenuExpandAll, () => fold(true)),
                  row('collapse', l10n.fxMenuCollapseAll, () => fold(false)),
                ],
                ...?extra?.look,
              ],
              [
                if (!inputs)
                  row(
                    'remove',
                    material ? l10n.reset : l10n.delete,
                    () => remove(context),
                    action: onStack || driver || style && !material
                        ? 'edit.delete.selection'
                        : null,
                    enabled: !locked,
                  ),
              ],
            ]),
          ),
        );
      },
    );
  }

  Widget _sidechainMenu(
      BuildContext context, VoidCallback close, BridgeSidechainOptions options) =>
    audioSidechainMenu(
      context: context, close: close, options: options, comp: comp,
      layer: layer, effect: info.id, onChanged: onStackChanged,
    );
}

Widget audioSidechainMenu({
  required BuildContext context,
  required VoidCallback close,
  required BridgeSidechainOptions options,
  required CompositionReference comp,
  required LayerReference layer,
  required UuidValue effect,
  required VoidCallback onChanged,
}) {
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    return SubmenuRow(
      key: ValueKey('fx-menu-sidechain-$effect'),
      closeParent: close,
      child: MenuLabel(l10n.audioSidechain, ticked: options.selected != null),
      submenu: (dismiss) {
        Widget sourceRow(UuidValue? id, String label, bool allowed) => MenuRow(
              key: ValueKey('fx-sidechain-${id ?? "none"}'),
              enabled: allowed,
              onPressed: () {
                dismiss();
                try {
                  layer.setAudioSidechain(effect: effect, source: id);
                  ui.sidechainMonitorChanged.value++;
                  comp.audioPrepare();
                  onChanged();
                  app.notifyDocumentChanged();
                } catch (error) {
                  app.postNotice(l10n.audioSidechainRefused, error: true, cause: error);
                }
              },
              child: MenuLabel(label, ticked: options.selected == id, enabled: allowed),
            );
        return FloatSurface(
          width: 220,
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxHeight: 380),
            child: SingleChildScrollView(child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if (options.selected != null)
                  MenuRow(
                    key: ValueKey('fx-sidechain-listen-$effect'),
                    onPressed: () {
                      dismiss();
                      try {
                        layer.listenAudioSidechain(effect: effect, listen: !options.listening);
                        ui.sidechainMonitorChanged.value++;
                      } catch (error) {
                        app.postNotice(l10n.audioSidechainRefused, error: true, cause: error);
                      }
                    },
                    child: MenuLabel(l10n.listenToSidechain, ticked: options.listening),
                  ),
                if (options.selected != null) const MenuDivider(),
                sourceRow(null, l10n.none, true),
                for (final source in options.sources)
                  sourceRow(source.id, source.name, source.allowed),
              ],
            )),
          ),
        );
      },
    );
  }

/// The rows only an effect's box on the layer's graph has, each list in its
/// place in the effect's menu: [own] after Bypass, Rename and Reset,
/// [arrange] beside Move, [view] before the reveal and [look] before Delete.
typedef EffectBoxRows = ({
  List<Widget> own,
  List<Widget> arrange,
  List<Widget> view,
  List<Widget> look,
});
