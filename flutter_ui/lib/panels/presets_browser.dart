part of 'effects_presets_panel_frb.dart';

extension _PresetSelection on LibraryPreset {
  String get selectionKey => path ?? id;
}

extension _PresetBrowser on _EffectsPresetsPanelFrbState {
  LumitState get _app => Provider.of<LumitState>(context, listen: false);
  List<LibraryPreset> _items(LumitUiState ui) =>
      _library?.items(ui.workspace) ?? [];

  CompositionReference? _source(Object data) =>
      switch (droppedProjectItems(data)) {
        [ItemReference_Composition(:final field0)] => field0,
        _ => null,
      };

  LibraryPreset? _dragItem(Object data) {
    if (data is List<LibraryPreset>) return data.firstOrNull;
    if (data is PresetDrag) return data.item;
    if (data is PropertyPresetDrag) return data.item;
    if (data is TemplateDragData) {
      return _library?.disk.where((p) => p.path == data.path).firstOrNull;
    }
    return null;
  }

  static const String _modelsKey = 'models:';

  String? _modelRoot(String key) => key.startsWith(_modelsKey)
      ? _boundUi?.workspace.modelRoots[key.substring(_modelsKey.length)]
      : null;

  void _readModelsAgain() {
    _modelsListed = false;
    _refreshPresets();
  }

  void _removeModels(String folder) {
    final ui = _boundUi!;
    ui.workspace.setModelFolders(
        [...ui.workspace.modelFolders]..remove(folder));
    ui.presetsChanged.value++;
  }

  Future<void> _addModels() async {
    final folder = await pickFolder();
    if (folder == null || !mounted) return;
    final ui = _boundUi!;
    final held = ui.workspace.modelFolders;
    _kind = PresetKind.models;
    _scope = 0;
    if (!held.contains(folder)) {
      ui.workspace.setModelFolders([...held, folder]);
    }
    ui.presetsChanged.value++;
  }

