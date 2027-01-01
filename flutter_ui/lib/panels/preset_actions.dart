import 'package:provider/provider.dart';
import '../shell/settings_account.dart' show askBefore;
import 'dart:convert';
import 'dart:io';
import 'package:flutter/widgets.dart';
import 'package:uuid/uuid.dart';
import '../main.dart' show LumitState, LumitUiState;
import '../l10n/strings.dart';
import '../shell/lottie_import_frb.dart' show asOneImport;
import '../shell/theme_name_dialog.dart';
import '../src/rust/api/assets.dart';
import 'cut_kinds.dart';
import '../src/rust/api/captions.dart' show BridgeCaptionLimits;
import '../src/rust/api/cut.dart' show BridgeCutResult;
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/presets.dart';
import '../src/rust/api/project.dart' show BridgeSwatch;
import '../src/rust/api/project_item.dart';
import '../state/comp_time.dart' show timeOfFrame;
import '../state/group_clock.dart' show onClock;
import '../state/palettes.dart';
import '../state/text_documents.dart';
import '../state/workspace.dart' show writeWhole;
import '../state/effect_target.dart';
import '../state/drag_payloads.dart';
import 'artwork_edit_target.dart';
import 'caption_styles.dart';
import 'graph_channels.dart';
import 'graph_edits.dart';
import 'layer_fold_frb.dart';
import 'media_placement.dart' show importLibraryFiles;
import 'place_items.dart' show placeItems;
import 'preset_library.dart';
import 'preset_save.dart' show askTextStyleParts;
import '../src/rust/api/effect/samples.dart';
import 'keyframe_controls_frb.dart' show keysOfScalar;
import 'template_place.dart';
import 'text_animator_rows_frb.dart' show addTextAnimator;

Future<void> saveTextStylePreset(
    BuildContext context, LumitUiState ui, LayerReference text,
    {LayerReference? row}) async {
  final app = context.read<LumitState>();
  final chosen = await askTextStyleParts(context);
  if (chosen == null || !context.mounted) return;
  final name = chosen.name;
  try {
    final document = text.getText();
    if (document == null) return;
    final style = await encodeTextStyle(
      document,
      appearance: chosen.appearance,
      animators: chosen.animators,
      placement: chosen.placement ? text.saveTextPlacement() : null,
      words: (row ?? text).captions()?.limits.words,
    );
    final library = await PresetLibrary.read(ui);
    final root = library.index.root;
    if (root == null) {
      app.postNotice(l10n.particleSaveFailed);
      return;
    }
    final existing = library.disk.where((p) => p.isTextStyle && p.name == name).firstOrNull;
    if (!context.mounted) return;
    if (existing != null && !await askBefore(
        context, l10n.presetReplace(name), l10n.gradeLookReplaceYes)) {
      return;
    }
    final id = existing?.data?['id'] as String? ?? const Uuid().v4();
    await writeTextPreset(File(existing?.path ?? '$root/$id.lumprop'),
        id, name, style);
    ui.presetsChanged.value++;
  } catch (error) {
    app.postNotice(l10n.particleSaveFailed, error: true, cause: error);
  }
}

String? transitionName(BridgeClip c, bool? edge) => switch (edge) {
      null => c.transition,
      true => c.transitionOut,
      false => c.transitionIn,
    };

int transitionFrames(LumitUiState ui) =>
    (ui.model.fps * ui.workspace.interface.transitionSeconds)
        .round()
        .clamp(1, 100000);

Future<Map<String, dynamic>?> readTransition(
    LumitUiState ui, BridgeClip clip, bool? edge) async {
  final track = ui.model.placement(clip.id.toString())?.entry;
  final clips =
      track?.cutInfo?.clips ?? track?.info.clips ?? const <BridgeClip>[];
  final fx = track?.layer.getClipTransition(clip: clip.id, edge: edge);
  final name = transitionName(clip, edge);
  if (fx == null || name == null) return null;
  final i = clips.indexWhere((c) => c.id == clip.id);
  if (i < 0 || edge == null && i == 0) return null;
  final frames = edge == null
      ? clips[i - 1].endFrame - clip.startFrame
      : ((edge ? clip.fadeOut : clip.fadeIn).seconds * ui.model.fps).round();
  return {
    'match': name,
    'frames': frames,
    'settings': await fx.transitionSettings()
  };
}

