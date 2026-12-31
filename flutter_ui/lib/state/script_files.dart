import 'dart:async';

import 'package:flutter/foundation.dart';

import '../src/rust/api/script.dart';
import 'workspace.dart';

class ScriptFiles extends ChangeNotifier {
  ScriptFiles(this._workspace);

  final Workspace _workspace;
  String? _configured;
  String? _home;
  List<String> _names = const [];
  Future<String?>? _opening;
  int _revision = 0;
  bool _reading = false;

  String? get folder =>
      _workspace.scriptsFolder.isEmpty ? _home : _workspace.scriptsFolder;
  List<String> get names =>
      _configured == _workspace.scriptsFolder ? _names : const [];

  void start() {
    _workspace.addListener(_changed);
    refresh();
  }

  void _changed() {
    if (_configured != _workspace.scriptsFolder) refresh();
  }

  Future<String?> resolve() async {
    if (folder != null) return folder;
    try {
      return await (_opening ??= scriptsFolder());
    } catch (_) {
      return null;
    } finally {
      _opening = null;
    }
  }

  void refresh() {
    if (_reading && _configured == _workspace.scriptsFolder) return;
    final changed = _configured != _workspace.scriptsFolder;
    final initial = _configured == null;
    _configured = _workspace.scriptsFolder;
    _reading = true;
    if (changed) _names = const [];
    unawaited(_read(++_revision));
    if (changed && !initial) notifyListeners();
  }

  Future<void> _read(int revision) async {
    final path = await resolve();
    if (revision != _revision) return;
    if (path != folder) {
      _home = path;
      notifyListeners();
    }
    var files = const <String>[];
    try {
      if (path != null) files = await listScripts(folder: path);
    } catch (_) {}
    if (revision != _revision) return;
    _reading = false;
    if (listEquals(files, _names)) return;
    _names = files;
    notifyListeners();
  }

  @override
  void dispose() {
    _revision++;
    _workspace.removeListener(_changed);
    super.dispose();
  }
}
