import 'dart:convert';
import 'dart:io';
import '../src/rust/api/clip_edits.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/library.dart';
import '../src/rust/api/presets.dart';
import '../src/rust/api/presets/models.dart';
import '../src/rust/api/template/library.dart';
import '../state/ui_state.dart';
import '../state/workspace.dart';
import '../l10n/strings.dart';
import '../l10n/engine_labels.dart';
import '../icons/lumit_icons.dart';
import 'cut_kinds.dart';
import 'expression_starters.dart';
import 'caption_styles.dart';
import 'text_animator_tools.dart' show animatorPresetsDir;
import 'graph_groups.dart' show savedGroupsChanged;

enum PresetKind {
  generators,
  effects,
  animation,
  text,
  expressions,
  nodes,
  transitions,
  colour,
  palettes,
  audio,
  models;

  String get title => switch (this) {
        effects => l10n.tabEffectsAndPresets,
        animation => l10n.fxAnimation,
        text => l10n.fxText,
        expressions => l10n.panelExpressions,
        nodes => l10n.workspaceNodes,
        transitions => l10n.presetBrowserTransitions,
        colour => l10n.fxColour,
        palettes => l10n.panelPalettes,
        audio => l10n.fxAudio,
        generators => l10n.presetGenerators,
        models => l10n.presetModels,
      };

  String get icon => switch (this) {
        effects => LumitIcons.effectsSwitch,
        animation => LumitIcons.addKey,
        text => LumitIcons.text,
        expressions => LumitIcons.graph,
        nodes => LumitIcons.nodes,
        transitions => LumitIcons.play,
        colour => LumitIcons.colourSpace,
        palettes => LumitIcons.colourSpace,
        audio => LumitIcons.audio,
        generators => LumitIcons.composition,
        models => LumitIcons.threeD,
      };
}

class LibraryPreset {
  final String name, id, group;
  final PresetKind kind;
  final bool builtIn, composition;
  final BridgePresetInfo? file;
  final BridgeLibraryTemplate? template;
  final Map<String, dynamic>? data;
  final String? path;
  const LibraryPreset(this.name, this.id, this.kind,
      {this.group = '',
      this.file,
      this.template,
      this.builtIn = false,
      this.composition = false,
      this.data,
      this.path});

  factory LibraryPreset.effect(BridgePresetInfo fx, {bool stock = false}) {
    final kind = fx.audioOnly == true
        ? PresetKind.audio
        : fx.group.split('/').first == 'Looks'
            ? PresetKind.colour
            : fx.hasAnimators == true
                ? PresetKind.text
                : fx.keyed
                    ? PresetKind.animation
                    : PresetKind.effects;
    return LibraryPreset(fx.name, 'preset:${fx.name}', kind,
        group: fx.group, file: fx, path: fx.path, builtIn: stock);
  }

  bool get animatorFile => id.startsWith('animator:');
  bool matches(String needle) =>
      needle.isEmpty ||
      [
        name,
        kind.title,
        group,
        if (template != null) ...template!.controls,
        if (kind == PresetKind.expressions) data?['code'] as String? ?? ''
      ].any((s) => s.toLowerCase().contains(needle));

  String folder(Workspace ws) =>
      ws.presetBrowser['folder:$id'] as String? ?? group;
  bool starred(Workspace ws) => ws.isFavouriteEffect(id);
}

extension PresetHistory on Workspace {
  List<String> get modelFolders =>
      (presetBrowser['modelFolders'] as List? ?? const [])
          .whereType<String>()
          .toList();

  Map<String, String> get modelRoots {
    final roots = <String, String>{};
    for (final folder in modelFolders) {
      final leaf = folder
          .split(Platform.pathSeparator)
          .lastWhere((part) => part.isNotEmpty, orElse: () => folder);
      var name = leaf;
      for (var i = 2; roots.containsKey(name); i++) {
        name = '$leaf ($i)';
      }
      roots[name] = folder;
    }
    return roots;
  }

  void setModelFolders(List<String> folders) {
    presetBrowser['modelFolders'] = folders;
    settingsChanged();
  }