Future<void> saveTransitionPreset(
    BuildContext context, LumitUiState ui, BridgeClip clip,
    {bool? edge}) async {
  final app = Provider.of<LumitState>(context, listen: false);
  final name = await askThemeName(context,
      title: l10n.presetBrowserTransition, suggested: '');
  if (name == null || name.trim().isEmpty || !context.mounted) return;
  try {
    final root = presetsDirPath();
    final data = await readTransition(ui, clip, edge);
    if (root == null || data == null) {
      app.postNotice(l10n.particleSaveFailed);
      return;
    }
    final id = const Uuid().v4();
    await Directory(root).create(recursive: true);
    writeWhole(File('$root/$id.lumprop'), jsonEncode({
      'kind': PresetKind.transitions.name,
      'version': 1,
      'name': name.trim(),
      'id': id,
      ...data,
    }));
    ui.presetsChanged.value++;
  } catch (error) {
    app.postNotice(l10n.particleSaveFailed, cause: error);
  }
}

ArtworkEditTarget? presetArtwork(LumitUiState ui, EffectTarget target) {
  final host = ui.selectedComp;
  final clip = target.clip;
  return host == null || clip == null
      ? null
      : ui.artworkTargets
          .read(host, ui.model, (layer: target.layer, clip: clip));
}

List<GraphChannel> presetChannels(LumitUiState ui, [String? path]) {
  final paths = ui.selectedProperties.value;
  return currentGraphChannels(
          ui, path == null || paths.contains(path) ? paths : [path])
      .where((c) => !c.isPath && !c.isWords)
      .toList();
}

BridgeScalar_Expression? presetExpression(Iterable<GraphChannel> channels) {
  BridgeScalar_Expression? picked;
  for (final channel in channels) {
    final value = channel.scalar;
    if (value is! BridgeScalar_Expression || value.field0.trim().isEmpty) continue;
    if (picked != null &&
        (picked.field0 != value.field0 || picked.field1 != value.field1)) {
      return null;
    }
    picked = value;
  }
  return picked;
}

Future<void> saveExpressionPreset(BuildContext context, LumitUiState ui,
    BridgeScalar_Expression expression) async {
  final name = (await askThemeName(context,
      title: l10n.presetSaveExpression, suggested: ''))?.trim();
  if (name == null || name.isEmpty || !context.mounted) return;
  if (ui.workspace.savedExpressions.containsKey(name) &&
      !await askBefore(context, l10n.presetReplace(name), l10n.gradeLookReplaceYes)) {
    return;
  }
  ui.workspace.saveExpression(name, expression.field0, expression.field1);
}

Future<bool> savePropertyPreset(BuildContext context, LumitUiState ui,
    [String? path]) async {
  final channels = presetChannels(ui, path);
  if (channels.isEmpty) return false;
  final rows = <Map<String, dynamic>>[];
  final values = <BridgeScalar>[];
  final seen = <String>{};
  final leads = <String, String>{};
  for (final c in channels) {
    final owner = c.laneOwner ?? c;
    if (!seen.add(owner.id)) continue;
    final native = owner.artwork?.source ?? owner;
    final param = native.param;
    final fx = native.effect;
    final suffix = native.path.substring(native.path.indexOf('/') + 1);
    rows.add({
      'row': suffix,
      if (native.prop != null) ...{
        'prop': native.prop!.name,
        'lead': leads.putIfAbsent(native.path, () => native.prop!.name)
      },
      if (native.prop == null && fx != null && param != null) ...{
        'effect': fx.name,
        'param': param.id,
        'slot': (native.clip?.effects ?? native.entry.info.effects)
            .where((e) => e.name == fx.name)
            .toList()
            .indexWhere((e) => e.id == fx.id)
            .clamp(0, 999),
      },
      if (owner.artwork != null) 'art': true,
      'axis': native.component,
    });
    values.add(owner.stored);
  }
  final name =
      await askThemeName(context, title: l10n.presetSaveTitle, suggested: '');
  final root = presetsDirPath();
  if (name == null || name.trim().isEmpty || root == null) return false;
  final data = await encodePresetValues(values: values);
  List<double>? samples;
  for (final channel in channels) {
    final keys = keysOfScalar(channel.stored);
    if (keys == null || keys.length < 2) continue;
    try {
      final curve = await sampleGraphCurve(
          scalar: channel.stored,
          layer: channel.entry.layer,
          start: keys.first.time,
          end: keys.last.time,
          intervals: 60);
      if (curve.every((v) => v.isFinite)) samples = curve.toList();
    } catch (_) {}
    break;
  }
  final dir = Directory(root);
  await dir.create(recursive: true);
  final id = const Uuid().v4();
  final file = File('$root/$id.lumprop');
  writeWhole(file, jsonEncode({
    'version': 1,
    'kind': PresetKind.animation.name,
    'name': name.trim(),
    'id': id,
    'audio': channels.every((c) => {BridgeLayerKind.audio, BridgeLayerKind.bus}
        .contains(c.entry.info.kind)),
    'rows': rows,
    'values': data,
    if (samples != null) 'samples': samples
  }));
  ui.presetsChanged.value++;
  return true;
}

