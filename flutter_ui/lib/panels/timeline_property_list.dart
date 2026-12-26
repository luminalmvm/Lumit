part of 'timeline_metrics_frb.dart';

typedef NamedReveal = ({String action, Set<String> paths});

class TimelineProperty {
  final int depth;
  final BridgeClip? clip;
  final String? group;
  final String? hint;
  final bool repeated;

  const TimelineProperty(this.depth, {this.clip, this.group, this.hint, this.repeated = false});
}

typedef ClipArtworkReader = ClipArtworkBinding? Function(BridgeLayerEntry, BridgeClip);

LayerRow commonClipProperties(List<({BridgeLayerEntry entry, BridgeClip clip})> clips,
    bool Function(String) isOpen, double rowHeight, ClipArtworkReader read) {
  final list = _TimelinePropertyList()..common(clips, isOpen, read: read);
  final entry = clips.first.entry;
  return LayerRow(entry: entry, id: entry.layer.internallayerId.toString(),
      open: true, layerPropertiesOpen: false, foldRows: list.rows,
      presentation: list.presentation, artwork: list.artwork, openClips: list.openClips, shared: list.shared,
      rowHeight: rowHeight, sequenceExtra: null);
}

class _TimelinePropertyList {
  final List<LayerFoldRow> rows;
  final Map<LayerFoldRow, TimelineProperty> presentation;
  final Map<LayerFoldRow, ClipArtworkBinding> artwork;
  final Set<String> openClips;

  _TimelinePropertyList() : rows = [], presentation = {}, artwork = {}, openClips = {}, shared = {}, _first = {};

  const _TimelinePropertyList.empty()
      : rows = const [], presentation = const {}, artwork = const {}, openClips = const {}, shared = const {}, _first = const {};

  final Map<LayerFoldRow, List<LayerFoldRow>> shared;
  final Map<Object, LayerFoldRow> _first;

  void share(int start, BridgeClip clip) {
    final added = rows.sublist(start);
    rows.length = start;
    final stacks = {for (final row in added.whereType<FoldAnimationRow>()) row.parent};
    for (final row in added) {
      if (stacks.contains(row)) {
        rows.add(row);
        continue;
      }
      final source = artwork[row];
      final key = switch (row) {
        FoldEffectParamRow(:final info, :final param) =>
          (info.name, info.customName, info.nodeGraphComp,
            (source?.info.effects ?? clip.effects)
                .takeWhile((e) => e.id != info.id)
                .where((e) => e.name == info.name && e.customName == info.customName).length,
            param.id, param.kind, param.unit),
        FoldTransformRow(:final group) =>
          (FoldTransformRow, group.axes.map((a) => a.prop.name).join('/')),
        FoldAnimatorValueRow(:final index, :final selector, :final value) =>
          (FoldAnimatorValueRow, index, selector, value),
        FoldVolumeRow(:final clip) when clip != null => FoldVolumeRow,
        FoldRetimeRow() => FoldRetimeRow,
        _ => null,
      };
      if (key != null) {
        final first = _first.putIfAbsent((source != null, key), () => row);
        if (presentation[first]?.clip?.id != clip.id) {
          (shared[first] ??= [first]).add(row);
          continue;
        }
      }
      rows.add(row);
    }
  }

