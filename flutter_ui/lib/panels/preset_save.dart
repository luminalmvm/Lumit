// Save preset: a name, and which parts of the layer go in it, into the preset
// library where Effects & presets lists it.
//
// Only a part the layer actually has is offered. The ticks are remembered from
// last time. The engine hands back the text and Dart writes it, as ever.

import '../state/text_documents.dart';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../shell/settings_account.dart' show askBefore;
import '../shell/theme_name_dialog.dart' show askThemeName;
import '../state/file_dialogs.dart';
import '../state/effect_target.dart';
import '../state/workspace.dart';
import '../widgets/controls.dart';
import 'preset_library.dart' show PresetHistory;

/// Save [layer] as a `.lumfx` in the preset library, asking for a name and,
/// where there's a choice, which parts. [picker] names a file instead, for a
/// test. Returns whether a file was written.
Future<bool> saveLayerPreset(
  BuildContext context,
  LumitUiState ui,
  LayerReference layer, {
  Future<String?> Function(String suggested)? picker,
}) async {
  final target = selectedEffectTargets(ui, [layer])
      .where((t)=>t.layer.internallayerId==layer.internallayerId).firstOrNull;
  final clipId=layer.graphClip??target?.clip;
  final owner=layer.forGraph(clipId);
  final info=ui.model.byId(layer.internallayerId,placement:clipId!=null)?.info;
  final ids=[
    if(clipId==null)
      for(final e in info?.effects??const <BridgeEffectInstanceInfo>[]) e.id
    else
      for(final e in owner.graphTarget.appliedInstances()) e.id(),
  ];
  final hasEffects = ids.isNotEmpty;
  final hasAnimators = clipId==null && (info?.textAnimators.isNotEmpty ?? false);
  var hasKeys = false;
  if(clipId!=null){
    final token=Object();
    ui.model.showControls(token,{clipId});
    try{
      final transform=ui.model.placement(clipId.toString())?.clip.placementTransform?.transform;
      if(transform!=null){
        hasKeys=[transform.anchorX,transform.anchorY,transform.positionX,transform.positionY,
          transform.scaleX,transform.scaleY,transform.rotation,transform.opacity].any((s)=>s is! BridgeScalar_Static);
      }
    }finally{
      ui.model.showControls(token,{});
    }
  }else{
    hasKeys = layer.revealGroups(kind: BridgeRevealKind.animated).transform;
  }
  if(!hasEffects&&!hasKeys&&!hasAnimators)return false;
  final ws = ui.workspace;
  final choice =
      (hasEffects ? 1 : 0) + (hasKeys ? 1 : 0) + (hasAnimators ? 1 : 0) > 1;
  var effects = true, keys = hasKeys, animators = hasAnimators;
  final String? path;
  if (picker != null) {
    if (choice) {
      final asked = await _ask(context, ws, null,
          hasEffects: hasEffects, hasKeys: hasKeys, hasAnimators: hasAnimators);
      if (asked == null) return false;
      (_, effects, keys, animators) = asked;
    }
    path = await picker('preset.lumfx');
  } else {
    final asked = await _ask(context, ws, clipId==null?info?.name ?? '':ui.graphSourceName(owner),
        hasEffects: hasEffects && choice,
        hasKeys: hasKeys && choice,
        hasAnimators: hasAnimators && choice);
    if (asked == null || !context.mounted) return false;
    final String named;
    (named, effects, keys, animators) = asked;
    if (!choice) (effects, keys, animators) = (true, hasKeys, hasAnimators);
    path = await presetPathFor(context, named);
  }
  if (path == null) return false;
  final name = path.split(RegExp(r'[/\\]')).last.replaceAll('.lumfx', '');
  try {
    writeWhole(File(path), owner.savePresetParts(
      name: name,
      effects: effects ? ids : const [],
      transformKeys: keys,
      textAnimators: animators,
    ));
  } catch (error) {
    // A folder that will not take the file, or a layer that went away under the
    // open dialogue. The document is untouched either way.
    if (context.mounted) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(l10n.particleSaveFailed, error: true, cause: error);
    }
    return false;
  }
  ui.presetsChanged.value++;
  return true;
}

/// Whether [preset] is the user's own, and so theirs to rename or delete.
/// The ones that come with Lumit are kept outside the library.
bool isOwnPreset(BridgePresetInfo preset) {
  final library = presetsDirPath();
  return library != null &&
      preset.path.toLowerCase().startsWith(library.toLowerCase());
}

Future<void> renamePreset(
    BuildContext context, LumitUiState ui, BridgePresetInfo preset) async {
  final name = await askThemeName(context,
      title: l10n.rename, suggested: preset.name, confirm: l10n.rename);
  if (name == null || name == preset.name || !context.mounted) return;
  final from = File(preset.path);
  final stem = name.replaceAll(RegExp(r'[/\\:*?"<>|]'), '-');
  final app = Provider.of<LumitState>(context, listen: false);
  final renamed = await renamePresetFile(ui.workspace, preset.path,
      '${from.parent.path}${Platform.pathSeparator}$stem.lumfx',
      from: preset.name, to: name);
  if (!renamed) {
    app.postNotice(l10n.libraryNotRenamed(preset.name), error: true);
  }
  ui.presetsChanged.value++;
}

