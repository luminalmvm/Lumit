part of 'project_panel_frb.dart';

ProjectCells _mediaCells(BridgeMediaInfo info, {String? date, String? path}) {
  final seconds =
      info.duration.den == 0 ? 0.0 : info.duration.num / info.duration.den;
  if (info.videoCodec == null) {
    if (info.audioCodec == null) {
      return ProjectCells(date: date, path: path);
    }
    return ProjectCells(
      size: projectSampleRateText(info.sampleRate),
      duration: timecodeOfSecondsMs(seconds),
      date: date,
      path: path,
    );
  }
  final fps = info.fpsDen == 0 ? 0.0 : info.fpsNum / info.fpsDen;
  return ProjectCells(
    size: '${info.width}×${info.height}',
    fps: info.isStill ? null : projectRateText(info.fpsNum, info.fpsDen),
    duration: info.isStill
        ? null
        : timecodeOfRate((seconds * fps).round(), info.fpsNum, info.fpsDen),
    date: date,
    path: path,
  );
}

extension _ProjectBrowser on _ProjectPanelFrbState {
  bool _starred(String id) => _boundUi!.projectStars.contains(id);
  void _toggleStars(List<String> ids) {
    final stars = _boundUi!.projectStars;
    if (ids.every(stars.contains)) {
      stars.removeAll(ids);
    } else {
      stars.addAll(ids);
    }
    _boundUi!.rememberSession();
    _redraw();
  }

  void _setPoster(String id) {
    _boundUi!.projectPosters[id] = _positions[id]!;
    _boundUi!.rememberSession();
    _redraw();
  }

  LibraryAsset? _libraryMatch(ItemReference item) {
    if (item is! ItemReference_Footage) return null;
    final project = context.read<LumitState>().project;
    if (project == null) return null;
    final path = libraryPath(project, item.field0);
    final lib = MediaLibrary.current;
    return lib.entries.values.where((e) => lib.resolve(e) == path).firstOrNull;
  }

  void _openLibrary([String? id]) {
    final ui = context.read<LumitUiState>();
    ui.libraryPickRequest.value = id;
    _switch(true);
  }

  void _filter(_Filter f) {
    if (f == _Filter.missing && _browse.folder.isNotEmpty) {
      _browse.go('', _vScroll);
    }
    _browse.filter = f;
    if (_vScroll.hasClients) _vScroll.jumpTo(0);
    _clearPick();
    _redraw();
  }

  Widget _tools(LumitTheme t, double width) =>
      _browserHeader(context, _browse, width,
          library: false,
          resize: (n) => _layout.resize(_browse, n, _vScroll,
              _visibleIds.indexOf(_cursorId ?? ''), () => _layout),
          search: _searchRow(t),
          query: _searchController,
          filter: _filter,
          redraw: _redraw,
          hasMissing: _missing.containsValue(true),
          libraryButton: (button) =>
              _saveTarget(context, '', button, onSaved: _openLibrary),
          switchScope: _openLibrary);

  FolderReference? get _bin => switch (_itemById[_browse.folder]) {
        ItemReference_Folder(:final field0) => field0,
        _ => null,
      };

  void _enterFolder(String id, int history) {
    if (id.isNotEmpty && _itemById[id] is! ItemReference_Folder) id = '';
    _browse.go(id, _vScroll, history: history);
    for (var at = id; at.isNotEmpty; at = _parents[at] ?? '') {
      _closedFolders.remove(at);
    }
    _labelFilter = null;
    _searchController.clear();
    _clearPick();
    _redraw();
  }

  List<(String, String)> get _trail {
    final list = <(String, String)>[];
    var id = _browse.folder;
    while (id.isNotEmpty && list.length < 128) {
      list.insert(0, (id, _names[id] ?? ''));
      id = _parents[id] ?? '';
    }
    return [('', l10n.panelProject), ...list];
  }