  void common(List<({BridgeLayerEntry entry, BridgeClip clip})> clips,
      bool Function(String) isOpen, {bool heading = false, ClipArtworkReader? read}) {
    final lead = clips.first;
    final path = clipFoldPrefix(lead.clip.id);
    for (final p in clips) {
      openClips.add(clipFoldPrefix(p.clip.id));
    }
    if (heading) {
      rows.add(FoldGroupRow(path: path, label: l10n.effectsSelectedClips(clips.length),
          effectTarget: (layer: lead.entry.layer, clip: lead.clip.id),
          open: true, depth: 1, named: true));
    }
    final groups = <LayerFoldRow, FoldGroupRow>{};
    final candidates = _TimelinePropertyList();
    for (final p in clips) {
      final start = candidates.rows.length;
      final source = read?.call(p.entry, p.clip);
      if (source != null && !source.info.switches.locked) {
        final transform = FoldGroupRow(path: '$path/transform', label: l10n.transformSection,
            open: true, depth: 2);
        for (final row in artworkTimelineRows(source.placement, open: everyFoldPath)
            .whereType<FoldTransformRow>().where((r) => r.depth == 2)) {
          candidates.rows.add(row);
          groups[row] = transform;
          candidates.artwork[row] = source;
          candidates.presentation[row] = TimelineProperty(heading ? 3 : 2, clip: p.clip);
        }
      }
      FoldGroupRow? parent;
      for (final row in clipFoldRows(clip: p.clip, open: everyFoldPath, programmeLayer: p.entry)) {
        if (row is FoldGroupRow && row.depth >= 2) parent = row;
        if (parent == null || row is! FoldTransformRow && row is! FoldEffectParamRow && row is! FoldVolumeRow) continue;
        if (row is FoldEffectParamRow && (row.value is BridgeEffectValue_MaskPath ||
            row.value is BridgeEffectValue_Clip || row.value is BridgeEffectValue_Layer ||
            row.value is BridgeEffectValue_Gradient)) {
          continue;
        }
        candidates.rows.add(row);
        groups[row] = parent;
        candidates.presentation[row] = TimelineProperty(heading ? 3 : 2, clip: p.clip);
      }
      candidates.share(start, p.clip);
    }
    FoldGroupRow? last;
    for (final row in candidates.rows) {
      final members = candidates.shared[row] ?? [row];
      if (members.length != clips.length) continue;
      final group = groups[row]!;
      final section = '${group.path}/selection';
      if (last != group) {
        rows.add(FoldGroupRow(path: section, label: group.label, named: group.named,
            open: isOpen(section), depth: heading ? 2 : 1));
        last = group;
      }
      if (!isOpen(section)) continue;
      rows.add(row);
      shared[row] = members;
      for (final part in members) {
        presentation[part] = candidates.presentation[part]!;
        if (candidates.artwork[part] case final binding?) artwork[part] = binding;
      }
    }
  }

  void heading(FoldGroupRow row, BridgeClip clip, bool repeated) {
    rows.add(row);
    presentation[row] = TimelineProperty(1, clip: clip, repeated: repeated);
  }

  void append(List<LayerFoldRow> source, RevealFilter? filter, String owner,
      {String? action, BridgeClip? clip, ClipArtworkBinding? binding,
      bool indented = false}) {
    if (source.isEmpty) return;
    if (binding != null) {
      for (final row in source) {
        artwork[row] = binding;
      }
    }
    if (filter == null || action == 'reveal.effects' || action == 'reveal.masks') {
      rows.addAll(source);
      if (binding != null) {
        for (final row in source) {
          presentation[row] = TimelineProperty(row.depth + 1);
        }
      }
      return;
    }

    final parents = <LayerFoldRow>[];
    final instances = <String, Map<Object, int>>{};
    final names = <LayerFoldRow, ({String? group, String label})>{};
    final owners = <LayerFoldRow, Object>{};
    for (final row in source) {
      final name = foldRowName(row);
      if (name == null) continue;
      names[row] = name;
      final group = name.group;
      if (group == null || group.isEmpty) continue;
      final instance = switch (row) {
        FoldEffectParamRow(:final info) when clip == null ||
            (info.id != clip.id && info.id != clip.transformEffect) => info.id,
        FoldAnimatorValueRow(:final index, :final selector) => (index, selector),
        FoldMaskValueRow(:final mask) => mask.id,
        FoldPuppetValueRow(:final pin) => pin.id,
        FoldShapeValueRow(:final modifier, :final item) => modifier?.id ?? item?.id,
        FoldStrokeValueRow(:final stroke) => stroke.id,
        _ => null,
      };
      if (instance == null) continue;
      owners[row] = instance;
      final siblings = instances[group] ??= {};
      siblings[instance] ??= siblings.length + 1;
    }
    for (final (i, row) in source.indexed) {
      if (row is FoldAnimationRow) {
        final parent = presentation[row.parent]!;
        presentation[row] = TimelineProperty(
            parent.depth + row.depth - row.parent.depth, clip: parent.clip);
        rows.add(row);
        continue;
      }
      while (parents.isNotEmpty && parents.last.depth >= row.depth) {
        parents.removeLast();
      }
      if (i + 1 < source.length && source[i + 1].depth > row.depth &&
          source[i + 1] is! FoldExpressionRow && source[i + 1] is! FoldAnimationRow) {
        parents.add(row);
        continue;
      }
      final name = names[row];
      final instance = owners[row];
      final siblings = instances[name?.group];
      final group = instance == null ? null :
          siblings != null && siblings.length > 1
              ? '${siblings[instance]}. ${name?.group}' : name?.group;
      final trail = <String>[
        owner,
        for (final parent in parents)
          if (parent is FoldGroupRow && (group == null || parent.label != name?.group)) parent.label,
        if (group != null) group,
        if (name != null) name.label,
      ];
      presentation[row] = TimelineProperty(indented ? 2 : 1,
          clip: indented ? null : clip, group: group, hint: trail.join('  ›  '));
      rows.add(row);
    }
  }
}
