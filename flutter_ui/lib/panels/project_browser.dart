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
    if (kIsWeb || item is! ItemReference_Footage) return null;
    final project = context.read<LumitState>().project;
    if (project == null) return null;
    final path = libraryPath(project, item.field0);
    final lib = MediaLibrary.current;
    return lib.entries.values.where((e) => lib.resolve(e) == path).firstOrNull;
  }

  void _openLibrary([String? id]) {
    context.read<LumitUiState>().libraryPickRequest.value = id;
    _show(_shelf);
  }

  void _show(_Browse next) {
    if (_shown == next) return;
    _searchFocus.unfocus();
    if (_libraryState case final live?) {
      live._remember();
    } else {
      _rememberProject();
      _browse.remember(_vScroll);
    }
    _shown = next;
    if (!_library) {
      _restoreScroll(_vScroll, next);
      _scheduleUsage();
    }
    _nav.overlay = false;
    _nav.workspace.assetBrowser['shown'] = next._key;
    _nav.save();
    _redraw();
  }

  void _syncNavigator() {
    final ui = _boundUi!;
    if (_session != ui.projectSession) {
      if (_session == null &&
          !kIsWeb &&
          ui.workspace.assetBrowser['shown'] == 'library') {
        _shown = _shelf;
      }
      _session = ui.projectSession;
      _browse
        ..kind = null
        ..folder = ui.projectFolder
        ..back.clear()
        ..forward.clear()
        ..locations.clear()
        ..selection.clear();
    }
    final lib = kIsWeb ? null : MediaLibrary.current;
    if (_heardLibrary != lib) {
      if (_heardLibrary != null) {
        _shelf
          ..contents = GlobalKey<_LibraryContentsState>()
          ..folder = ''
          ..selection.clear()
          ..external.clear()
          ..locations.clear()
          ..back.clear()
          ..forward.clear()
          ..shut.clear()
          ..query = '';
      }
      _heardLibrary?.removeListener(_redraw);
      _heardLibrary = lib;
      lib?.addListener(_redraw);
    }
  }

  List<ItemReference_Folder> _folders() {
    final found = <ItemReference_Folder>[];
    void walk(ItemReference item) {
      if (item is! ItemReference_Folder) return;
      found.add(item);
      _childrenOf(item).forEach(walk);
    }

    _rootsOf(context.read<LumitState>().project).forEach(walk);
    return found;
  }

  /// Something from Library let go on Project, or on one of its folders.
  Widget _libraryDrop(String folder, Widget child) => DragTarget<Object>(
      onWillAcceptWithDetails: (d) =>
          context.read<LumitState>().project != null &&
          (d.data is LibraryDragData || d.data is _LibraryTemplate),
      onAcceptWithDetails: (d) async {
        final app = context.read<LumitState>();
        final parent = _folders()
            .where((f) => projectItemId(f) == folder)
            .firstOrNull
            ?.field0;
        try {
          final List<ItemReference> added;
          if (d.data case LibraryDragData(:final paths)) {
            added = await addLibraryFiles(context, app, paths, parent: parent);
          } else {
            final path = d.data is LibraryDragData
                ? (d.data as LibraryDragData).paths.single
                : (d.data as _LibraryTemplate).path;
            final opened = await bringTemplate(app, path);
            added = [if (opened != null) ItemReference.composition(opened)];
          }
          if (added.isEmpty) return;
          app.notifyDocumentChanged();
          if (mounted) _showItems(added);
        } catch (_) {
          app.postNotice(l10n.assetsUnavailable);
        }
      },
      builder: (context, over, _) =>
          _dropFrame(context, over.isNotEmpty, child));

  // Where the panel is.

  FolderReference? get _bin => switch (_itemById[_browse.folder]) {
        ItemReference_Folder(:final field0) => field0,
        _ => null,
      };

  void _rememberProject() {
    _browse
      ..anchor = _anchorId
      ..cursor = _cursorId
      ..query = _searchController.text;
    _browse.selection
      ..clear()
      ..addAll(_selectedIds);
  }

  void _enterFolder(String id, int history) {
    if (id.isNotEmpty &&
        !id.startsWith('~') &&
        _itemById[id] is! ItemReference_Folder) {
      id = '';
    }
    _rememberProject();
    _browse.go(id, _vScroll, history: history);
    for (var at = id; at.isNotEmpty; at = _parents[at] ?? '') {
      _closedFolders.remove(at);
    }
    _labelFilter = null;
    _searchController.text = _browse.query;
    _anchorId = _browse.anchor;
    _cursorId = _browse.cursor;
    _selectedIds
      ..clear()
      ..addAll(_browse.selection.where(_itemById.containsKey));
    _publishPicks();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && !_library && _browse.folder == id) _publishSelection();
    });
    if (!_browse.smart) {
      _boundUi!.projectFolder = _browse.folder;
      _boundUi!.rememberSession();
    }
    _redraw();
  }

  void _toggleMissing() => _enterFolder(
      _missingOnly ? _browse.back.lastOrNull ?? '' : _lost,
      _missingOnly && _browse.back.isNotEmpty ? -1 : 0);

  List<(String, String)> get _trail {
    final b = _browse;
    final top = ('', l10n.panelProject);
    if (b.smart) return [top, (b.folder, _smartName(b.folder))];
    final list = <(String, String)>[];
    var id = b.folder;
    while (id.isNotEmpty && list.length < 128) {
      list.insert(0, (id, _names[id] ?? ''));
      id = _parents[id] ?? '';
    }
    return [top, ...list];
  }

  Widget _folderDrop(String id, Widget child) => DragTarget<Object>(
      onWillAcceptWithDetails: (d) =>
          droppedProjectItems(d.data)?.isNotEmpty == true,
      onAcceptWithDetails: (d) {
        final items = droppedProjectItems(d.data)!;
        if (id.isEmpty) {
          moveProjectItems(context.read<LumitState>(), outermostItems(items));
          _documentChanged(const []);
        } else if (_folders().where((f) => projectItemId(f) == id).firstOrNull
            case final folder?) {
          _fileInto(folder, items);
        }
      },
      builder: (context, over, _) =>
          _dropFrame(context, over.isNotEmpty, child));

  List<_Place> _places() {
    var all = 0, stars = 0, unused = 0;
    final folders = <_Place>[];
    void collect(List<ItemReference> items, String parent) {
      for (final item in items) {
        final id = projectItemId(item);
        if (_starred(id)) stars++;
        if (item is! ItemReference_Folder) {
          all++;
          if (!_used.contains(id)) unused++;
          continue;
        }
        _itemById[id] = item;
        final inside = _childrenOf(item);
        folders.add((
          id: id,
          name: _names[id] ??= _nameOf(item),
          icon: LumitIcons.folder,
          parent: parent,
          count: inside.length
        ));
        collect(inside, id);
      }
    }

    collect(_roots, '');
    _Place place(String id, String name, String icon, int count) =>
        (id: id, name: name, icon: icon, parent: null, count: count);
    return [
      place('', l10n.assetsAllMedia, LumitIcons.allMedia, all),
      ...folders,
      place(_favourites, _smartName(_favourites), LumitIcons.star, stars),
      place(_unused, _smartName(_unused), LumitIcons.unused, unused),
      place(_lost, _smartName(_lost), LumitIcons.missing,
          _missing.values.where((m) => m).length),
    ];
  }

  void _resize(double size) {
    final view = _browse.view;
    _layout.resize(_browse, size, _vScroll,
        _visibleIds.indexOf(_cursorId ?? ''), (i) => _visibleIds[i]);
    if (_browse.view != view) _redraw();
  }

  Widget _tools(LumitTheme t, double width) =>
      _browserHeader(context, _browse, width,
          owner: this,
          clearSelection: _clearPick,
          query: _searchController,
          search: _searchRow(t),
          sorts: [
            (_Sort.manual, l10n.projectSortOrder),
            (_Sort.name, l10n.assetsByName),
            (_Sort.type, l10n.assetsType),
            (_Sort.size, l10n.projectColumnSize),
            (_Sort.fps, l10n.unitFps),
            (_Sort.duration, l10n.duration),
            (_Sort.date, l10n.projectColumnDate),
            (_Sort.used, l10n.assetsRecent),
          ],
          redraw: _redraw);

  /// Leave the rows the open folder shows. The list folds folders open where
  /// they stand; pictures and filmstrips show one folder at a time.
  bool _counts(String id) =>
      _itemById[id] != null && _itemById[id] is! ItemReference_Folder;

  int _filterRows(List<_TreeRow> rows) {
    final b = _browse;
    if (b.folder.isNotEmpty && !b.smart && !_parents.containsKey(b.folder)) {
      b.folder = '';
    }
    final top = b.smart ? '' : b.folder;
    bool inside(String id) {
      if (top.isEmpty) return true;
      var parent = _parents[id] ?? '';
      while (parent.isNotEmpty && parent != top) {
        parent = _parents[parent] ?? '';
      }
      return parent == top;
    }

    final list = b.view == _View.list;
    rows.removeWhere((row) {
      final id = projectItemId(row.item);
      final folder = row.item is ItemReference_Folder;
      if (!inside(id)) return true;
      if (b.kind != null && (folder || _kindOf(row.item, id) != b.kind)) {
        return true;
      }
      return switch (b.folder) {
        _favourites => !_starred(id),
        _unused => folder || _used.contains(id),
        _lost => _missing[id] != true,
        _ when _filtering => (!list || b.flat) &&
            folder &&
            !(_names[id] ?? '').toLowerCase().contains(_search),
        _ when b.flat => folder,
        _ => !list && (_parents[id] ?? '') != b.folder,
      };
    });
    final shown = [for (final row in rows) projectItemId(row.item)];
    return (_filtering || b.smart ? shown : _itemById.keys.where(inside))
        .where(_counts)
        .length;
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

  _Source? _sourceOf(ItemReference item, String id) {
    final poster = _boundUi!.projectPosters[id] ?? 0;
    return switch (item) {
      ItemReference_Composition(:final field0) =>
        _Source(comp: field0, poster: poster),
      ItemReference_Footage(:final field0) => _Source(
          footage: field0,
          path: _paths[id] ??= _pathOf(field0),
          poster: poster),
      _ => null,
    };
  }

  _Kind _kindOf(ItemReference item, String id) => switch (item) {
        ItemReference_Composition() =>
          context.read<LumitState>().compositionKinds[id]?.nodeGraph == true
              ? _Kind.graphs
              : _Kind.comps,
        ItemReference_Footage(:final field0) =>
          _type(_paths[id] ??= _pathOf(field0), _mediaInfo[id]),
        _ => _Kind.other,
      };

  /// The first few things in a folder with a picture to show.
  List<(String, _Source)> _inside(ItemReference_Folder folder) {
    final found = <(String, _Source)>[];
    void walk(List<ItemReference> items) {
      for (final item in items) {
        if (found.length == 4) return;
        final id = projectItemId(item);
        if (item is ItemReference_Folder) {
          walk(_childrenOf(item));
        } else if (_missing[id] != true &&
            !const {_Kind.audio, _Kind.other}.contains(_kindOf(item, id))) {
          found.add((id, _sourceOf(item, id)!));
        }
      }
    }

    walk(_childrenOf(folder));
    return found;
  }

  /// Mark the part of a clip that placing it brings in, or none of it.
  void _markPart(List<String> ids, BridgeFootageTrim? range) {
    final app = context.read<LumitState>();
    for (final id in ids) {
      final footage = _footageById[id];
      if (footage == null) continue;
      try {
        footage.setTrim(trimIn: range?.trimIn, trimOut: range?.trimOut);
      } catch (_) {
        continue;
      }
      _trims.remove(id);
    }
    _answered = _revision();
    _answeredFor = ids.toSet();
    app.notifyDocumentChanged();
    _redraw();
  }

  void _measure() {
    var most = 0.0;
    if (_browse.view == _View.strips) {
      for (final id in _visibleIds) {
        final info = _mediaInfo[id];
        most = math.max(
            most,
            info != null
                ? info.isStill
                    ? 0
                    : _seconds(info)
                : _compCells[id]?.seconds ?? 0);
      }
    }
    if (most == _longest.value) return;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted) _longest.value = most;
    });
  }

  Widget _tile(
      ItemReference item, String id, Widget title, bool missing, bool selected,
      {bool strip = false}) {
    final view = strip ? _View.strips : _browse.view;
    final cells = _cellsFor(item, id, missing);
    final tag = _labels[id] ?? 0;
    final inherited = _rowById[id]?.inherited ?? 0;
    final type = _kindOf(item, id);
    final tint = tag != 0
        ? tag
        : inherited != 0
            ? inherited
            : projectDefaultLabel(item, audio: type == _Kind.audio);
    final colour =
        tint == 0 ? null : ThemeScope.of(context).theme.labelColour(tint);
    if (item is ItemReference_Folder) {
      final pictures = _inside(item);
      return _FolderTile(
          key: ValueKey((id, view)),
          view: view,
          title: title,
          count: int.tryParse(cells.items ?? ''),
          tint: _folderColour(ThemeScope.of(context).theme, id, tag),
          selected: selected,
          favourite: _starred(id),
          onStar: () => _toggleStars([id]),
          stamp: [
            for (final (id, source) in pictures)
              '$id ${source.poster} ${_versionOf(id)}'
          ].join(' '),
          pictures: () async => [for (final (_, source) in pictures) source]);
    }
    final footage = item is ItemReference_Footage ? item.field0 : null;
    final info = _mediaInfo[id];
    return _AssetTile(
        key: ValueKey((
          id,
          view,
          _boundUi!.projectPosters[id],
          footage == null ? null : _paths[id],
          missing,
        )),
        version: _versionOf(id),
        view: view,
        title: title,
        icon: switch (type) {
          _Kind.comps => LumitIcons.composition,
          _Kind.graphs => LumitIcons.nodes,
          _Kind.audio => LumitIcons.audioFile,
          _Kind.stills => LumitIcons.still,
          _Kind.video => LumitIcons.footage,
          _Kind.other => LumitIcons.solid,
        },
        type: type,
        source: _sourceOf(item, id) ?? const _Source(),
        tint: colour,
        cells: cells,
        duration: cells.seconds,
        longest: strip ? null : _longest,
        playable: strip && footage != null,
        info: info,
        used: _ranges[id] ?? const [],
        range: footage == null ? null : (_trims[id] ??= footage.trim()),
        onRange: footage == null ? null : (range) => _markPart([id], range),
        selected: selected,
        missing: missing,
        favourite: _starred(id),
        onStar: () => _toggleStars([id]),
        onPosition: (f) => _positions[id] = f,
        onFacts: (f) {
          if (_mediaInfo[id] == null) {
            _mediaInfo[id] = f;
            _bookRebuild();
          }
        });
  }

  int _versionOf(String id) => math.max(_cleared, _edits[id] ?? 0);
}
