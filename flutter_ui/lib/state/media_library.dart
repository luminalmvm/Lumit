import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:uuid/uuid.dart';
import '../l10n/strings.dart';
import '../src/rust/api/connections.dart' show mayOpen;
import '../src/rust/api/footage.dart' show BridgeFootageTrim;
import 'workspace.dart';

enum AssetKind { folder, external, media, composition, graph }

String assetName(String path) =>
    path.split(RegExp(r'[/\\]')).where((s) => s.isNotEmpty).lastOrNull ?? path;
String assetJoin(String root, String child) =>
    root + Platform.pathSeparator + child;

class LibraryAsset {
  final String id;
  String parent, name, path, tags;
  final AssetKind kind;
  bool favourite, input;
  int recent, poster;
  double seconds;
  LibraryAsset(this.id, this.name, this.kind,
      {this.parent = '',
      this.path = '',
      this.favourite = false,
      this.recent = 0,
      this.seconds = 0,
      this.input = false,
      this.poster = 0,
      this.tags = ''});
  bool get folder => kind == AssetKind.folder || kind == AssetKind.external;
  bool get package => kind == AssetKind.composition || kind == AssetKind.graph;
  bool get managed => path.startsWith('media/') || packed;
  bool get packed => path.startsWith('edits/');
  Map<String, dynamic> toJson() => {
        'id': id,
        'parent': parent,
        'name': name,
        'path': path,
        'kind': kind.name,
        'favourite': favourite,
        'recent': recent,
        'seconds': seconds,
        'input': input,
        'poster': poster,
        'tags': tags
      };
  factory LibraryAsset.fromJson(Map<String, dynamic> v) => LibraryAsset(
      v['id'],
      v['name'],
      v['kind'] == 'arrangement'
          ? AssetKind.composition
          : AssetKind.values.byName(v['kind']),
      parent: v['parent'] ?? '',
      path: v['path'] ?? '',
      favourite: v['favourite'] ?? false,
      recent: v['recent'] ?? 0,
      seconds: (v['seconds'] as num? ?? 0).toDouble(),
      input: v['input'] ?? false,
      poster: v['poster'] ?? 0,
      tags: v['tags'] ?? '');
}

typedef _Catalogue = ({List<LibraryAsset> read, List<Object?> unread});

Future<String> _encode(List<LibraryAsset> entries, List<Object?> unread) =>
    Isolate.run(() => jsonEncode([...entries, ...unread]));
Future<_Catalogue> _decode(Uint8List bytes) => Isolate.run(() {
      final list = jsonDecode(utf8.decode(bytes));
      if (list is! List) throw const FormatException();
      final read = <String, LibraryAsset>{};
      final unread = <Object?>[];
      for (final v in list) {
        try {
          final entry = LibraryAsset.fromJson(v);
          if (entry.id.isEmpty || read.containsKey(entry.id)) {
            unread.add(v);
            continue;
          }
          read[entry.id] = entry;
        } catch (_) {
          unread.add(v);
        }
      }
      final checked = <String>{};
      for (final entry in read.values) {
        final chain = <String>{};
        var id = entry.id;
        while (id.isNotEmpty && !checked.contains(id)) {
          final item = read[id];
          if (item == null) break;
          if (!chain.add(id)) {
            item.parent = '';
            break;
          }
          id = item.parent;
        }
        checked.addAll(chain);
      }
      return (read: read.values.toList(), unread: unread);
    });

Future<Digest> _digest(String path) =>
    Isolate.run(() => sha256.bind(File(path).openRead()).first);

class MediaLibrary extends ChangeNotifier {
  MediaLibrary._(this.root) {
    ready = _load();
  }
  static MediaLibrary? _active;
  static MediaLibrary get current {
    final path = Workspace.mediaLibraryFolder();
    if (_active?.root != path) _active = MediaLibrary._(path);
    return _active!;
  }

  final String root;
  File get _file => File(assetJoin(root, 'catalog.json'));
  late final Future<void> ready;
  final entries = <String, LibraryAsset>{};
  bool busy = false, cancelled = false, failed = false, loaded = false;
  final progress = ValueNotifier<double>(0);
  void Function()? _stop;

  final marks = <String, BridgeFootageTrim>{};
  final markChanges = ValueNotifier<String?>(null);

  void mark(String path, BridgeFootageTrim? range) {
    if (range == null || range.trimIn == null && range.trimOut == null) {
      if (marks.remove(path) == null) return;
    } else {
      if (marks[path] == range) return;
      marks[path] = range;
    }
    markChanges.value = path;
    markChanges.value = null;
  }