/// Move the preset file at [path] to [target] and call it [to] inside, with
/// its favourite star following it. False when [target] is taken or the file
/// will not read, and nothing changes.
Future<bool> renamePresetFile(Workspace workspace, String path, String target,
    {required String from, required String to}) async {
  // A change of case only names the same file on Windows and macOS.
  final sameFile = target != path && target.toLowerCase() == path.toLowerCase();
  try {
    if (!sameFile && File(target).existsSync()) {
      throw const FileSystemException();
    }
    final document =
        jsonDecode(await File(path).readAsString()) as Map<String, dynamic>;
    document['name'] = to;
    final text = const JsonEncoder.withIndent('  ').convert(document);
    if (sameFile) {
      writeWhole(File(path), text);
      await File(path).rename(target);
    } else {
      writeWhole(File(target), text);
      await File(path).delete();
    }
    final picture = presetPicture(path);
    if (picture.existsSync()) {
      await picture.rename(presetPicture(target).path);
    }
  } catch (_) {
    return false;
  }
  if (switch (path.substring(path.lastIndexOf('.')).toLowerCase()) {
    '.lumfx' => 'preset',
    '.lumgrp' => 'node',
    '.lumngrp' => 'graph',
    _ => null,
  } case final kind?) {
    workspace.renamedPreset('$kind:$from', '$kind:$to');
  }
  return true;
}

File presetPicture(String preset) =>
    File(preset.replaceFirst(RegExp(r'\.[^.\\/]*$'), '.jpg'));

Future<void> deletePreset(
    BuildContext context, LumitUiState ui, BridgePresetInfo preset) async {
  final app = Provider.of<LumitState>(context, listen: false);
  if (!await askBefore(
      context, l10n.presetDeleteQuestion(preset.name), l10n.delete)) {
    return;
  }
  try {
    File(preset.path).deleteSync();
  } catch (error) {
    app.postNotice(l10n.libraryNotDeleted(preset.name), error: true, cause: error);
    return;
  }
  if (ui.workspace.isFavouriteEffect('preset:${preset.name}')) {
    ui.workspace.toggleFavouriteEffect('preset:${preset.name}');
  }
  try {
    final picture = presetPicture(preset.path);
    if (picture.existsSync()) picture.deleteSync();
  } catch (_) {}
  ui.presetsChanged.value++;
}

