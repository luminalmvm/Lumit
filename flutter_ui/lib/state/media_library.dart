import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:isolate';
import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:uuid/uuid.dart';
import 'workspace.dart';

enum AssetKind { folder, external, media, composition, graph, arrangement }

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
  bool get package =>
      kind == AssetKind.composition ||
      kind == AssetKind.graph ||
      kind == AssetKind.arrangement;
  bool get managed => path.startsWith('media/') || path.startsWith('edits/');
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
  factory LibraryAsset.fromJson(Map<String, dynamic> v) =>
      LibraryAsset(v['id'], v['name'], AssetKind.values.byName(v['kind']),
          parent: v['parent'],
          path: v['path'],
          favourite: v['favourite'],
          recent: v['recent'],
          seconds: (v['seconds'] as num).toDouble(),
          input: v['input'],
          poster: v['poster'] ?? 0,
          tags: v['tags'] ?? '');
}

Future<String> _encode(List<LibraryAsset> entries) =>
    Isolate.run(() => jsonEncode(entries));
Future<List<LibraryAsset>> _decode(String text) => Isolate.run(() =>
    (jsonDecode(text) as List).map((v) => LibraryAsset.fromJson(v)).toList());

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
  bool busy = false, cancelled = false, failed = false;
  final progress = ValueNotifier<double>(0);
  static String newId() => const Uuid().v4();
  String resolve(LibraryAsset asset) => asset.managed
      ? assetJoin(root, asset.path.replaceAll('/', Platform.pathSeparator))
      : asset.path;
  Future<void> _load() async {
    try {
      if (await _file.exists()) {
        for (final v in await _decode(await _file.readAsString())) {
          entries[v.id] = v;
        }
      }
    } catch (_) {
      failed = true;
    }
    notifyListeners();
  }

  Future<void> _pending = Future.value();
  Future<void> change(void Function(Map<String, LibraryAsset>) action) {
    final done = _pending.then((_) async {
      await ready;
      if (failed) throw FileSystemException('', _file.path);
      final next = {
        for (final e in entries.values) e.id: LibraryAsset.fromJson(e.toJson())
      };
      action(next);
      await _file.parent.create(recursive: true);
      final temp = File('${_file.path}.${newId()}.tmp');
      try {
        await temp.writeAsString(await _encode(next.values.toList()),
            flush: true);
        await temp.rename(_file.path);
      } finally {
        if (await temp.exists()) await temp.delete();
      }
      entries
        ..clear()
        ..addAll(next);
      notifyListeners();
    });
    _pending = done.catchError((Object _) {});
    return done;
  }

  Future<void> add(Iterable<LibraryAsset> items) => change((all) {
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
        }
      });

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

  Future<String?> copy(String source) async {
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