  Widget _folderDrop(String id, Widget child) => DragTarget<Object>(
      onWillAcceptWithDetails: (d) =>
          droppedProjectItems(d.data)?.isNotEmpty == true,
      onAcceptWithDetails: (d) {
        final items = droppedProjectItems(d.data)!;
        if (id.isEmpty) {
          moveProjectItems(context.read<LumitState>(), outermostItems(items));
          _documentChanged(const []);
        } else if (_itemById[id] case final folder?) {
          _fileInto(folder, items);
        }
      },
      builder: (context, over, _) =>
          HoverFill(selected: over.isNotEmpty, child: child));
  void _filterRows(List<_TreeRow> rows) {
    final b = _browse;
    if (b.folder.isNotEmpty && !_parents.containsKey(b.folder)) b.folder = '';
    final recent = _boundUi!.recentProjectItems;
    final kinds = context.read<LumitState>().compositionKinds;
    bool inside(String id) {
      var parent = _parents[id] ?? '';
      if (b.folder.isEmpty) return true;
      while (parent.isNotEmpty && parent != b.folder) {
        parent = _parents[parent] ?? '';
      }
      return parent == b.folder;
    }

    rows.removeWhere((row) {
      final item = row.item;
      final id = projectItemId(item);
      if (!inside(id)) return true;
      return !switch (b.filter) {
        _Filter.all => true,
        _Filter.missing => _missing[id] == true,
        _Filter.favourites => _starred(id),
        _Filter.recent => recent.contains(id),
        _Filter.unused => item is! ItemReference_Folder && !_used.contains(id),
        _Filter.comps =>
          item is ItemReference_Composition && kinds[id]?.nodeGraph != true,
        _Filter.graphs => kinds[id]?.nodeGraph == true,
        _ => item is ItemReference_Footage &&
            _type(_paths[id] ??= _pathOf(item.field0), _mediaInfo[id]) ==
                b.filter,
      };
    });
    if (b.filter == _Filter.recent) {
      rows.sort((a, c) => recent
          .indexOf(projectItemId(a.item))
          .compareTo(recent.indexOf(projectItemId(c.item))));
    }
    _visibleIds
      ..clear()
      ..addAll(rows.map((r) => projectItemId(r.item)));
  }

  void _requestRow(FootageReference f, String id) {
    final picture = _thumbnails || _browse.info;
    if (_mediaInfo.containsKey(id) &&
        (!picture || _thumbs.containsKey(id) && !_oldThumbs.contains(id))) {
      return;
    }
    if (!_probeQueue.add(id)) return;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _probeQueue.remove(id);
      if (!mounted || _itemById[id] == null) return;
      _refreshMediaInfo(f);
      if (_thumbnails || _browse.info) {
        _refreshThumb(f);
      }
    });
  }

  Widget _tile(ItemReference item, String id, Widget title, bool missing,
      bool graph, Widget? disclosure) {
    final cells = _cellsFor(item, id, missing);
    final name = _names[id] ?? '';
    final footage = item is ItemReference_Footage ? item.field0 : null;
    final comp = item is ItemReference_Composition ? item.field0 : null;
    final type = comp != null
        ? (graph ? _Filter.graphs : _Filter.comps)
        : footage != null
            ? _type(_paths[id] ??= _pathOf(footage), _mediaInfo[id])
            : _Filter.all;
    final icon = switch (type) {
      _Filter.comps => LumitIcons.composition,
      _Filter.graphs => LumitIcons.nodes,
      _Filter.audio => LumitIcons.audioFile,
      _Filter.stills => LumitIcons.still,
      _Filter.video => LumitIcons.footage,
      _ => item is ItemReference_Folder ? LumitIcons.folder : LumitIcons.solid
    };
    final poster = _boundUi!.projectPosters[id] ?? 0;
    final path = footage != null ? _paths[id] : null;
    final tag = _labels[id] ?? 0;
    final inherited = _rowById[id]?.inherited ?? 0;
    final tint = tag != 0
        ? tag
        : inherited != 0
            ? inherited
            : projectDefaultLabel(item, audio: type == _Filter.audio);
    final tile = _AssetTile(
        tint: tint == 0 ? null : ThemeScope.of(context).theme.labelColour(tint),
        cells: cells,
        duration: cells.seconds,
        key: ValueKey((
          id,
          _browse.filmstrip,
          poster,
          path,
          missing,
        )),
        version: comp == null ? 0 : math.max(_cleared, _edits[id] ?? 0),
        view: _browse.view,
        title: title,
        disclosure: disclosure,
        detail: cells.items ?? "",
        name: name,
        icon: icon,
        type: type,
        missing: missing,
        footage: footage,
        comp: comp,
        info: _mediaInfo[id],
        path: path,
        poster: poster,
        filmstrip: _browse.filmstrip,
        favourite: _starred(id),
        onStar: () => _toggleStars([id]),
        onPosition: (f) => _positions[id] = f,
        onFacts: (f) {
          if (_mediaInfo[id] == null) {
            _mediaInfo[id] = f;
            if (_cardItem.value == id) _bookRebuild();
          }
        });
    return tile;
  }
}