  static String newId() => const Uuid().v4();
  String _whole(String path) =>
      assetJoin(root, path.replaceAll('/', Platform.pathSeparator));
  String resolve(LibraryAsset asset) =>
      asset.managed ? _whole(asset.path) : asset.path;
  File get _backup => File('${_file.path}.bak');
  List<Object?> _unread = const [];
  (DateTime, int)? _read;

  bool lost(String parent) =>
      parent.isNotEmpty && _unread.any((v) => v is Map && v['id'] == parent);

  Future<void> _load() async {
    try {
      if (await _file.exists() || await _backup.exists()) {
        await _locked(() async => _take(await _stored()));
      }
      failed = false;
    } catch (_) {
      failed = true;
    }
    loaded = true;
    notifyListeners();
  }

  Future<(DateTime, int)> get _written async {
    final stat = await _file.stat();
    return (stat.modified, stat.size);
  }

  Future<void> refresh() {
    final done = _pending.then((_) async {
      await ready;
      if (failed || await _file.exists() && await _written != _read) {
        await _load();
      }
    });
    _pending = done.catchError((Object _) {});
    return _pending;
  }

  void _take(_Catalogue found) {
    entries
      ..clear()
      ..addAll({for (final e in found.read) e.id: e});
    _unread = found.unread;
  }

  Future<_Catalogue> _stored() async {
    var damaged = false;
    for (final file in [_file, _backup]) {
      if (!await file.exists()) continue;
      try {
        final found = await _decode(await file.readAsBytes());
        if (damaged) await _setAside();
        _read = await _written;
        return found;
      } on FormatException {
        damaged = true;
      }
    }
    if (damaged) {
      await _setAside();
      sayUnread(_file, () => l10n.libraryReset);
    }
    return (read: <LibraryAsset>[], unread: const <Object?>[]);
  }

  Future<void> _setAside() async {
    if (await _file.exists()) {
      final at = DateTime.now().millisecondsSinceEpoch;
      await _file.rename(assetJoin(root, 'catalog.damaged-$at.json'));
    }
  }

  static Future<void> _writes = Future.value();

  Future<void> _locked(Future<void> Function() action) {
    final done = _writes.then((_) => _withFileLock(action));
    _writes = done.catchError((Object _) {});
    return done;
  }

  Future<void> _withFileLock(Future<void> Function() action) async {
    await Directory(root).create(recursive: true);
    final lock =
        await File(assetJoin(root, 'catalog.lock')).open(mode: FileMode.append);
    try {
      await lock.lock(FileLock.blockingExclusive);
      await action();
    } finally {
      await lock.close();
    }
  }

  Future<void> _pending = Future.value();
  Future<void> change(void Function(Map<String, LibraryAsset>) action) {
    final done = _pending.then((_) async {
      await ready;
      await _locked(() async {
        final (:read, :unread) = await _stored();
        final before = {
          for (final e in read)
            if (e.packed) e.path
        };
        final next = {for (final e in read) e.id: e};
        action(next);
        final temp = File('${_file.path}.${newId()}.tmp');
        try {
          await temp.writeAsString(await _encode(next.values.toList(), unread),
              flush: true);
          if (await _file.exists()) await _file.copy(_backup.path);
          await temp.rename(_file.path);
        } finally {
          if (await temp.exists()) await temp.delete();
        }
        _read = await _written;
        _take((read: next.values.toList(), unread: unread));
        await _drop(before.difference(_used));
      });
      failed = false;
      notifyListeners();
    });
    _pending = done.catchError((Object _) {});
    return done;
  }

  Set<String> get _used => {
        for (final e in entries.values) e.path,
        for (final v in _unread)
          if (v case {'path': final String path}) path,
      };

  Future<void> _drop(Iterable<String> paths) async {
    for (final path in paths) {
      if (!RegExp(r'^(?:media|edits)/[^/\\:]+$').hasMatch(path)) continue;
      try {
        await File(_whole(path)).delete();
      } on FileSystemException {
        continue;
      }
    }
  }

  Future<void> discard(Iterable<LibraryAsset> made) => _drop([
        for (final asset in made)
          if (asset.packed && !_used.contains(asset.path)) asset.path
      ]);

