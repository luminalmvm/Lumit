import 'package:flutter/foundation.dart';

class AnimationTargets extends ChangeNotifier {
  final _byOwner = <String, Map<String, String>>{};

  String _owner(String path) {
    final slash = path.indexOf('/');
    return slash < 0 ? path : path.substring(0, slash);
  }

  String? operator [](String property) => _byOwner[_owner(property)]?[property];

  void focus(String path) {
    final split = path.lastIndexOf('/lane/');
    final owner = _owner(path);
    if (split < 0) {
      final lanes = _byOwner[owner];
      if (lanes == null || lanes.remove(path) == null) return;
      if (lanes.isEmpty) _byOwner.remove(owner);
    } else {
      final property = path.substring(0, split);
      final id = path.substring(split + 6).split('/').first;
      final lanes = _byOwner[owner] ??= {};
      if (lanes[property] == id) return;
      lanes[property] = id;
    }
    notifyListeners();
  }

  Iterable<MapEntry<String, String>> _under(String path) {
    final owner = _owner(path);
    final entries =
        _byOwner[owner]?.entries ?? const <MapEntry<String, String>>[];
    return path == owner
        ? entries
        : entries.where((e) => e.key.startsWith('$path/'));
  }

  Iterable<String> under(String path) =>
      _under(path).map((e) => '${e.key}/lane/${e.value}/value');

  String? within(String owner, Iterable<String> ids) {
    final entries = _under(owner);
    for (final entry in entries) {
      if (ids.contains(entry.value)) return entry.value;
    }
    return null;
  }

  void follow(String Function(String) moved) {
    if (_byOwner.isEmpty) return;
    final next = <String, Map<String, String>>{};
    var changed = false;
    for (final lanes in _byOwner.values) {
      for (final e in lanes.entries) {
        final path = moved(e.key);
        changed |= path != e.key;
        (next[_owner(path)] ??= {})[path] = e.value;
      }
    }
    if (!changed) return;
    _byOwner
      ..clear()
      ..addAll(next);
    notifyListeners();
  }

  void clear() {
    if (_byOwner.isEmpty) return;
    _byOwner.clear();
    notifyListeners();
  }
}
