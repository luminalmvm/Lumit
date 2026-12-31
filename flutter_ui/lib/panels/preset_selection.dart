part of 'effects_presets_panel_frb.dart';

extension _PresetManagement on _EffectsPresetsPanelFrbState {
  Iterable<LibraryPreset> get _visible => _tileGrids.expand((g) => g);
  List<LibraryPreset> get _batch =>
      _visible.where((p) => _selected.contains(p.selectionKey)).toList();
  bool get _toggleKey =>
      HardwareKeyboard.instance.isControlPressed ||
      HardwareKeyboard.instance.isMetaPressed;
  bool get _modified => _toggleKey || HardwareKeyboard.instance.isShiftPressed;

  void _clearTiles() {
    _selected.clear();
    _pickedTile = _anchor = null;
  }

  void _pruneTiles() {
    if (_selected.isEmpty) {
      _clearTiles();
      return;
    }
    _selected.retainAll(_visible.map((p) => p.selectionKey));
    if (!_selected.contains(_pickedTile)) _pickedTile = _selected.lastOrNull;
    if (!_selected.contains(_anchor)) _anchor = _pickedTile;
  }

  void _retarget(String from, String to) {
    if (_selected.remove(from)) _selected.add(to);
    if (_pickedTile == from) _pickedTile = to;
    if (_anchor == from) _anchor = to;
  }

  void _down(LibraryPreset p, PointerDownEvent event) {
    if (event.buttons != kPrimaryButton) return;
    if (!_modified &&
        _selected.length > 1 &&
        _selected.contains(p.selectionKey)) {
      return;
    }
    _pickTile(p);
  }

  void _pickTile(LibraryPreset? item, {bool plain = false}) {
    FocusManager.instance.primaryFocus?.unfocus();
    if (item == null) {
      _clearTiles();
    } else {
      final id = item.selectionKey;
      final add = !plain && _toggleKey;
      if (!plain &&
          HardwareKeyboard.instance.isShiftPressed &&
          _anchor != null) {
        final order = _visible.map((p) => p.selectionKey).toList();
        final a = order.indexOf(_anchor!);
        final b = order.indexOf(id);
        if (a < 0 || b < 0) return;
        if (!add) _selected.clear();
        _selected.addAll(order.getRange(math.min(a, b), math.max(a, b) + 1));
      } else {
        if (!add) _selected.clear();
        if (!_selected.add(id)) _selected.remove(id);
        _anchor = _selected.lastOrNull;
      }
      _pickedTile = _selected.contains(id) ? id : _selected.lastOrNull;
    }
    _redraw();
  }

  Widget _moveRow(
      LumitUiState ui, List<LibraryPreset> items, VoidCallback close) {
    final groups = <String>{
      ..._groups,
      ..._templateGroups,
      for (final p in _items(ui))
        if (!p.builtIn)
          ..._EffectsPresetsPanelFrbState._withParents(p.folder(ui.workspace))
    }..remove('');
    final current = items.map((p) => p.folder(ui.workspace)).toSet();
    return presetMoveToRow(
        currentGroup: current.length == 1 ? current.first : null,
        groups: groups.toList()..sort(),
        closeParent: close,
        onMove: (folder) => _moveItems(ui, items, folder),
        onNewGroup: () async {
          final name = await askThemeName(context,
              title: l10n.presetNewGroup, suggested: '', confirm: l10n.create);
          if (!mounted || name == null || name.trim().isEmpty) return;
          final folder = name.trim();
          try {
            if (!groups.contains(folder)) makePresetGroup(group: folder);
          } catch (_) {
            _app.postNotice(l10n.libraryNotMade(folder), error: true);
            return;
          }
          await _moveItems(ui, items, folder);
        });
  }

  void _finishBatch(LumitUiState ui, List<LibraryPreset> items, int failed) {
    if (items.any((p) => p.kind == PresetKind.nodes)) {
      savedGroupsChanged.value++;
    } else if (items.any((p) => p.path != null)) {
      ui.presetsChanged.value++;
    }
    if (mounted) {
      _redraw();
      if (failed > 0) _app.postNotice(l10n.presetBatchFailed(failed));
    }
  }