  void _options(Offset at, List<(String, VoidCallback?, bool?)> choices,
      {Widget Function(VoidCallback)? move}) {
    showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) => [
              if (move != null) move(() => close(null)),
              for (final (label, run, tick) in choices)
                if (label.isEmpty)
                  const MenuDivider()
                else
                  MenuRow(
                      enabled: run != null,
                      onPressed: () {
                        close(null);
                        run?.call();
                      },
                      child:
                          MenuLabel(label, enabled: run != null, ticked: tick)),
            ]);
  }

  Widget _action(LumitTheme t, String id, String tip, String icon,
      void Function(Offset) show,
      {bool active = false}) {
    return Builder(
        builder: (anchor) => LumitTooltip(
            message: tip,
            child: HouseButton(
                key: ValueKey(id),
                small: true,
                frameless: true,
                active: active,
                padding: const EdgeInsets.all(3),
                onPressed: () {
                  final box = anchor.findRenderObject() as RenderBox;
                  show(box.localToGlobal(Offset(0, box.size.height)));
                },
                child: glyph.LumitIcon(icon,
                    size: iconSize,
                    colour: active ? t.textPrimary : t.textMuted))));
  }

  void _saveMenu(LumitUiState ui, Offset at) {
    final targets = selectedEffectTargets(ui, ui.selectedLayers.value);
    final pick = targets.firstOrNull;
    final art = pick == null ? null : presetArtwork(ui, pick);
    final text = art?.layer ?? (pick?.clip == null ? pick?.layer : null);
    final caption = pick != null && isCaptionLayer(ui.model.byId(pick.layer.internallayerId));
    final selected = ui.cutOverlap.value?.clip ?? pick?.clip;
    final clip =
        selected == null ? null : ui.model.placement(selected.toString())?.clip;
    final channels = presetChannels(ui);
    final expression = presetExpression(channels);
    final comp = ui.selectedComp;
    _options(at, [
      (
        l10n.presetSaveComposition,
        comp == null ? null : () => saveGraphicsTemplate(context, comp),
        null
      ),
      (
        l10n.savePresetEllipsis,
        pick == null ? null : () => _save([pick.layer]),
        null
      ),
      (
        l10n.presetBrowserSelection,
        channels.isNotEmpty ? () => _saveSelected(ui) : null,
        null
      ),
      (
        l10n.presetSaveExpression,
        expression == null ? null : () => saveExpressionPreset(context, ui, expression),
        null
      ),
      if (art?.info.kind == BridgeLayerKind.text && !caption)
        (l10n.presetTitleGenerator, () => saveGraphicsTemplate(context, art!.source), null),
      if (text?.getText() != null)
        (
          caption ? l10n.presetSaveCaption : l10n.presetBrowserText,
          () => saveTextStylePreset(context, ui, text!),
          null
        ),
      if (clip != null && (ui.cutOverlap.value?.edge != null || clip.transition != null))
        (
          l10n.presetBrowserTransition,
          () => saveTransitionPreset(context, ui, clip, edge: ui.cutOverlap.value?.edge),
          null
        ),
      ('', null, null),
      (l10n.presetNewGroup, () => _newGroup(''), null),
    ]);
  }

  Future<void> _saveSelected(LumitUiState ui) async {
    try {
      await savePropertyPreset(context, ui);
    } catch (_) {
      if (mounted) _app.postNotice(l10n.presetBrowserWriteFailed);
    }
  }

  Future<void> _import(LumitUiState ui) async {
    final file = await pickLibraryToOpen();
    if (file == null) return;
    try {
      if (await ui.library.importFrom(file) == 0 && mounted) {
        _app.postNotice(l10n.presetBrowserNoPack);
      }
      ui.presetsChanged.value++;
    } catch (_) {
      if (mounted) _app.postNotice(l10n.presetBrowserNoPack);
    }
  }

  Future<void> _pack(LumitUiState ui, List<LibraryPreset> items) async {
    try {
      final file = await pickLibrarySaveLocation();
      if (file != null) await exportPresetPack(ui.workspace, items, file);
    } catch (_) {
      if (mounted) _app.postNotice(l10n.presetBrowserWriteFailed);
    }
  }

  Widget _browser(LumitTheme t, LumitUiState ui, String needle) {
    final ws = ui.workspace;
    final recent = ws.recentPresets;
    final matches = _items(ui)
        .where((p) =>
            p.matches(needle) &&
            (_scope == 0 ||
                (_scope == 1 ? p.starred(ws) : recent.contains(p.id))))
        .toList();
    final shown =
        matches.where((p) => _kind == null || p.kind == _kind).toList();
    shown.sort((a, b) => _scope == 2
        ? recent.indexOf(a.id).compareTo(recent.indexOf(b.id))
        : a.name.toLowerCase().compareTo(b.name.toLowerCase()));
    final mine = shown.where((p) => !p.builtIn).toList();
    final types = [null, ...PresetKind.values];
    String title(PresetKind? k) => k?.title ?? l10n.presetAllTypes;
    void choose(PresetKind? kind) {
      _kind = kind;
      _clearTiles();
      _redraw();
    }

    void scope(int index) {
      _scope = index;
      _clearTiles();
      _redraw();
    }

    final scopes = [l10n.fxAll, l10n.favourites, l10n.paletteRecent];
    final icons = [LumitIcons.all, LumitIcons.star, LumitIcons.stopwatch];
    Widget selector(bool iconsOnly) => Segment(tall: 26, children: [
          for (var i = 0; i < scopes.length; i++)
            SegmentOption(
                active: _scope == i,
                onTap: () => scope(i),
                horizontalPadding: 7,
                child: iconsOnly
                    ? LumitTooltip(
                        message: scopes[i],
                        child: glyph.LumitIcon(icons[i],
                            size: 14,
                            colour: i == _scope ? t.textPrimary : t.textMuted))
                    : Text(scopes[i],
                        style: t.small.copyWith(
                            color:
                                i == _scope ? t.textPrimary : t.textSecondary)))
        ]);
    Widget browse() => ListView(
            primary: false,
            padding: const EdgeInsetsDirectional.fromSTEB(6, 4, 6, 6),
            children: [
              for (final k in types)
                Padding(
                    padding: const EdgeInsets.only(bottom: 2),
                    child: HouseButton(
                        active: _kind == k,
                        frameless: true,
                        padding: const EdgeInsets.symmetric(
                            horizontal: 8, vertical: 5),
                        onPressed: () => choose(k),
                        child: Row(children: [
                          glyph.LumitIcon(k?.icon ?? LumitIcons.all,
                              size: 15,
                              colour: _kind == k ? t.textPrimary : t.textMuted),
                          const SizedBox(width: 7),
                          Expanded(
                              child: Text(title(k),
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: t.body.copyWith(
                                      color: _kind == k
                                          ? t.textPrimary
                                          : t.textSecondary))),
                          Text(
                              '${k == null ? matches.length : matches.where((p) => p.kind == k).length}',
                              style: t.small.copyWith(color: t.textMuted)),
                        ])))
            ]);
    return DragTarget<Object>(
        onWillAcceptWithDetails: (d) => _source(d.data) != null,
        onAcceptWithDetails: (d) =>
            saveGraphicsTemplate(context, _source(d.data)!),
        builder: (context, over, _) => DropZone(
            lit: over.isNotEmpty,
            child: LayoutBuilder(builder: (context, box) {
              final wide = box.maxWidth >= 550;
              final widest =
                  (box.maxWidth - (wide ? 159 : 0) - 20).clamp(97.0, 320.0);
              void resize(double value) {
                _previewSize = value;
                _redraw();
              }

              void saveSize() {
                ws.presetBrowser['width'] = _previewSize;
                ws.presetBrowser.remove('size');
                ws.settingsChanged();
              }

              final compact = box.maxWidth < 300 || scopes.join().length > 24;
              final bar = Row(children: [
                Expanded(
                    child: HouseTextField(
                        key: const ValueKey('preset-search'),
                        controller: _search,
                        focusNode: _searchFocus,
                        hint: l10n.presetBrowserSearch,
                        width: 145)),
                const SizedBox(width: 6),
                if (wide) ...[selector(compact), const SizedBox(width: 6)],
                _action(
                    t,
                    'preset-tiles',
                    _tiles ? l10n.presetBrowserList : l10n.presetBrowserTiles,
                    LumitIcons.grid, (_) {
                  _tiles = !_tiles;
                  ws.presetBrowser['tiles'] = _tiles;
                  ws.settingsChanged();
                }, active: _tiles),
                _action(t, 'preset-save', l10n.presetBrowserAdd,
                    LumitIcons.addEffect, (at) => _saveMenu(ui, at)),
                _action(
                    t,
                    'preset-load',
                    l10n.loadPresetEllipsis,
                    LumitIcons.import,
                    (at) => _options(at, [
                          (
                            l10n.loadPresetEllipsis,
                            ui.selectedLayers.value.isEmpty
                                ? null
                                : () => _load(ui.selectedLayers.value),
                            null
                          ),
                          (l10n.presetBrowserImport, () => _import(ui), null),
                          (l10n.presetAddModels, _addModels, null),
                        ])),
                _action(
                    t,
                    'preset-options',
                    l10n.fxView,
                    LumitIcons.more,
                    (at) => _options(at, [
                          (l10n.presetNewGroup, () => _newGroup(''), null),
                          (
                            l10n.presetBrowserPack,
                            mine.isEmpty || _batch.any((p) => p.builtIn)
                                ? null
                                : () => _pack(
                                    ui, _selected.isEmpty ? mine : _batch),
                            null
                          ),
                          ('', null, null),
                          (l10n.expandAll, _expandAll, null),
                          (l10n.collapseAll, _collapseAll, null),
                          ('', null, null),
                          (
                            l10n.presetCompare,
                            () {
                              _previews.cancel();
                              _compare = !_compare;
                              ws.presetBrowser['compare'] = _compare;
                              ws.settingsChanged();
                            },
                            _compare
                          ),
                          (
                            l10n.presetBrowserMotion,
                            () {
                              _preview = !_preview;
                              ws.presetBrowser['preview'] = _preview;
                              ws.settingsChanged();
                            },
                            _preview
                          ),
                        ])),
              ]);
              return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Padding(
                        padding:
                            const EdgeInsetsDirectional.fromSTEB(8, 6, 6, 6),
                        child: panelBar(least: 210, child: bar)),
                    if (!wide)
                      Padding(
                          padding:
                              const EdgeInsetsDirectional.fromSTEB(8, 0, 8, 6),
                          child: panelBar(
                              least: 202,
                              child: Row(children: [
                                selector(compact),
                                const SizedBox(width: 8),
                                Expanded(
                                    child: BareDropdown<PresetKind?>(
                                        options: types,
                                        value: _kind,
                                        label: title,
                                        onChanged: choose)),
                              ]))),
                    SizedBox(height: 1, child: ColoredBox(color: t.hairline)),
                    Expanded(
                        child: Row(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                          if (wide) ...[
                            SizedBox(width: 158, child: browse()),
                            SizedBox(
                                width: 1, child: ColoredBox(color: t.hairline)),
                          ],
                          Expanded(
                              child: Column(children: [
                            if (box.maxHeight >= 176 &&
                                (_kind == PresetKind.text ||
                                    _kind == PresetKind.animation &&
                                        shown.any((p) => p.usesText)))
                              Padding(
                                  padding:
                                      const EdgeInsets.fromLTRB(10, 8, 8, 4),
                                  child: _PreviewTextField(ui)),
                            Expanded(
                                child: GestureDetector(
                                    behavior: HitTestBehavior.opaque,
                                    onTap: () => _pickTile(null),
                                    onSecondaryTapUp: (d) {
                                      _pickTile(null);
                                      _groundMenu(d.globalPosition, ui);
                                    },
                                    child: _results(t, ui, needle, shown, mine,
                                        box.maxWidth - (wide ? 159 : 0)))),
                          ])),
                        ])),
                    if (_tiles && box.maxWidth >= 126 && box.maxHeight >= 145)
                      Padding(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 10, vertical: 4),
                          child: Align(
                              alignment: AlignmentDirectional.centerEnd,
                              child: LumitTooltip(
                                  message: l10n.presetThumbnailSize,
                                  child: Row(
                                      mainAxisSize: MainAxisSize.min,
                                      children: [
                                        glyph.LumitIcon(LumitIcons.grid,
                                            size: 11, colour: t.textMuted),
                                        const SizedBox(width: 6),
                                        HouseSlider(
                                            key: const ValueKey('preset-size'),
                                            width: math.min(
                                                144.0, box.maxWidth - 68),
                                            min: 96,
                                            max: widest,
                                            value:
                                                math.min(widest, _previewSize),
                                            step: 1,
                                            showValue: false,
                                            onChangeLive: resize,
                                            onChangeEnd: saveSize,
                                            onChanged: (v) {
                                              resize(v);
                                              saveSize();
                                            }),
                                        const SizedBox(width: 6),
                                        glyph.LumitIcon(LumitIcons.grid,
                                            size: 16, colour: t.textSecondary),
                                      ])))),
                  ]);
            })));
  }

  Widget _results(LumitTheme t, LumitUiState ui, String needle,
      List<LibraryPreset> shown, List<LibraryPreset> mine, double width) {
    _tileGrids.clear();
    _gridColumns.clear();
    final ws = ui.workspace;
    final rows = <Widget>[];
    late final dragSelection = _batch;
    void faces(List<LibraryPreset> items, int depth) {
      final indent =
          math.min(width / 4, depth * _EffectsPresetsPanelFrbState._indent);
      final space = math.max(1.0, width - indent - 20);
      if (items.isEmpty) return;
      final grid = _tiles && space >= 96;
      final cell = math.min(space, _previewSize);
      final across = grid
          ? math.max(1, ((space + _tileGap) / (cell + _tileGap)).floor())
          : 1;
      final inset = (space - cell * across - _tileGap * (across - 1)) / 2;
      _gridColumns[_tileGrids.length] = across;
      _tileGrids.add(items);
      void gallery(int length, Widget Function(int) build) {
        for (var start = 0; start < length; start += across) {
          final first = start;
          rows.add(Builder(
              builder: (_) => Padding(
                  padding: EdgeInsetsDirectional.fromSTEB(
                      indent + 10 + inset, 5, 10, 5),
                  child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        for (var i = first;
                            i < math.min(length, first + across);
                            i++) ...[
                          if (i != first) const SizedBox(width: _tileGap),
                          SizedBox(width: cell, child: build(i)),
                        ],
                      ]))));
        }
      }

      if (!grid) {
        for (final p in items) {
          rows.add(Builder(
              builder: (_) =>
                  _item(t, ui, p, indent, dragSelection, preview: false)));
        }
        return;
      }
      gallery(items.length,
          (i) => _item(t, ui, items[i], 0, dragSelection, preview: true));
    }

    void textGroups(List<LibraryPreset> items, String parent, int depth) {
      final groups = <String,List<LibraryPreset>>{};
      for (final item in items) {
        (groups[item.textGroup] ??= []).add(item);
      }
      for (final entry in groups.entries) {
        final key = '$parent:${entry.key}';
        rows.add(_heading(t, group:key, label:entry.key, open:!_shut.contains(key),
            count:entry.value.length, depth:depth));
        if (!_shut.contains(key)) faces(entry.value, depth);
      }
    }

    if (_scope != 0 || needle.isNotEmpty) {
      faces(shown, 0);
    } else {
      final all = _kind == null;
      final groups = <String>{
        if (all) ..._groups,
        for (final p in mine)
          ..._EffectsPresetsPanelFrbState._withParents(p.folder(ws))
      }.toList()
        ..sort();
      void folder(String parent, int depth) {
        final key = parent.isEmpty
            ? _EffectsPresetsPanelFrbState._presetsKey
            : '${_EffectsPresetsPanelFrbState._groupKey}$parent';
        final open = !_shut.contains(key);
        final children = mine.where((p) => p.folder(ws) == parent).toList();
        rows.add(_heading(t,
            group: key,
            label: parent.isEmpty
                ? l10n.presetBrowserMine
                : parent.split('/').last,
            open: open,
            count: parent.isEmpty ? mine.length : children.length,
            depth: depth,
            library: parent));
        if (!open) return;
        if (_kind == PresetKind.text && parent.isEmpty) {
          textGroups(children, key, depth+1);
        } else {
          faces(children, depth);
        }
        for (final g in groups.where(
            (g) => _EffectsPresetsPanelFrbState._parentOf(g) == parent)) {
          folder(g, depth + 1);
        }
      }

      if (mine.isNotEmpty || groups.isNotEmpty) folder('', 0);
      final roots = ws.modelRoots;
      if ((_kind == null || _kind == PresetKind.models) && roots.isNotEmpty) {
        final models = <String, List<LibraryPreset>>{};
        final inside = <String, Set<String>>{'': {...roots.keys}};
        for (final p in shown.where((p) => p.kind == PresetKind.models)) {
          (models[p.group] ??= []).add(p);
          var group = p.group;
          for (var cut = group.lastIndexOf('/'); cut > 0;) {
            final parent = group.substring(0, cut);
            if (!(inside[parent] ??= {}).add(group)) break;
            group = parent;
            cut = group.lastIndexOf('/');
          }
        }
        final count = models.values.fold(0, (sum, m) => sum + m.length);
        final top = 'stock:${PresetKind.models.name}';
        rows.add(_heading(t,
            group: top,
            label: PresetKind.models.title,
            count: count,
            end: _action(t, 'preset-models-refresh', l10n.assetsRefresh,
                LumitIcons.loop, (_) => _readModelsAgain()),
            open: !_shut.contains(top)));
        void branch(String parent, int depth) {
          for (final g in (inside[parent] ?? const {}).toList()..sort()) {
            final key = '$_modelsKey$g';
            final open = !_shut.contains(key);
            final here = models[g] ?? const <LibraryPreset>[];
            rows.add(_heading(t,
                group: key,
                label: g.split('/').last,
                count: here.length,
                depth: depth,
                open: open));
            if (!open) continue;
            faces(here, depth);
            branch(g, depth + 1);
          }
        }

        if (!_shut.contains(top)) branch('', 1);
      }
      for (final kind in PresetKind.values) {
        if (kind == PresetKind.models) continue;
        final stock = shown.where((p) => p.builtIn && p.kind == kind).toList();
        if (stock.isEmpty) continue;
        final key = 'stock:${kind.name}';
        rows.add(_heading(t,
            group: key,
            label: kind.title,
            count: stock.length,
            open: !_shut.contains(key)));
        if (!_shut.contains(key)) {
          if (_kind == PresetKind.text) {
            textGroups(stock, key, 1);
          } else {
            faces(stock, 0);
          }
        }
      }
    }
    _pruneTiles();
    if (rows.isEmpty) {
      if (_kind == PresetKind.models && _scope == 0 && needle.isEmpty) {
        return Center(
            child: HouseButton(
                key: const ValueKey('preset-add-models'),
                onPressed: _addModels,
                child: Text(l10n.presetAddModels,
                    overflow: TextOverflow.ellipsis)));
      }
      if (_kind == PresetKind.generators &&
          _scope == 0 &&
          needle.isEmpty &&
          ui.selectedComp != null) {
        return Center(
            child: HouseButton(
                onPressed: () =>
                    saveGraphicsTemplate(context, ui.selectedComp!),
                child: Text(l10n.presetSaveComposition,
                    overflow: TextOverflow.ellipsis)));
      }
      return Center(
          child: Text(l10n.presetBrowserEmpty,
              style: t.small, overflow: TextOverflow.ellipsis));
    }
    return EdgeFade(
        axis: Axis.vertical,
        reach: 12,
        child: ListView(
            key: ValueKey((_kind, _scope, needle)),
            padding: const EdgeInsets.only(bottom: 8),
            children: rows));
  }

  Widget _item(LumitTheme t, LumitUiState ui, LibraryPreset p, double indent,
      List<LibraryPreset> dragSelection,
      {required bool preview}) {
    void apply() {
      if (_selected.length > 1 || _modified) return;
      _previews.cancel();
      applyLibraryPreset(_app, ui, p);
    }

    final template = p.template;
    final payload = template != null
        ? TemplateDragData(template.path, p.name,
            seconds: template.seconds, pictureInput: template.pictureInput)
        : switch (p.kind) {
            PresetKind.models =>
              LibraryDragData([p.path!], const [], p.name),
            PresetKind.expressions => PropertyPresetDrag(p),
            _ => PresetDrag(p, _app, ui),
          };
    final picked = _selected.contains(p.selectionKey);
    final label = preview && template != null
        ? _TemplateLabel(template, picked)
        : _libraryRow(context,
            picked: picked,
            label: p.name,
            favourite: p.starred(ui.workspace),
            onToggleFavourite: () => this._star(ui, p.id),
            starKey: 'preset-star-${p.name}',
            keyed: p.file?.keyed == true,
            icon: preview
                ? null
                : template?.nodeGraph == true
                    ? LumitIcons.nodes
                    : p.kind.icon);
    return Padding(
        padding: EdgeInsetsDirectional.only(start: indent),
        child: LiftDraggable<Object>(
          key: ValueKey(preview && template != null
              ? 'template-tile-${template.path}'
              : p.file == null || p.kind == PresetKind.nodes
                  ? 'preset-entry-${p.id}'
                  : 'preset-item-${p.group.isEmpty ? p.name : '${p.group}/${p.name}'}'),
          data: picked && _selected.length > 1 ? dragSelection : payload,
          feedback: FloatSurface(
              child: Padding(
                  padding: const EdgeInsets.all(6),
                  child: Text(
                      picked && _selected.length > 1
                          ? l10n.presetSelectionCount(_selected.length)
                          : p.name,
                      style: t.small))),
          child: Semantics(
              container: true,
              button: true,
              selected: picked,
              value: p.starred(ui.workspace) ? l10n.assetsFavourites : null,
              onTap: () => _pickTile(p, plain: true),
              child: Listener(
              behavior: HitTestBehavior.opaque,
              onPointerDown: (event) => _down(p, event),
              child: GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTapUp: (event) {
                    if (_modified) {
                      _tapKey = null;
                      return;
                    }
                    if (_selected.length > 1) {
                      _pickTile(p, plain: true);
                      _tapKey = null;
                      return;
                    }
                    if (_tapKey != p.selectionKey) {
                      _tapKey = p.selectionKey;
                      _tap = DoubleTap();
                    }
                    if (_tap.tap(at: event.globalPosition, slop: 12)) apply();
                  },
                  onSecondaryTapUp: (d) {
                    _tapKey = null;
                    if (!_selected.contains(p.selectionKey)) {
                      _pickTile(p, plain: true);
                    }
                    _menuItem(ui, p, d.globalPosition);
                  },
                  child: p.audio
                      ? _Audition(
                          key: ValueKey(p.id),
                          panel: _previews,
                          item: p,
                          child: label)
                      : !preview
                          ? _ListPreview(
                              key: ValueKey(p.id),
                              panel: _previews,
                              item: p,
                              compare: _compare,
                              animate: _preview,
                              child: label)
                          : Column(mainAxisSize: MainAxisSize.min, children: [
                              _PresetPreview(
                                  key: ValueKey((p.selectionKey, _readId)),
                                  picked: picked,
                                  favourite: p.starred(ui.workspace),
                                  star: template == null
                                      ? null
                                      : () => this._star(ui, p.id),
                                  item: p,
                                  panel: _previews,
                                  animate: _preview,
                                  compare: _compare),
                              label,
                            ])))),
        ));
  }

  void _menuItem(LumitUiState ui, LibraryPreset item, Offset at) {
    final items = _batch;
    if (items.length > 1) {
      final own = items.every((p) => !p.builtIn);
      _options(
          at,
          [
            (l10n.presetSelectionCount(items.length), null, null),
            (l10n.presetBrowserPack, own ? () => _pack(ui, items) : null, null),
            (l10n.delete, own ? () => _deleteItems(ui, items) : null, null),
          ],
          move: own ? (close) => _moveRow(ui, items, close) : null);
      return;
    }
    if (item.template != null) {
      _tileMenu(at, ui, item);
      return;
    }
    if (item.file case final fx? when item.kind != PresetKind.nodes) {
      _presetMenu(at, ui, fx);
      return;
    }
    _options(
        at,
        [
          (
            l10n.apply,
            canApplyPreset(ui, item)
                ? () => applyLibraryPreset(_app, ui, item)
                : null,
            null
          ),
          (
            l10n.tipFavourite,
            () => this._star(ui, item.id),
            item.starred(ui.workspace)
          ),
          if (item.kind == PresetKind.models)
            (
              l10n.projectShowInFolder,
              () => revealInFolder(path: item.path!),
              null
            ),
          if (!item.builtIn) ...[
            (l10n.presetBrowserPack, () => _pack(ui, [item]), null),
            if (item.path != null)
              (
                l10n.projectShowInFolder,
                () => revealInFolder(path: item.path!),
                null
              ),
            (l10n.renameEllipsis, () => _renameItem(ui, item), null),
            (l10n.delete, () => _deleteItems(ui, [item]), null),
          ],
        ],
        move: item.builtIn ? null : (close) => _moveRow(ui, [item], close));
  }

  Future<void> _renameOther(LumitUiState ui, LibraryPreset item) async {
    final ws = ui.workspace;
    final name =
        await askThemeName(context, title: l10n.rename, suggested: item.name);
    if (!mounted ||
        name == null ||
        name.trim().isEmpty ||
        name == item.name) {
      return;
    }
    void refused() =>
        _app.postNotice(l10n.libraryNotRenamed(item.name), error: true);
    if (_items(ui).any((p) => p.kind == item.kind && p.name == name)) {
      refused();
      return;
    }
    if (item.path case final path?) {
      if (item.animatorFile) {
        final to = '${File(path).parent.path}/${presetFileName(name)}.json';
        final sameFile = name.toLowerCase() == item.name.toLowerCase();
        try {
          if (!sameFile && await File(to).exists()) {
            throw const FileSystemException();
          }
          await File(path).rename(to);
        } on FileSystemException {
          refused();
          return;
        }
      } else if (!await renamePresetFile(
          ws,
          path,
          File(path).parent.path +
              Platform.pathSeparator +
              presetFileName(name) +
              path.substring(path.lastIndexOf('.')),
          from: item.name,
          to: name)) {
        refused();
        return;
      }
    } else if (item.kind == PresetKind.expressions) {
      ws.saveExpression(name, ws.savedExpressions[item.name]!,
          ws.savedExpressionLanguage(item.name));
      ws.deleteExpression(item.name);
    }
    if (item.path == null || item.animatorFile) {
      ws.renamedPreset(item.id, '${item.id.split(':').first}:$name');
    }
    if (item.kind == PresetKind.nodes) {
      savedGroupsChanged.value++;
    } else if (item.path != null) {
      ui.presetsChanged.value++;
    }
  }
}

class _PresetCurve extends CustomPainter {
  final List<double> samples;
  final double position;
  final Color line, mark;
  const _PresetCurve(this.samples, this.position, this.line, this.mark);
  @override
  void paint(Canvas canvas, Size size) {
    final lo = samples.reduce(math.min);
    final span = samples.reduce(math.max) - lo;
    Offset point(int i) => Offset(
        i * size.width / (samples.length - 1),
        span == 0
            ? size.height / 2
            : size.height * (1 - (samples[i] - lo) / span));
    final path = Path()
      ..addPolygon([for (var i = 0; i < samples.length; i++) point(i)], false);
    canvas.drawPath(
        path,
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5
          ..color = line);
    canvas.drawCircle(point((position * (samples.length - 1)).round()), 3,
        Paint()..color = mark);
  }

  @override
  bool shouldRepaint(_PresetCurve old) =>
      old.position != position ||
      old.samples != samples ||
      old.line != line ||
      old.mark != mark;
}