class PresetDrag extends EffectDragData {
  final LibraryPreset item;
  final LumitState app;
  final LumitUiState ui;
  PresetDrag(this.item, this.app, this.ui)
      : super('', item.name,
            audio:
                item.kind == PresetKind.audio || item.data?['audio'] == true);

  @override
  Future<void> landOn(LayerReference layer,
      {UuidValue? clip, UuidValue? group, required int atFrame}) async {
    await applyLibraryPreset(app, ui, item,
        target: (layer: layer, clip: clip), frame: atFrame);
  }
}

class PropertyPresetDrag {
  final LibraryPreset item;
  const PropertyPresetDrag(this.item);
}

bool canApplyPreset(LumitUiState ui, LibraryPreset item) {
  if (item.kind == PresetKind.palettes) return true;
  if (ui.selectedComp == null) return false;
  if (item.kind == PresetKind.generators ||
      item.kind == PresetKind.models ||
      item.composition) {
    return true;
  }
  if (item.kind == PresetKind.expressions) return presetChannels(ui).isNotEmpty;

  return selectedEffectTargets(ui, ui.selectedLayers.value)
      .any((target) => compatiblePreset(ui, item, target));
}

bool compatiblePreset(
    LumitUiState ui, LibraryPreset item, EffectTarget target) {
  if (item.kind == PresetKind.palettes) return false;
  final row = ui.model
      .byId(target.layer.internallayerId, placement: target.clip != null);
  if (row == null || row.info.switches.locked) return false;
  if (target.audioOnly(ui)) {
    return item.kind == PresetKind.audio || item.data?['audio'] == true;
  }
  if (item.kind == PresetKind.audio || item.data?['audio'] == true) {
    return false;
  }
  if (item.usesText) {
    if (target.clip == null) {
      return row.info.textSource != null ||
          row.info.kind == BridgeLayerKind.text;
    }
    final clip = ui.model.placement(target.clip.toString())?.clip;
    if (clip?.artworkLabel == null) return false;
    final held = ui.artworkTargets.heldClip(ui.selectedComp, ui.model, target.clip.toString());
    return held == null || held.info.kind == BridgeLayerKind.text;
  }
  return !item.composition;
}

bool putExpression(Iterable<GraphChannel> channels, String code,
    BridgeExpressionLanguage language) {
  if (code.trim().isEmpty) return false;
  return commitChannelEdits({
    for (final c in channels)
      if (!c.isPath && !c.isWords) c: BridgeScalar.expression(code, language, keysOfScalar(c.scalar))
  });
}

bool _writeLook(LumitUiState ui, EffectTarget target, LibraryPreset item,
    BridgeTextDocument look, BridgeCaptionLimits? limits) {
  final art = presetArtwork(ui, target);
  bool changed = false;
  void write(LayerReference layer) {
    final now = layer.getText();
    if (now == null) return;
    final appearance = item.includesAppearance;
    final document = now.copyWith(
      size: appearance ? look.size : now.size,
      fill: appearance ? look.fill : now.fill,
      style: appearance ? look.style : now.style,
      paragraph: appearance
          ? look.paragraph.copyWith(
              boxWidth: now.paragraph.boxWidth,
              boxHeight: limits == null
                  ? now.paragraph.boxHeight
                  : (look.style.leading ?? look.size * 1.2) * limits.lines)
          : now.paragraph,
      animators: item.includesAnimators ? look.animators : now.animators,
    );
    if (item.textPlacement case final String placement) {
      layer.applyTextPlacement(document: document, placement: placement);
    } else {
      layer.setText(document: document);
    }
    if (limits != null) {
      layer.setCaptionLimits(limits: limits, rebuild: true);
    }
    changed = true;
  }

  if (art != null) {
    if (art.info.kind != BridgeLayerKind.text || !art.edit(write)) return false;
  } else if (target.clip == null) {
    write(target.layer);
  }
  return changed;
}