  List<String> get recentPresets =>
      (presetBrowser['recent'] as List? ?? const [])
          .whereType<String>()
          .toList();
  void usedPreset(String key) {
    final recent = recentPresets
      ..remove(key)
      ..insert(0, key);
    presetBrowser['recent'] = recent.take(32).toList();
    settingsChanged();
  }

  void renamedPreset(String from, String to) {
    if (from == to) return;
    if (presetBrowser.remove('folder:$from') case final folder?) {
      presetBrowser['folder:$to'] = folder;
    }
    if (favouriteEffects.remove(from)) favouriteEffects.add(to);
    presetBrowser['recent'] = [
      for (final key in recentPresets) key == from ? to : key
    ];
    settingsChanged();
  }

  void putPreset(String key, String folder) {
    presetBrowser['folder:$key'] = folder;
    settingsChanged();
  }
}

class PresetLibrary {
  final BridgePresetIndex index;
  final List<LibraryPreset> disk;
  const PresetLibrary(this.index, this.disk);

  static final _cache =
      Expando<({int presets, int groups, Future<PresetLibrary> library})>();
  static Future<PresetLibrary> read(LumitUiState ui, {bool refresh = false}) {
    final presets = ui.presetsChanged.value;
    final groups = savedGroupsChanged.value;
    final held = _cache[ui];
    if (!refresh &&
        held != null &&
        held.presets == presets &&
        held.groups == groups) {
      return held.library;
    }
    final library = _read();
    _cache[ui] = (presets: presets, groups: groups, library: library);
    return library;
  }

  static Future<PresetLibrary> _read() async {
    final index = await presetIndex();
    final root = index.root;
    final entries = <LibraryPreset>[];
    for (final fx in index.effects) {
      entries.add(LibraryPreset.effect(fx,
          stock: root == null ||
              !fx.path.startsWith(root + Platform.pathSeparator)));
    }
    for (final (nodes, comp) in [(index.nodes, false), (index.graphs, true)]) {
      for (final n in nodes) {
        entries.add(LibraryPreset(
            n.name, (comp ? 'graph:' : 'node:') + n.name, PresetKind.nodes,
            group: n.group, file: n, path: n.path, composition: comp));
      }
    }
    for (final t in index.templates) {
      entries.add(LibraryPreset(
          t.name, 'template:${t.id}', PresetKind.generators,
          group: t.group, template: t, path: t.path));
    }
    final animators = animatorPresetsDir();
    if (animators != null && await animators.exists()) {
      try {
        await for (final f in animators.list(followLinks: false)) {
          if (f is! File || !f.path.toLowerCase().endsWith('.json')) continue;
          final leaf = f.uri.pathSegments.last;
          final name = leaf.substring(0, leaf.length - 5);
          entries.add(LibraryPreset(name, 'animator:$name', PresetKind.text,
              path: f.path));
        }
      } on FileSystemException {
        entries.removeWhere((p) => p.animatorFile);
      }
    }
    if (root != null) {
      for (final group in ['', ...index.groups]) {
        try {
          final dir = Directory(group.isEmpty ? root : '$root/$group');
          if (!await dir.exists()) continue;
          await for (final f in dir.list(followLinks: false)) {
            if (f is! File || !f.path.toLowerCase().endsWith('.lumprop')) {
              continue;
            }
            try {
              final map =
                  jsonDecode(await f.readAsString()) as Map<String, dynamic>;
              final kind = PresetKind.values.byName(map['kind'] as String);
              if (map['version'] != 1 ||
                  !{
                    PresetKind.animation,
                    PresetKind.expressions,
                    PresetKind.text,
                    PresetKind.transitions,
                    PresetKind.palettes
                  }.contains(kind)) {
                continue;
              }
              if (kind == PresetKind.text &&
                  map['animators'] is! String &&
                  map['style']?['look'] is! Map) {
                continue;
              }
              if (kind == PresetKind.expressions &&
                  (map['language'] is! String || map['code'] is! String)) {
                continue;
              }
              if (kind == PresetKind.animation &&
                  (map['rows'] is! List || map['values'] is! String)) {
                continue;
              }
              if (kind == PresetKind.palettes && map['colours'] is! List) {
                continue;
              }
              if (kind == PresetKind.transitions && map['match'] is! String) {
                continue;
              }
              final name = map['name'] as String;
              entries.add(LibraryPreset(name, 'item:${map['id']}', kind,
                  group: group, data: map, path: f.path));
            } catch (_) {}
          }
        } on FileSystemException {
          continue;
        }
      }
    }
    return PresetLibrary(index, entries);
  }

