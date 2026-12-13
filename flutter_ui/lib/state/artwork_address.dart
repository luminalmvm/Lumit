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
  UuidValue local(UuidValue stable) => _local[stable] ?? stable;

  Map<UuidValue, UuidValue> to(ArtworkMembers copy) => identical(copy, this)
      ? const {}
      : {for (final e in copy._local.entries) local(e.key): e.value};

  static Map<String, String> _keys(Map<UuidValue, UuidValue> ids) =>
      {for (final e in ids.entries) e.key.toString(): e.value.toString()};

  static String _member(String row, Map<String, String> names) {
    if (names.isEmpty) return row;
    final start = row.indexOf('/') + 1;
    if (start == 0) return row;
    final last = row.indexOf('/', start);
    final end = last < 0 ? row.length : last;
    final id = names[row.substring(start, end)];
    return id == null ? row : row.replaceRange(start, end, id);
  }

  String localRow(String row) => _member(row, _toLocal);
  String stableRow(String row) => _member(row, _toStable);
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

  void remember(UuidValue project, UuidValue source, UuidValue copy,
      Iterable<(UuidValue, UuidValue)> ids) {
    if (project != _project) {
      _sources.clear();
      _project = project;
    }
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