List<GraphChannel> _resolveRow(LumitUiState ui, EffectTarget target, Map row) {
  final clip = target.clip == null
      ? null
      : ui.model.placement(target.clip.toString())?.clip;
  final art = presetArtwork(ui, target);
  final useArt = art != null &&
      (row['art'] == true ||
          row['prop'] != null && clip?.placementTransform == null);
  final root = useArt ? art.propertyRoot : target.path;
  String path = '$root/${row['row']}';
  if (row['prop'] case final String name) {
    final prop =
        BridgeTransformProp.values.byName(row['lead'] as String? ?? name);
    path = !useArt && clip != null
        ? clip.transformPath(prop)
        : '${transformPath(root)}/$name';
  } else if (row['effect'] case final String name) {
    final list = useArt
        ? art.info.effects
        : clip?.effects ??
            ui.model.byId(target.layer.internallayerId)?.info.effects ??
            const <BridgeEffectInstanceInfo>[];
    final fx = list
        .where((e) => e.name == name)
        .skip(row['slot'] as int? ?? 0)
        .firstOrNull;
    if (fx == null) return [];
    path = '${effectPath(root, fx.id.toString())}/${row['param']}';
  }
  return currentGraphChannels(ui, [path]);
}

bool _applyRows(LumitUiState ui, List<EffectTarget> targets, List rows,
    Map<LayerReference, List<BridgeScalar>> values, String? path) {
  if (rows.isEmpty || values.values.any((v) => v.length != rows.length)) {
    return false;
  }
  if (path != null) {
    final direct = currentGraphChannels(ui, [path])
        .where((c) => !c.isPath && !c.isWords)
        .toList();
    if (direct.length != rows.length) return false;
    return commitChannelEdits({
      for (var i = 0; i < direct.length; i++)
        direct[i]: values[direct[i].entry.layer]![i]
    });
  }
  final controls = Object();
  ui.model.showControls(controls, {
    for (final t in targets)
      if (t.clip != null) t.clip!
  });
  try {
    final missing = <(EffectTarget, String)>{};
    for (final t in targets) {
      for (final row in rows.cast<Map>()) {
        if (_resolveRow(ui, t, row).isNotEmpty) continue;
        final name = row['effect'];
        if (name is! String || row['art'] == true || row['slot'] != 0) {
          return false;
        }
        if (missing.contains((t, name))) continue;
        final fx = listEffects().where((fx) => fx.name == name).firstOrNull;
        if (fx == null ||
            t.audioOnly(ui) && fx.category != 'audio' ||
            listParameters(effect: name).every((p) => p.id != row['param'])) {
          return false;
        }
        if (t.instances().any((fx) => fx.name() == name)) return false;
        missing.add((t, name));
      }
    }
    for (final (t, name) in missing) {
      if (t.clip == null) {
        t.layer.addEffect(name: name);
      } else {
        t.layer.addClipEffect(clip: t.clip!, name: name);
      }
    }
    if (missing.isNotEmpty) ui.model.refresh();
    final changes = <GraphChannel, BridgeScalar>{};
    for (final target in targets) {
      final mapped = <GraphChannel, BridgeScalar>{};
      for (var i = 0; i < rows.length; i++) {
        final row = rows[i] as Map;
        final found = _resolveRow(ui, target, row);
        final match = found
            .where((c) => row['prop'] != null
                ? c.prop?.name == row['prop']
                : c.component == row['axis'])
            .firstOrNull;
        if (match == null || match.isPath || match.isWords) return false;
        mapped[match] = values[target.layer]![i];
      }
      changes.addAll(mapped);
    }
    return commitChannelEdits(changes);
  } finally {
    ui.model.showControls(controls, {});
  }
}

