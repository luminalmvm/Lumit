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

class _TimelinePropertyList {
  final List<LayerFoldRow> rows;
  final Map<LayerFoldRow, TimelineProperty> presentation;
  final Map<LayerFoldRow, ClipArtworkBinding> artwork;
  final Set<String> openClips;

  _TimelinePropertyList() : rows = [], presentation = {}, artwork = {}, openClips = {};

  const _TimelinePropertyList.empty()
      : rows = const [], presentation = const {}, artwork = const {}, openClips = const {};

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
      while (parents.isNotEmpty && parents.last.depth >= row.depth) {
        parents.removeLast();
      }
      if (i + 1 < source.length && source[i + 1].depth > row.depth &&
          source[i + 1] is! FoldExpressionRow) {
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