Widget presetMoveToRow({
  BridgePresetInfo? preset,
  String? currentGroup,
  VoidCallback? onNewGroup,
  required List<String> groups,
  required VoidCallback closeParent,
  required void Function(String group) onMove,
  double indent = 18,
}) =>
    SubmenuRow(
      key: const ValueKey('preset-move-to'),
      closeParent: closeParent,
      submenu: (dismiss) => FloatSurface(
        width: 220,
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxHeight: 400),
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                if(onNewGroup!=null) MenuRow(onPressed:(){dismiss();onNewGroup();},child:MenuLabel(l10n.presetNewGroup)),
                for (final group in ['', ...groups])
                  MenuRow(
                    key: ValueKey<String>('preset-move-to-$group'),
                    selected: group == (currentGroup ?? preset?.group),
                    onPressed: () {
                      dismiss();
                      onMove(group);
                    },
                    child: Padding(
                      padding: EdgeInsetsDirectional.only(
                          start: '/'.allMatches(group).length * indent),
                      child: Text(
                          group.isEmpty
                              ? l10n.savedPresets
                              : group.substring(group.lastIndexOf('/') + 1),
                          overflow: TextOverflow.ellipsis),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
      child: MenuLabel(l10n.presetMoveTo),
    );

/// Where a preset called [name] goes in the library, asking first before one
/// of that name is written over. Null when that was refused, or there is no
/// library and the system's Save dialogue was closed.
Future<String?> presetPathFor(BuildContext context, String name,
    {String extension = 'lumfx', bool material = false}) async {
  final library = presetsDirPath();
  if (library == null) {
    return pickPresetSaveLocation('$name.$extension', material: material);
  }
  final stem = name.replaceAll(RegExp(r'[/\\:*?"<>|]'), '-');
  final file = File('$library${Platform.pathSeparator}$stem.$extension');
  if (file.existsSync() &&
      !await askBefore(
          context, l10n.presetReplace(name), l10n.gradeLookReplaceYes)) {
    return null;
  }
  return file.path;
}

Future<String?> askPresetName(
        BuildContext context, Workspace ws, String suggested) async =>
    (await _ask(context, ws, suggested,
            hasEffects: false, hasKeys: false, hasAnimators: false))
        ?.$1;

/// The name, when [suggested] asks for one, and the three ticks, or null when
/// the window was closed. A part the layer has none of isn't drawn, and at
/// least one tick has to stay on while any is drawn.
Future<(String, bool, bool, bool)?> _ask(
  BuildContext context,
  Workspace ws,
  String? suggested, {
  required bool hasEffects,
  required bool hasKeys,
  required bool hasAnimators,
}) async {
  final answer = await _chooseParts(context, l10n.presetSaveTitle, suggested, {
    if (hasEffects) 'effects': (l10n.presetPartEffects, ws.presetSaveEffects),
    if (hasKeys) 'keys': (l10n.presetPartTransformKeys, ws.presetSaveKeys),
    if (hasAnimators) 'animators': (l10n.presetPartTextAnimators, ws.presetSaveAnimators),
  });
  if (answer == null) return null;
  final (name, selected) = answer;
  final effects = selected.contains('effects');
  final keys = selected.contains('keys');
  final animators = selected.contains('animators');
  if (hasEffects || hasKeys || hasAnimators) {
    ws.setPresetSaveParts(
      effects: hasEffects ? effects : ws.presetSaveEffects,
      keys: hasKeys ? keys : ws.presetSaveKeys,
      animators: hasAnimators ? animators : ws.presetSaveAnimators,
    );
  }
  return (name, effects, keys, animators);
}

Future<({String name, bool appearance, bool animators, bool placement})?>
    askTextStyleParts(BuildContext context) async {
  final answer = await _chooseParts(context, l10n.captionsSaveStyleTitle, '', {
    'appearance': (l10n.presetPartAppearance, true),
    'animators': (l10n.textAnimatorsSection, true),
    'placement': (l10n.transformSection, true),
  });
  if (answer == null) return null;
  final (name, selected) = answer;
  return (
    name: name,
    appearance: selected.contains('appearance'),
    animators: selected.contains('animators'),
    placement: selected.contains('placement'),
  );
}

Future<(String, Set<String>)?> _chooseParts(
  BuildContext context,
  String title,
  String? suggested,
  Map<String, (String, bool)> parts,
) async {
  final selected = {for (final part in parts.entries) if (part.value.$2) part.key};
  final name = TextEditingController(text: suggested ?? '');
  name.selection =
      TextSelection(baseOffset: 0, extentOffset: name.text.length);
  final asked = await showLumitModal<(String, Set<String>)>(
    context: context,
    builder: (close) => ListenableBuilder(
      listenable: name,
      builder: (_, __) => StatefulBuilder(builder: (context, set) {
      final t = ThemeScope.of(context).theme;
      final ok = (parts.isEmpty || selected.isNotEmpty) &&
          (suggested == null || name.text.trim().isNotEmpty);
      void save() {
        if (ok) close((name.text.trim(), selected));
      }

      return dialogEnter(
        onEnter: save,
        child: DialogFrame(
          width: 320,
          children: [
            dialogTitleBar(t,
                title: title,
                onClose: () => close(null),
                keyPrefix: 'preset-save'),
            Padding(
              padding: dialogBodyPadding,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                mainAxisSize: MainAxisSize.min,
                children: [
                  if (suggested != null)
                    dialogRow(
                      t,
                      l10n.name,
                      HouseTextField(
                        key: const ValueKey('preset-save-name'),
                        controller: name,
                        autofocus: true,
                        width: double.infinity,
                        onSubmitted: (_) => save(),
                      ),
                      labelColumn: 48,
                    ),
                  if (suggested != null && parts.isNotEmpty)
                    const SizedBox(height: 8),
                  for (final part in parts.entries)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 3),
                      child: HouseCheckbox(
                        key: ValueKey('preset-part-${part.key}'),
                        value: selected.contains(part.key),
                        label: part.value.$1,
                        onChanged: (v) => set(() {
                          if (v) {
                            selected.add(part.key);
                          } else {
                            selected.remove(part.key);
                          }
                        }),
                      ),
                    ),
                ],
              ),
            ),
            dialogFooter(
              t,
              keyPrefix: 'preset-save',
              actions: [
                HouseButton(
                  key: const ValueKey('preset-save-cancel'),
                  onPressed: () => close(null),
                  child: Text(l10n.cancel),
                ),
                HouseButton(
                  key: const ValueKey('preset-save-ok'),
                  primary: true,
                  onPressed: ok ? save : null,
                  child: Text(l10n.save),
                ),
              ],
            ),
          ],
        ),
      );
    })),
  );
  name.dispose();
  return asked;
}

Future<void> saveBuiltInTransform(BuildContext context,LayerReference target) async {
  final ui=context.read<LumitUiState>();
  final app=context.read<LumitState>();
  final name=await askPresetName(context,ui.workspace,l10n.transformSection);
  if(name==null||!context.mounted)return;
  final path=await presetPathFor(context,name);
  if(path==null)return;
  try {
    final text=target.saveTransformPreset(name:path.split(RegExp(r'[/\\]')).last.replaceAll('.lumfx',''));
    writeWhole(File(path),text);
    ui.presetsChanged.value++;
  } catch (error) {
    app.postNotice(l10n.particleSaveFailed,error:true, cause: error);
  }
}