List<BridgeSwatch> presetColours(LibraryPreset item) => [
      for (final kept in (item.data?['colours'] as List? ?? const []))
        if (kept case {'colour': [final num r, final num g, final num b, ...]})
          BridgeSwatch(
              r: r.toDouble(),
              g: g.toDouble(),
              b: b.toDouble(),
              a: 1,
              name: kept['name'] is String ? kept['name'] as String : '')
    ];

Future<bool> addPresetPalette(LumitState app, LibraryPreset item) async {
  final project = app.project;
  if (project == null) return false;
  final colours = presetColours(item);
  final same = paletteNamed(item.name, palettesIn(project));
  final answer = same == null
      ? null
      : await (app.askSamePalette?.call(item.name) ??
          Future.value(SamePalette.keepBoth));
  if (same != null && answer == null || app.project != project) return false;
  final held = palettesIn(project);
  try {
    project.setProjectPalettes(palettes: [
      for (final p in held)
        answer == SamePalette.replace && p.key == same!.key
            ? p.palette.replacedBy(colours)
            : p.palette,
      if (answer != SamePalette.replace)
        freshPalette(
            same == null ? item.name : nameBeside(item.name, held), colours),
    ]);
  } catch (error) {
    app.postNotice(l10n.paletteNotSaved, error: true, cause: error);
    return false;
  }
  app.notifyDocumentChanged();
  return true;
}

