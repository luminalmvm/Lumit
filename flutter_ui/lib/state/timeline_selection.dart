import 'package:flutter/foundation.dart';
import 'package:uuid/uuid.dart';

import '../src/rust/api/cut/selection.dart';
import '../src/rust/api/layer.dart';
import 'timeline_update.dart' show TimelinePlacement, TimelinePlacements;

typedef ClipSelection = ({LayerReference layer, UuidValue clip});

class _Field<T> extends ChangeNotifier implements ValueListenable<T> {
  _Field(this.read);
  final T Function() read;
  @override
  T get value => read();
  void changed() => notifyListeners();
}

enum ClipSelectionScope { allTracks, audioTracks, individual }

class TimelineSelection {
  ClipSelectionScope? _scope;
  ClipSelectionScope? get scope => _scope;

  ClipSelection? _primary;
  List<ClipSelection> _pictures = const [];
  Set<String> _ids = const {};
  late final _focus = _Field(() => _primary);
  late final _video = _Field(() => _pictures);
  late final _edit = _Field(() => _ids);
  ValueListenable<ClipSelection?> get focus => _focus;
  ValueListenable<List<ClipSelection>> get pictures => _video;
  ValueListenable<Set<String>> get ids => _edit;

  ClipSelection? get picture =>
      _pictures.singleOrNull == _primary ? _primary : null;

  void replace(List<TimelinePlacement> live, ClipSelection? primary,
      {ClipSelectionScope? scope}) {
    _scope =
        live.isEmpty ? null : scope ?? _scope ?? ClipSelectionScope.allTracks;
    final ordered = [
      for (final p in live)
        if (p.entry.info.kind == BridgeLayerKind.sequence)
          (layer: p.entry.layer, clip: p.clip.id),
    ];
    final at = primary == null ? -1 : ordered.indexOf(primary);
    if (at > 0) ordered.insert(0, ordered.removeAt(at));
    final next = {for (final p in live) p.clip.id.toString()};
    final changedIds = !setEquals(_ids, next);
    final changedFocus = _primary != primary;
    final changedPictures = !listEquals(_pictures, ordered);
    if (changedIds) _ids = Set.unmodifiable(next);
    if (changedPictures) _pictures = List.unmodifiable(ordered);
    _primary = primary;
    if (changedFocus) _focus.changed();
    if (changedPictures) _video.changed();
    if (changedIds) _edit.changed();
  }

  void dispose() {
    _edit.dispose();
    _focus.dispose();
    _video.dispose();
  }
}

class TimelineReplacements {
  final _bySource = <String, BridgeEditCopy>{};

  TimelineReplacements(
      List<BridgeEditCopy> copies, TimelinePlacements live, int frame) {
    final distance = <String, int>{};
    for (final copy in copies) {
      final id = copy.source.toString();
      if (live[id] != null) continue;
      final piece = live[copy.copy.toString()]?.clip;
      if (piece == null) continue;
      final start = piece.startFrame.toInt();
      final end = piece.endFrame.toInt();
      final gap = frame < start
          ? start - frame
          : frame >= end
              ? frame - end + 1
              : 0;
      final current = distance[id];
      if (current == null || gap < current) {
        distance[id] = gap;
        _bySource[id] = copy;
      }
    }
  }

  bool get isEmpty => _bySource.isEmpty;
  bool replaces(String id) => _bySource.containsKey(id);
  String clip(String id) => _bySource[id]?.copy.toString() ?? id;

  String path(String path) {
    if (!path.startsWith('c:')) return path;
    final slash = path.indexOf('/');
    final copy = _bySource[path.substring(2, slash < 0 ? null : slash)];
    if (copy == null) return path;
    final root = 'c:${copy.copy}';
    if (slash < 0) return root;
    final tail = path.substring(slash);
    const effects = '/effects/';
    if (!tail.startsWith(effects)) return '$root$tail';
    final last = tail.indexOf('/', effects.length);
    final end = last < 0 ? tail.length : last;
    final member = tail.substring(effects.length, end);
    final next = member == copy.source.toString()
        ? copy.copy
        : copy.ids
            .where((pair) => pair.$1.toString() == member)
            .firstOrNull
            ?.$2;
    return next == null
        ? '$root$tail'
        : '$root$effects$next${tail.substring(end)}';
  }
}