  Future<List<({String path, int bytes})>> unused() async {
    final kept = _used;
    final found = <({String path, int bytes})>[];
    if (!await Directory(root).exists()) return found;
    // What a damaged catalogue listed can't be told from what nothing uses.
    if (await Directory(root)
        .list(followLinks: false)
        .any((f) => assetName(f.path).startsWith('catalog.damaged-'))) {
      return found;
    }
    final fresh = DateTime.now().subtract(const Duration(hours: 1));
    for (final part in ['media', 'edits']) {
      final folder = Directory(assetJoin(root, part));
      if (!await folder.exists()) continue;
      await for (final file in folder.list(followLinks: false)) {
        final path = '$part/${assetName(file.path)}';
        if (file is! File || kept.contains(path)) continue;
        final stat = await file.stat();
        if (stat.modified.isAfter(fresh)) continue;
        found.add((path: path, bytes: stat.size));
      }
    }
    return found;
  }

  Future<void> clearUnused(Set<String> confirmed) async {
    if (busy) return;
    final done = _pending.then((_) async {
      await ready;
      await _locked(() async {
        _take(await _stored());
        await _drop([
          for (final file in await unused())
            if (confirmed.contains(file.path)) file.path,
        ]);
      });
      notifyListeners();
    });
    _pending = done.catchError((Object _) {});
    return done;
  }

  Future<int> add(Iterable<LibraryAsset> items) async {
    var added = 0;
    await change((all) {
      final paths = {
        for (final e in all.values)
          if (e.path.isNotEmpty) (e.path, e.parent)
      };
      for (final asset in items) {
        if (asset.parent.isNotEmpty &&
            all[asset.parent]?.kind != AssetKind.folder) {
          asset.parent = '';
        }
        if (asset.path.isNotEmpty && !paths.add((asset.path, asset.parent))) {
          continue;
        }
        all[asset.id] = asset;
        added++;
      }
    });
    return added;
  }

  Future<void> used(Iterable<String> ids) => change((all) {
        final at = DateTime.now().millisecondsSinceEpoch;
        for (final id in ids) {
          all[id]?.recent = at;
        }
      });

  Future<void> remove(Set<String> ids) => change((all) {
        final gone = {...ids};
        while (true) {
          final n = gone.length;
          gone.addAll(all.values
              .where((e) => gone.contains(e.parent))
              .map((e) => e.id));
          if (gone.length == n) break;
        }
        all.removeWhere((k, v) => gone.contains(k));
      });

  Future<void> move(Set<String> ids, String parent) => change((all) {
        if (parent.isNotEmpty && all[parent]?.kind != AssetKind.folder) return;
        for (String p = parent; p.isNotEmpty; p = all[p]?.parent ?? '') {
          if (ids.contains(p)) return;
        }
        for (final id in ids) {
          all[id]?.parent = parent;
        }
      });

  Future<void> run(Future<void> Function() task) async {
    if (busy) return;
    cancelled = false;
    busy = true;
    progress.value = 0;
    notifyListeners();
    try {
      await task();
    } finally {
      busy = false;
      notifyListeners();
    }
  }

  void cancel() {
    cancelled = true;
    _stop?.call();
  }

  Future<T?> save<T>(void Function() stop, Future<T?> Function() task) async {
    if (cancelled) return null;
    _stop = stop;
    progress.value = 0;
    try {
      return await task();
    } finally {
      _stop = null;
    }
  }

  Future<String?> copy(String source) async {
    if (!mayOpen(path: source)) throw FileSystemException('', source);
    final file = File(source);
    final folder = Directory(assetJoin(root, 'media'));
    await folder.create(recursive: true);
    final temporary = File(assetJoin(folder.path, '${newId()}.tmp'));
    final length = await file.length();
    progress.value = 0;
    try {
      final sink = temporary.openWrite();
      var size = 0;
      try {
        await sink.addStream(
            file.openRead().takeWhile((_) => !cancelled).map((chunk) {
          size += chunk.length;
          final value = length > 0 ? size / length : 0.0;
          if (value - progress.value >= .01) {
            progress.value = value;
          }
          return chunk;
        }));
      } finally {
        await sink.close();
      }
      if (cancelled) return null;
      if (length != size) throw FileSystemException('', source);
      final digest = await _digest(temporary.path);
      if (cancelled) return null;
      final ext =
          RegExp(r'\.[a-zA-Z0-9]+$').firstMatch(source)?[0]?.toLowerCase() ??
              '';
      final relative = 'media/$digest$ext';
      final target = File(assetJoin(root, relative));
      if (!await target.exists()) await temporary.rename(target.path);
      return relative;
    } finally {
      if (await temporary.exists()) await temporary.delete();
    }
  }
}