  Future<void> _moveItems(
      LumitUiState ui, List<LibraryPreset> items, String folder) async {
    if (items.any((p) => p.builtIn)) return;
    final ws = ui.workspace;
    final pending = items.where((p) => p.folder(ws) != folder).toList();
    if (pending.isEmpty) return;
    final files = [
      for (final p in pending)
        if (p.path != null && !p.animatorFile && p.group != folder) p.path!
    ];
    final moved = <String, String?>{};
    if (files.isNotEmpty) {
      try {
        final paths = await movePresetFiles(paths: files, group: folder);
        moved.addAll(Map.fromIterables(files, paths));
      } catch (_) {
        if (mounted) {
          _app.postNotice(
              pending.length == 1
                  ? l10n.libraryNotMoved(pending.single.name)
                  : l10n.presetBatchFailed(pending.length),
              error: true);
        }
        return;
      }
    }
    int failed = 0;
    for (final p in pending) {
      final key = 'folder:${p.id}';
      if (moved.containsKey(p.path)) {
        final next = moved[p.path];
        if (next == null) {
          failed++;
          continue;
        }
        if (ws.titleTemplate == p.path) ws.setTitleTemplate(next);
        _retarget(p.path!, next);
        ws.presetBrowser.remove(key);
      } else if (p.group == folder) {
        ws.presetBrowser.remove(key);
      } else {
        ws.presetBrowser[key] = folder;
      }
    }
    _shut
      ..remove(_EffectsPresetsPanelFrbState._presetsKey)
      ..removeAll(_EffectsPresetsPanelFrbState._withParents(folder)
          .map((g) => '${_EffectsPresetsPanelFrbState._groupKey}$g'));
    ws.settingsChanged();
    _finishBatch(ui, pending, failed);
  }

  Future<void> _deleteItems(LumitUiState ui, List<LibraryPreset> items) async {
    if (items.isEmpty || items.any((p) => p.builtIn)) return;
    final question = items.length > 1
        ? l10n.presetDeleteSelection(items.length)
        : items.first.template != null
            ? l10n.templateDeleteQuestion(items.first.name)
            : l10n.presetDeleteQuestion(items.first.name);
    if (!await askBefore(context, question, l10n.delete) || !mounted) return;
    final ws = ui.workspace;
    final removed = <String, String>{};
    final styles = <String>{};
    for (final p in items) {
      if (p.path case final path?) {
        try {
          await File(path).delete();
          final picture = presetPicture(path);
          if (p.id.startsWith('preset:') && await picture.exists()) {
            await picture.delete();
          }
        } on FileSystemException {
          continue;
        }
        if (ws.titleTemplate == path) ws.setTitleTemplate('');
      } else if (p.kind == PresetKind.expressions) {
        ws.savedExpressions.remove(p.name);
        ws.savedExpressionLanguages.remove(p.name);
      } else if (p.kind == PresetKind.text) {
        styles.add(p.name);
      } else {
        continue;
      }
      removed[p.selectionKey] = p.id;
      _selected.remove(p.selectionKey);
    }
    final gone = removed.values.toSet();
    for (final p in _items(ui)) {
      if (!removed.containsKey(p.selectionKey)) gone.remove(p.id);
    }
    ws.favouriteEffects.removeAll(gone);
    ws.presetBrowser['recent'] = ws.recentPresets..removeWhere(gone.contains);
    for (final id in gone) {
      ws.presetBrowser.remove('folder:$id');
    }
    if (styles.isNotEmpty) {
      ws.setCaptionStyles([
        for (final s in ws.captionStyles)
          if (!styles.contains(s['name'])) s
      ]);
    } else {
      ws.settingsChanged();
    }
    _pruneTiles();
    _finishBatch(ui, items, items.length - removed.length);
  }
}
