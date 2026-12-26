import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import 'timeline_selection.dart';

class ArtworkMembers {
  final Map<UuidValue, UuidValue> _stable;
  late final _local = {for (final e in _stable.entries) e.value: e.key};
  late final _toStable = _keys(_stable);
  late final _toLocal = _keys(_local);

  ArtworkMembers(this._stable);

  static final original = ArtworkMembers(const {});

  UuidValue stable(UuidValue local) => _stable[local] ?? local;
  UuidValue? copied(ArtworkMembers copy, UuidValue id) =>
      copy._local[stable(id)];

  Map<UuidValue, UuidValue> to(ArtworkMembers copy) {
    if (identical(copy, this)) return const {};
    if (_stable.isEmpty) return copy._local;
    return {for (final e in copy._local.entries) (_local[e.key] ?? e.key): e.value};
  }

  static Map<String, String> _keys(Map<UuidValue, UuidValue> ids) =>
      {for (final e in ids.entries) e.key.toString(): e.value.toString()};

  String localRow(String row) => remapRowMember(row, _toLocal);
  String stableRow(String row) => remapRowMember(row, _toStable);
}

class ArtworkAddress {
  final ClipSelection placement;
  final LayerReference source;
  final ArtworkMembers members;

  ArtworkAddress(this.placement, this.source, this.members);

  late final root = 'c:${placement.clip}/artwork';
  late final _layer = source.internallayerId.toString();

  static String? clipOf(String path) {
    if (!path.startsWith('c:')) return null;
    final slash = path.indexOf('/', 2);
    return slash > 2 && path.startsWith('/artwork/', slash)
        ? path.substring(2, slash)
        : null;
  }

  String programme(String layerPath) {
    final cut = layerPath.indexOf('/');
    if (cut < 0) return root;
    return '$root/${members.stableRow(layerPath.substring(cut + 1))}';
  }

  String localPath(String path) {
    if (path == root) return _layer;
    if (!path.startsWith('$root/')) return path;
    return '$_layer/${members.localRow(path.substring(root.length + 1))}';
  }
}

class ArtworkCopies {
  final _sources = <UuidValue, ArtworkMembers>{};
  UuidValue? _project;

  ArtworkMembers of(LayerReference layer) => layer.internalprojectId == _project
      ? _sources[layer.internalcompId] ?? ArtworkMembers.original
      : ArtworkMembers.original;

  void bind(UuidValue? project) {
    if (project == _project) return;
    _sources.clear();
    _project = project;
  }

  void remember(UuidValue project, UuidValue source, UuidValue copy,
      Iterable<(UuidValue, UuidValue)> ids) {
    bind(project);
    final before = _sources[source] ?? ArtworkMembers.original;
    _sources[copy] = ArtworkMembers(
        {for (final (old, next) in ids) next: before.stable(old)});
  }

  void discard(LayerReference copy) {
    if (copy.internalprojectId == _project) {
      _sources.remove(copy.internalcompId);
    }
  }
}