  static final _models = <String, List<BridgeLibraryModel>>{};

  static Future<void> listModels(Workspace ws, {bool again = false}) async {
    for (final folder in ws.modelFolders) {
      if (!again && _models.containsKey(folder)) continue;
      _models[folder] = await libraryModels(folder: folder);
    }
  }

  List<LibraryPreset> items(Workspace ws) {
    final all = <LibraryPreset>[
      ...disk,
      for (final MapEntry(key: root, value: folder) in ws.modelRoots.entries)
        for (final model in _models[folder] ?? const <BridgeLibraryModel>[])
          LibraryPreset(model.name, 'model:${model.path}', PresetKind.models,
              group: model.group.isEmpty ? root : '$root/${model.group}',
              builtIn: true,
              path: model.path),
      for (final (id, name, code) in expressionStarters)
        if (!ws.savedExpressions.containsKey(name))
          LibraryPreset(name, 'starter:$id', PresetKind.expressions,
              builtIn: true,
              data: {
                'code': code,
                'language': BridgeExpressionLanguage.javaScript.name
              }),
      for (final e in ws.savedExpressions.entries)
        LibraryPreset(e.key, 'expression:${e.key}', PresetKind.expressions,
            data: {
              'code': e.value,
              'language': ws.savedExpressionLanguage(e.key).name
            }),
      for (final s in ws.captionStyles)
        if (s['name'] case final String name)
          LibraryPreset(name, 'style:$name', PresetKind.text,
              data: {'style': s}),
      for (final c in CaptionStyle.values)
        LibraryPreset(c.title, 'caption:${c.name}', PresetKind.text,
            builtIn: true, data: {'caption': c.name}),
      for (final t in transitionKinds) ...transitionItems(t),
    ];
    return all;
  }

  static Iterable<LibraryPreset> transitionItems(BridgeTransitionKind kind) sync* {
    for (var i = 0; i < kind.looks.length || i == 0; i++) {
      final look = kind.looks.length > 1 ? i : null;
      final name = look == null ? kindLabel(kind) : engineLabel(kind.looks[i]);
      yield LibraryPreset(
          name, 'transition:${kind.matchName}:$i', PresetKind.transitions,
          group: look == null ? '' : engineLabel(kind.label),
          builtIn: true,
          data: {'match': kind.matchName, 'look': look});
    }
  }
}

String presetFileName(String name) =>
    name.trim().replaceAll(RegExp(r'[\\/:*?"<>|\x00-\x1f]'), '_');

Future<void> exportPresetPack(
    Workspace workspace, List<LibraryPreset> items, String file) async {
  if (items.isEmpty || items.any((item) => item.builtIn)) return;
  final tmp = await Directory.systemTemp.createTemp('lumit-presets-');
  try {
    final contents = <BridgeLibraryPackItem>[];
    final names = <String>{};
    for (final p in items) {
      final folder = p.folder(workspace);
      final prefix = folder.isEmpty ? '' : '$folder/';
      final source = p.animatorFile ? null : p.path;
      final leaf = source == null
          ? '${presetFileName(p.name)}.lumprop'
          : File(source).uri.pathSegments.last;
      var name = leaf;
      var suffix = 1;
      while (!names.add((prefix + name).toLowerCase())) {
        name = '${suffix++}-$leaf';
      }
      var path = source;
      if (path == null) {
        final out = File('${tmp.path}/${contents.length}.lumprop');
        await out.writeAsString(jsonEncode({
          'version': 1,
          'kind': p.kind.name,
          'id': p.id,
          'name': p.name,
          ...?p.data,
          if (p.animatorFile) 'animators': await File(p.path!).readAsString()
        }));
        path = out.path;
      }
      contents.add(BridgeLibraryPackItem(
          kind: p.template != null ? 'templates' : 'presets',
          path: path,
          name: prefix + name));
    }
    await libraryPack(items: contents, out: file);
  } finally {
    await tmp.delete(recursive: true);
  }
}