Future<bool> applyLibraryPreset(
  LumitState app,
  LumitUiState ui,
  LibraryPreset item, {
  EffectTarget? target,
  List<EffectTarget>? previewTargets,
  String? path,
  int? frame,
  bool? atEnd,
  Offset? point,
}) async {
  final preview = previewTargets != null;
  if (item.template != null) {
    if (preview) return false;
    await placeTemplateAtPlayhead(app, ui, item.template!.path);
    ui.workspace.usedPreset(item.id);
    return true;
  }
  if (item.kind == PresetKind.palettes) {
    if (preview || target != null || !await addPresetPalette(app, item)) {
      return false;
    }
    ui.workspace.usedPreset(item.id);
    return true;
  }
  final comp = ui.selectedComp;
  if (comp == null) return false;
  if (item.kind == PresetKind.models) {
    if (preview) return false;
    final placed = await asOneImport(app, () async {
      final files = await importLibraryFiles(app, [item.path!]);
      if (files.isEmpty || ui.selectedComp != comp) return false;
      final layers = placeItems(
          app, ui, comp, files.map(ItemReference.footage).toList(),
          frame: frame, row: 0);
      ui.model.refresh();
      ui.selectPlacedLayers(layers);
      return layers.isNotEmpty;
    });
    app.notifyDocumentChanged();
    if (placed) ui.workspace.usedPreset(item.id);
    return placed;
  }
  final at = frame ?? ui.playheadFrame.value;
  final revision = ui.model.heldRevision;
  final expressions = item.kind == PresetKind.expressions
      ? (path == null ? presetChannels(ui) : currentGraphChannels(ui, [path]))
      : const <GraphChannel>[];
  final targets = (previewTargets ??
          (target == null
              ? selectedEffectTargets(ui, ui.selectedLayers.value)
              : [target]))
      .where((t) => compatiblePreset(ui, item, t))
      .toList();
  final data = item.data;
  final place = point ?? const Offset(64, 64);
  try {
    final text = item.file != null
        ? await readEffectPreset(path: item.file!.path)
        : null;
    final intrinsic = text != null && (jsonDecode(text) as Map)['transform_space'] != null;
    final values = <LayerReference, List<BridgeScalar>>{};
    if (data?['values'] case final String text) {
      for (final layer in {
        for (final t in targets) t.layer,
        if (path != null)
          for (final c in currentGraphChannels(ui, [path])) c.entry.layer
      }) {
        values[layer] = await decodePresetValues(
            text: text, at: timeOfFrame(onClock(comp, layer), at));
      }
    }
    final look = item.isTextStyle ? await item.textStyle(comp.getSettings().height) : null;
    final motion = item.animatorFile
        ? await File(item.path!).readAsString()
        : data?['animators'] as String?;
    final animators = <EffectTarget, List<BridgeTextAnimator>>{};
    if (motion != null) {
      for (final t in targets) {
        final art = presetArtwork(ui, t);
        animators[t] = await textAnimatorsFromJson(
            json: motion,
            at: art == null
                ? timeOfFrame(onClock(comp, t.layer), at)
                : timeOfFrame(art.source, art.sourceFrame(at)));
      }
    }
    final regroup = <LayerReference, BridgeCaptionLimits>{};
    if (item.captionWords case final words?) {
      for (final t in targets.where((t) => t.clip == null)) {
        final limits = t.layer.captions()?.limits;
        if (limits != null && limits.words != words) {
          regroup[t.layer] = limits.grouped(words);
        }
      }
      if (regroup.isNotEmpty &&
          !preview &&
          await app.askRegroup?.call(item.name, words) == false) {
        return false;
      }
    }
    if (ui.selectedComp != comp || ui.model.heldRevision != revision) {
      return false;
    }
    var changed = false;
    asOneUndoStep(app.project, () {
      if (item.kind == PresetKind.expressions) {
        changed = putExpression(expressions, data!['code'] as String,
            BridgeExpressionLanguage.values.byName(data['language'] as String));
      } else if (values.isNotEmpty) {
        changed = _applyRows(ui, targets, data!['rows'] as List, values, path);
      } else if (item.composition) {
        comp.pasteGraphBoxes(text: text!, x: place.dx, y: place.dy);
        changed = true;
      } else if (item.kind == PresetKind.transitions) {
        final kind = data!['match'] as String;
        final look = data['look'] as int?;
        final settings = data['settings'] as String?;
        final clips = targets.where((t) => t.clip != null).toList();
        if (clips.isNotEmpty) {
          final p = ui.model.placement(clips.first.clip.toString())!.clip;
          final selected =
              !preview && target == null ? ui.cutOverlap.value : null;
          final here = ui.frameOn(clips.first.layer, at);
          final end = atEnd ??
              (selected?.clip == p.id
                  ? selected!.edge == true
                  : here - p.startFrame > p.endFrame - here);
          final edit = setClipTransition(
              clip: p.id,
              endEdge: end,
              frames: data['frames'] as int? ?? transitionFrames(ui),
              kind: kind,
              settings: settings,
              look: look);
          changed = preview
              ? comp.editSelection(action: edit, revision: revision).result ==
                  BridgeCutResult.done
              : ui.commitClipEdit(edit);
        } else if (targets.length == 2) {
          changed = comp.transitionBetween(
              first: targets.first.layer.internallayerId,
              second: targets.last.layer.internallayerId,
              kind: kind,
              settings: settings,
              look: look);
        }
      } else {
        for (final t in targets) {
          if (item.kind == PresetKind.nodes) {
            t.layer
                .forGraph(t.clip)
                .insertNodeGroup(text: text!, x: place.dx, y: place.dy);
          } else if (motion != null) {
            final art = presetArtwork(ui, t);
            final adding = animators[t]!;
            if (adding.isEmpty) continue;
            if (art == null) {
              if (t.clip != null || !addTextAnimator(t.layer, adding: adding)) {
                continue;
              }
            } else if (art.layer.getText() == null ||
                !art.edit((layer) => addTextAnimator(layer, adding: adding))) {
              continue;
            }
          } else if (text != null) {
            final art =
                item.usesText || intrinsic ? presetArtwork(ui, t) : null;
            if (art == null) {
              t.paste(text, at);
            } else {
              if (!art.edit((layer) => layer.pasteEffects(
                  text: text, atFrame: art.sourceFrame(at)))) {
                continue;
              }
            }
          } else if (look != null) {
            final limits = t.clip == null ? regroup[t.layer] : null;
            if (!_writeLook(ui, t, item, look, limits)) continue;
          } else {
            continue;
          }
          changed = true;
        }
      }
    }, name: item.name);
    if (!changed) {
      if (!preview) app.postNotice(l10n.presetBrowserTarget);
      return false;
    }
    if (preview) return true;
    ui.workspace.usedPreset(item.id);
    ui.model.refresh();
    app.notifyDocumentChanged();
    return true;
  } catch (error) {
    if (!preview) app.postNotice(l10n.presetBrowserFailed, cause: error);
    return false;
  }
}
