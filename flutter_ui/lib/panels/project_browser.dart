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
    _show(_tabs[1]);
  }

  // The switch at the top: Project, Library, then the folders opened by
  // themselves.

  void _show(_Browse next) {
    if (next == _shown) return;
    _searchFocus.unfocus();
    if (!_shown.library) {
      if (_vScroll.hasClients) {
        _browse.offsets[_browse.folder] = _vScroll.offset;
      }
      _browse.query = _searchController.text;
    }
    _shown = next;
    if (!next.library) {
      if (next != _browse) {
        _browse = next;
        _labelFilter = null;
        _search = next.query.trim().toLowerCase();
        _searchController.text = next.query;
        _clearPick();
      }
      _restoreScroll(_vScroll, next);
      _scheduleUsage();
    }
    _rememberTabs();
    _redraw();
  }

  void _openTab(String id, {bool library = false}) {
    var tab = _tabs.where((b) => b.own && b.root == id).firstOrNull;
    if (tab == null) {
      tab = _Browse(_boundUi!.workspace,
          library: library, root: id, like: _tabs[library ? 1 : 0]);
      _tabs.add(tab);
    }
    _show(tab);
  }

  void _closeTab(_Browse tab) {
    final home = _tabs[tab.library ? 1 : 0];
    if (_browse == tab && _shown != tab) _leaveTab(_tabs.first);
    if (_shown == tab) _show(home);
    _tabs.remove(tab);
    tab
      ..forget()
      ..zoom.dispose();
    _rememberTabs();
    _redraw();
  }

  /// Go back to [next] without telling anyone yet: a build may be running.
  void _leaveTab(_Browse next) {
    _browse = next;
    _search = '';
    _searchController.text = '';
    _anchorId = _cursorId = null;
    _selectedIds.clear();
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _publishPicks();
      _publishSelection();
    });
  }

  void _rememberTabs() {
    final ui = _boundUi!;
    ui.projectTabs = [
      for (final b in _tabs)
        if (b.own && !b.library) b.root
    ];
    ui.projectFolder = _tabs.first.smart ? '' : _tabs.first.folder;
    ui.rememberSession();
    ui.workspace.assetBrowser
      ..['library_tabs'] = [
        for (final b in _tabs)
          if (b.own && b.library) b.root
      ]
      ..['shown'] = _shown._key;
    ui.workspace.save();
  }

  /// Bring the switch in line with the project and Library that are open: the
  /// folders this project had open, and none that have since gone.
  void _syncTabs() {
    final ui = _boundUi!;
    if (_tabsOf != ui.projectSession) {
      _tabsOf = ui.projectSession;
      final shown = ui.workspace.assetBrowser['shown'];
      for (final b in _tabs.where((b) => b.own && !b.library).toList()) {
        if (_browse == b) _leaveTab(_tabs.first);
        if (_shown == b) _shown = _tabs.first;
        _tabs.remove(b);
      }
      _tabs.first
        ..folder = ui.projectFolder
        ..back.clear()
        ..forward.clear()
        ..offsets.clear();
      final saved = ui.workspace.assetBrowser['library_tabs'];
      final open = {for (final b in _tabs) b.root};
      for (final (id, library) in [
        for (final id in ui.projectTabs) (id, false),
        if (!kIsWeb && saved is List)
          for (final id in saved.whereType<String>()) (id, true),
      ]) {
        if (id.isEmpty || !open.add(id)) continue;
        _tabs.add(_Browse(ui.workspace,
            library: library, root: id, like: _tabs[library ? 1 : 0]));
      }
      if (!_tabsRead) {
        _tabsRead = true;
        _shown = _tabs
                .where((b) => b._key == shown && (!kIsWeb || !b.library))
                .firstOrNull ??
            _shown;
        if (!_shown.library) _browse = _shown;
      }
    }
    final lib = kIsWeb ? null : MediaLibrary.current;
    if (_heardLibrary != lib) {
      if (_heardLibrary != null) {
        final showingLibrary = _shown.library;
        final old = _tabs.where((b) => b.library).toList();
        _tabs.removeWhere((b) => b.library);
        final home = _Browse(ui.workspace, library: true);
        _tabs.insert(1, home);
        if (showingLibrary) _shown = home;
        final saved = ui.workspace.assetBrowser['library_tabs'];
        if (saved is List) {
          for (final id in saved.whereType<String>().toSet()) {
            if (id.isNotEmpty) {
              _tabs.add(_Browse(ui.workspace, library: true, root: id, like: home));
            }
          }
        }
        WidgetsBinding.instance.addPostFrameCallback((_) {
          for (final b in old) {
            b.zoom.dispose();
          }
        });
      }
      _heardLibrary?.removeListener(_redraw);
      _heardLibrary = lib;
      lib?.addListener(_redraw);
    }
    if (_tabs.length == 2) return;
    final folders = {for (final f in _folders()) projectItemId(f)};
    for (final b in _tabs.skip(2).toList()) {
      if (b.library
          ? lib != null && (!lib.loaded || lib.entries.containsKey(b.root))
          : folders.contains(b.root)) {
        continue;
      }
      if (_browse == b) _leaveTab(_tabs.first);
      if (_shown == b) _shown = _tabs[b.library ? 1 : 0];
      _tabs.remove(b);
      SchedulerBinding.instance.addPostFrameCallback((_) {
        b.forget();
        if (mounted) _rememberTabs();
      });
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

  List<_Tab> _tabList() {
    final lib = _heardLibrary;
    final folders = _tabs.any((b) => b.own && !b.library)
        ? {for (final f in _folders()) projectItemId(f): f}
        : const <String, ItemReference>{};
    String name(_Browse b) => b.library
        ? b.own
            ? lib?.entries[b.root]?.name ?? ''
            : l10n.assetsLibrary
        : b.own
            ? _names[b.root] ??= switch (folders[b.root]) {
                final folder? => _nameOf(folder),
                _ => '',
              }
            : l10n.panelProject;
    Widget drop(_Browse b, Widget child) {
      if (b == _shown) return child;
      if (b.library) {
        return _saveTarget(context, b.root, child,
            onSaved: _shown.library ? null : () => _show(b));
      }
      return _shown.library
          ? _libraryDrop(b.root, child)
          : _folderDrop(b.root, child);
    }

    return [
      for (final b in _tabs)
        if (!kIsWeb || !b.library)
          (browse: b, name: name(b), drop: (child) => drop(b, child))
    ];
  }

  Widget _switch() => _tabRow(context, _tabList(), _shown, _show, _closeTab);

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
          if (d.data case LibraryDragData(:final paths, arrangement: false)) {
            added = (await importLibraryFiles(app, paths, parent: parent))
                .map(ItemReference.footage)
                .toList();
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
      builder: (_, over, __) =>
          HoverFill(selected: over.isNotEmpty, child: child));

  // Where the panel is.

  FolderReference? get _bin => switch (_itemById[_browse.folder]) {
        ItemReference_Folder(:final field0) => field0,
        _ => null,
      };

  void _enterFolder(String id, int history) {
    if (id.isNotEmpty &&
        !id.startsWith('~') &&
        _itemById[id] is! ItemReference_Folder) {
      id = _browse.root;
    }
    _browse.go(id, _vScroll, history: history);
    for (var at = id; at.isNotEmpty; at = _parents[at] ?? '') {
      _closedFolders.remove(at);
    }
    _labelFilter = null;
    _searchController.clear();
    _clearPick();
    if (!_browse.own && !_browse.smart) {
      _boundUi!.projectFolder = _browse.folder;
      _boundUi!.rememberSession();
    }
    _redraw();
  }

  void _toggleMissing() => _enterFolder(
      _missingOnly ? _browse.back.lastOrNull ?? _browse.root : _lost,
      _missingOnly && _browse.back.isNotEmpty ? -1 : 0);

  List<(String, String)> get _trail {
    final b = _browse;
    final top = (b.root, b.own ? _names[b.root] ?? '' : l10n.panelProject);
    if (b.smart) return [top, (b.folder, _smartName(b.folder))];
    final list = <(String, String)>[];
    var id = b.folder;
    while (id.isNotEmpty && id != b.root && list.length < 128) {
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
          HoverFill(selected: over.isNotEmpty, child: child));

  List<_Place> _places() {
    var stars = 0, unused = 0;
    (List<_Place>, int) under(List<ItemReference> items, int depth) {
      final rows = <_Place>[];
      var count = 0;
      for (final item in items) {
        final id = projectItemId(item);
        if (_starred(id)) stars++;
        if (item is! ItemReference_Folder) {
          count++;
          if (!_used.contains(id)) unused++;
          continue;
        }
        final inside = _childrenOf(item);
        final (below, held) = under(inside, depth + 1);
        rows.add((
          id: id,
          name: _names[id] ??= _nameOf(item),
          icon: LumitIcons.folder,
          depth: depth,
          count: inside.length,
          folds: below.isNotEmpty
        ));
        rows.addAll(below);
        count += held;
      }
      return (rows, count);
    }

    final (folders, all) = under(_roots, 0);
    _Place place(String id, String name, String icon, int count) =>
        (id: id, name: name, icon: icon, depth: 0, count: count, folds: false);
    return [
      place('', l10n.assetsAllMedia, LumitIcons.allMedia, all),
      ...folders,
      place(_favourites, _smartName(_favourites), LumitIcons.star, stars),
      place(_unused, _smartName(_unused), LumitIcons.unused, unused),
      place(_lost, _smartName(_lost), LumitIcons.missing,
          _missing.values.where((m) => m).length),
    ];
  }

  Widget _tree() => _Places(_browse, _places(),
      go: (id) => _enterFolder(id, 0),
      fold: (id) {
        if (!_browse.shut.remove(id)) _browse.shut.add(id);
        _redraw();
      },
      open: _openTab,
      menu: (id, at) {
        if (_itemById[id] case final folder?) _itemMenu(folder, at);
      },
      drop: _folderDrop);

  void _resize(double size) => _layout.resize(_browse, size, _vScroll,
      _visibleIds.indexOf(_cursorId ?? ''), () => _layout);

  Widget _tools(LumitTheme t, double width) =>
      _browserHeader(context, _browse, width,
          tabs: _switch(),
          tabCount: _tabs.length,
          search: _searchRow(t),
          focus: _searchFocus,
          query: _searchController,
          places: _places,
          place: _browse.folder.isEmpty ? l10n.assetsAllMedia : _trail.last.$2,
          go: (id) => _enterFolder(id, 0),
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
  void _filterRows(List<_TreeRow> rows) {
    final b = _browse;
    if (b.folder.isNotEmpty && !b.smart && !_parents.containsKey(b.folder)) {
      b.folder = b.root;
    }
    final top = b.smart ? b.root : b.folder;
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

  _Range? _rangeOf(FootageReference footage, String id, double seconds) {
    final trim = _trims[id] ??= footage.trim();
    double? at(BridgeRational? t) =>
        t == null || t.den == 0 ? null : t.num / t.den;
    final (from, to) = (at(trim.trimIn), at(trim.trimOut));
    return from == null && to == null
        ? null
        : (from: from ?? 0, to: to ?? seconds);
  }

  /// Mark the part of a clip that placing it brings in, or none of it.
  void _markPart(List<String> ids, _Range? range) {
    final app = context.read<LumitState>();
    for (final id in ids) {
      final footage = _footageById[id];
      if (footage == null) continue;
      try {
        if (range == null) {
          footage.setTrim();
        } else if (_mediaInfo[id] case final info?) {
          markFootage(footage, info, range);
        }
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

  Widget _tile(ItemReference item, String id, Widget title, bool missing,
      bool selected) {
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
          key: ValueKey((id, _browse.view)),
          view: _browse.view,
          title: title,
          count: int.tryParse(cells.items ?? ''),
          tint: colour,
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
    final seconds = cells.seconds > 0
        ? cells.seconds
        : info?.isStill == true
            ? 0.0
            : _seconds(info);
    return _AssetTile(
        key: ValueKey((
          id,
          _browse.view,
          _boundUi!.projectPosters[id],
          footage == null ? null : _paths[id],
          missing,
        )),
        version: _versionOf(id),
        view: _browse.view,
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
        longest: _longest,
        info: info,
        used: _ranges[id] ?? const [],
        range: footage == null ? null : _rangeOf(footage, id, seconds),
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
