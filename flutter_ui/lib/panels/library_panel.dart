part of 'project_panel_frb.dart';

class _LibraryTemplate extends TemplateDragData {
  final Set<String> ids;
  _LibraryTemplate(super.path, super.label, this.ids,
      {super.seconds, super.pictureInput, required super.unpackable});
}

typedef _Listed = ({List<LibraryAsset> items, List<String> keys, bool gone});

String _searchKey(LibraryAsset a) =>
    '${a.name}\n${a.tags}\n${a.path}'.toLowerCase();

int _byKey(LibraryAsset a, String aKey, LibraryAsset b, String bKey) =>
    a.folder != b.folder ? (a.folder ? -1 : 1) : aKey.compareTo(bKey);

Future<_Listed> _listFolder(String top, String id, {required bool deep}) =>
    Isolate.run(() {
      final root = id.split('|').first;
      final found = <(LibraryAsset, String)>[];
      final waiting = [top];
      var gone = false;
      while (waiting.isNotEmpty) {
        final dir = waiting.removeLast();
        final parent = dir == top ? id : '$root|$dir';
        final List<FileSystemEntity> inside;
        try {
          inside = Directory(dir).listSync(followLinks: false);
        } on FileSystemException {
          gone |= dir == top;
          continue;
        }
        for (final f in inside) {
          final name = assetName(f.path);
          if (name.startsWith('.') ||
              f is! Directory && !(f is File && _allowed(f.path))) {
            continue;
          }
          final item = LibraryAsset('$root|${f.path}', name,
              f is Directory ? AssetKind.external : AssetKind.media,
              parent: parent, path: f.path);
          found.add((item, _searchKey(item)));
          if (deep && f is Directory) waiting.add(f.path);
        }
      }
      found.sort((a, b) => _byKey(a.$1, a.$2, b.$1, b.$2));
      return (
        items: [for (final (item, _) in found) item],
        keys: [for (final (_, key) in found) key],
        gone: gone
      );
    });

class _LibraryContents extends StatefulWidget {
  final _Browse browse;
  final _ProjectPanelFrbState owner;
  final ValueChanged<List<ItemReference>> added;
  const _LibraryContents(
      {super.key,
      required this.browse,
      required this.owner,
      required this.added});
  @override
  State<_LibraryContents> createState() => _LibraryContentsState();
}

class _LibraryContentsState extends State<_LibraryContents> {
  late final MediaLibrary lib;
  late final _Browse b;
  Set<String> get selected => b.selection;
  String? anchor, cursor;
  late _BrowserLayout layout;
  bool get connected => find(b.folder)?.kind == AssetKind.external;
  bool get canUse =>
      selected.isNotEmpty &&
      (_picked.every((e) => e.kind == AssetKind.media) ||
          selected.length == 1 && _picked.firstOrNull?.package == true);
  bool get canPlace =>
      canUse && bound.selectedComp != null && !bound.model.isNodeGraph;
  final taps = DoubleTap();
  String? tapped;
  final positions = <String, int>{};
  final scroll = ZoomAnchoredScrollController();
  final search = TextEditingController();
  final focus = ControlFocusNode();
  Map<String, LibraryAsset> get external => b.external;
  List<_Listed> listed = const [];
  final deepLists = <String, Future<_Listed>>{};
  final deepWatchers = <String, StreamSubscription<FileSystemEvent>>{};
  StreamSubscription<FileSystemEvent>? watcher;
  Timer? debounce;
  String query = '';
  bool missing = false;
  int generation = 0, refreshEpoch = 0;
  List<LibraryAsset> current = [];
  Iterable<LibraryAsset> get _picked =>
      selected.map(find).whereType<LibraryAsset>();
  LibraryAsset? find(String id) => lib.entries[id] ?? external[id];
  String get _destination =>
      lib.entries[b.folder]?.kind == AssetKind.folder ? b.folder : '';
  @override
  void initState() {
    super.initState();
    lib = MediaLibrary.current..addListener(_catalogChanged);
    lib.markChanges.addListener(_onMarks);
    final ui = context.read<LumitUiState>();
    b = widget.browse;
    _roots = _connectedRoots;
    query = b.query;
    search.text = query;
    anchor = b.anchor;
    cursor = b.cursor;
    _restoreScroll(scroll, b);

    search.addListener(_search);
    ui.panelSearchRequest.addListener(_focusSearch);
    ui.selectAllRequest.addListener(_selectAll);
    ui.libraryPickRequest.addListener(_reveal);
    bound = ui;
    _open();
  }

  void _open() {
    final library = lib;
    library.ready.then((_) {
      if (!mounted || library != lib) return;
      unawaited(library.refresh());
      if (bound.libraryPickRequest.value != null) {
        _reveal();
      } else {
        _watch();
      }
    });
  }

  late final LumitUiState bound;
  void _reveal() {
    final id = bound.libraryPickRequest.value;
    if (id == null) return;
    lib.ready.then((_) {
      if (!mounted || id != bound.libraryPickRequest.value) return;
      bound.libraryPickRequest.value = null;
      final item = find(id);
      if (item == null) return;
      _enter(item.parent, 0);
      selected.add(id);
      cursor = anchor = id;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          layout.reveal(scroll, current.indexWhere((e) => e.id == id));
        }
      });
    });
  }

  void _focusSearch() {
    if (bound.searchRequestIsFor(Panel.project)) {
      focus.requestFocus();
    }
  }

  void _selectAll() {
    if (!bound.selectAllRequestIsFor(Panel.project)) return;
    selected.addAll(current.map((v) => v.id));
    focus.unfocus();
    _redraw();
  }

  void _clear() {
    selected.clear();
    anchor = cursor = null;
    tapped = null;
  }

  void _search() {
    _clear();
    if (scroll.hasClients) scroll.jumpTo(0);
    generation++;
    debounce?.cancel();
    debounce = Timer(const Duration(milliseconds: 150), _scan);
  }

  Map<String, String> _roots = const {};
  Object? _listing;
  int _listingEpoch = 0;
  Map<String, String> get _connectedRoots => {
        for (final e in lib.entries.values)
          if (e.kind == AssetKind.external) e.id: e.path,
      };

  void _onMarks() {
    if (lib.markChanges.value != null) _redraw();
  }

  void _catalogChanged() {
    final roots = _connectedRoots;
    if (!mapEquals(roots, _roots)) {
      _forgetFolders();
      external.removeWhere((id, _) {
        final root = id.split('|').first;
        return !roots.containsKey(root) || roots[root] != _roots[root];
      });
      _roots = roots;
      listed = const [];
      if (!_gone(b.folder)) _watch();
    }
    _listing = null;
    if (_gone(b.folder)) {
      _enter('', 0);
      return;
    }
    _redraw();
  }

  bool _gone(String id) =>
      id.isNotEmpty && !id.startsWith('~') && find(id) == null;

  void _redraw() {
    if (mounted) setState(() {});
  }

  void _remember() {
    b
      ..query = search.text
      ..anchor = anchor
      ..cursor = cursor
      ..remember(scroll);
  }

  @override
  void dispose() {
    generation++;
    bound.panelSearchRequest.removeListener(_focusSearch);
    bound.selectAllRequest.removeListener(_selectAll);
    bound.libraryPickRequest.removeListener(_reveal);
    watcher?.cancel();
    _forgetFolders();
    debounce?.cancel();
    lib.markChanges.removeListener(_onMarks);
    lib.removeListener(_catalogChanged);
    search.dispose();
    focus.dispose();
    scroll.dispose();
    longest.dispose();
    super.dispose();
  }

  void _enter(String id, int history) {
    if (_gone(id)) id = '';
    b
      ..cursor = cursor
      ..anchor = anchor
      ..query = search.text;
    b.go(id, scroll, history: history);
    b.save();
    anchor = b.anchor;
    cursor = b.cursor;
    _listing = null;
    search.removeListener(_search);
    search.text = b.query;
    search.addListener(_search);
    query = b.query;
    listed = const [];
    _forgetFolders();
    final keep = {for (final (id, _) in _trail) id, ...b.back, ...b.forward};
    external.removeWhere((id, _) => !keep.contains(id));
    debounce?.cancel();
    _watch();
    _redraw();
  }

  void _watch() {
    refreshEpoch++;
    watcher?.cancel();
    missing = false;
    final dir = find(b.folder);
    if (dir?.kind == AssetKind.external) {
      try {
        watcher = Directory(dir!.path).watch().listen((event) {
          debounce?.cancel();
          debounce = Timer(const Duration(milliseconds: 300), _scan);
        }, onError: (_) {
          missing = true;
          _redraw();
        });
      } catch (_) {
        missing = true;
      }
    }
    _scan();
  }

  void _forgetFolders() {
    for (final watcher in deepWatchers.values) {
      watcher.cancel();
    }
    deepWatchers.clear();
    deepLists.clear();
  }

  void _refresh() {
    unawaited(lib.refresh());
    _forgetFolders();
    _watch();
    _redraw();
  }

  Future<_Listed> _deepList(LibraryAsset dir) {
    if (!deepWatchers.containsKey(dir.path)) {
      try {
        deepWatchers[dir.path] =
            Directory(dir.path).watch(recursive: true).listen((_) {
          deepLists.remove(dir.path);
          if (!_searchesDisk) return;
          debounce?.cancel();
          debounce = Timer(const Duration(milliseconds: 300), _scan);
        }, onError: (_) => deepLists.remove(dir.path));
      } catch (_) {
        // Nothing to watch it with, so Refresh reads it again.
      }
    }
    return deepLists[dir.path] ??= _listFolder(dir.path, dir.id, deep: true);
  }

  bool get _searchesDisk => search.text.trim().isNotEmpty && !b.smart;

  Future<void> _scan() async {
    final token = ++generation;
    final requested = search.text;
    final folder = find(b.folder);
    final connected = folder?.kind == AssetKind.external ? folder : null;
    final found = _searchesDisk
        ? await Future.wait([
            if (connected != null)
              _deepList(connected)
            else
              for (final e in lib.entries.values)
                if (e.kind == AssetKind.external && _under(e, b.folder))
                  _deepList(e)
          ])
        : [
            if (connected != null)
              await _listFolder(connected.path, connected.id, deep: false)
          ];
    if (!mounted || token != generation) return;
    final gone = connected != null && found.single.gone;
    if (gone == missing && query == requested && listEquals(found, listed)) {
      return;
    }
    query = requested;
    missing = gone;
    listed = found;
    final chain = {for (final (id, _) in _trail) id, ...b.back, ...b.forward};
    external
      ..removeWhere((id, _) => !chain.contains(id))
      ..addAll({
        for (final list in found)
          for (final item in list.items) item.id: item
      });
    _listing = null;
    _redraw();
  }

  bool _under(LibraryAsset e, String id) {
    if (id.isEmpty || id.startsWith('~')) return true;
    final seen = <String>{};
    while (true) {
      if (e.parent == id) return true;
      if (!seen.add(e.id) || find(e.parent) == null) return false;
      e = find(e.parent)!;
    }
  }

  List<(String, String)> get _trail {
    final top = ('', l10n.assetsLibrary);
    if (b.smart) return [top, (b.folder, _smartName(b.folder))];
    final result = <(String, String)>[];
    var e = find(b.folder);
    while (e != null && e.id != '' && result.length < 128) {
      result.insert(0, (e.id, e.name));
      e = find(e.parent);
    }
    return [top, ...result];
  }

  List<(String, String)> get _folders => [
        ('', l10n.assetsRoot),
        for (final e in lib.entries.values)
          if (e.folder) (e.id, e.name)
      ];
  _Kind _kind(LibraryAsset e) => switch (e.kind) {
        AssetKind.composition => _Kind.comps,
        AssetKind.graph => _Kind.graphs,
        AssetKind.media => _type(e.path, null),
        _ => _Kind.other
      };
  List<LibraryAsset> _results() {
    final needle = query.trim().toLowerCase();
    final deep = needle.isNotEmpty || b.flat || _folds;
    bool wanted(LibraryAsset item, String key) {
      if (needle.isNotEmpty && !key.contains(needle)) return false;
      if (b.kind != null && _kind(item) != b.kind) return false;
      if (b.smart) return item.favourite;
      return needle.isNotEmpty || !b.flat || item.kind != AssetKind.folder;
    }

    bool here(LibraryAsset item) => deep
        ? _under(item, b.folder)
        : item.parent == b.folder || b.folder.isEmpty && lib.lost(item.parent);
    var found = <(LibraryAsset, String)>[];
    for (final item in lib.entries.values) {
      final key = _searchKey(item);
      if (wanted(item, key) && here(item)) found.add((item, key));
    }
    if (b.sort == _Sort.name) {
      found.sort((a, c) => _byKey(a.$1, a.$2, c.$1, c.$2));
    }
    for (final list in listed) {
      final next = [
        for (final (i, item) in list.items.indexed)
          if ((deep || item.parent == b.folder) && wanted(item, list.keys[i]))
            (item, list.keys[i])
      ];
      if (b.sort != _Sort.name) {
        found.addAll(next);
        continue;
      }
      // What is on disk comes sorted already, and may be very long.
      final both = <(LibraryAsset, String)>[];
      var at = 0;
      for (final item in found) {
        while (at < next.length &&
            _byKey(next[at].$1, next[at].$2, item.$1, item.$2) < 0) {
          both.add(next[at++]);
        }
        both.add(item);
      }
      found = both..addAll(next.skip(at));
    }
    if (b.sort == _Sort.type) {
      found.sort((a, c) {
        final kind = _kind(a.$1).index.compareTo(_kind(c.$1).index);
        return kind != 0 ? kind : _byKey(a.$1, a.$2, c.$1, c.$2);
      });
    } else if (b.sort == _Sort.used) {
      mergeSort(found, compare: (a, c) => a.$1.recent.compareTo(c.$1.recent));
    }
    final items = [
      for (final (item, _) in b.down ? found.reversed : found) item
    ];
    final sorted = [
      ...items.where((e) => e.folder),
      ...items.where((e) => !e.folder),
    ];
    final beneath = !deep && !connected && b.kind == null;
    total = (beneath
            ? lib.entries.values.where((e) => _under(e, b.folder))
            : sorted)
        .where((e) => !e.folder)
        .length;
    return _folds ? _nested(sorted) : sorted;
  }

  bool get _folds =>
      b.view == _View.list &&
      !b.flat &&
      !connected &&
      b.kind == null &&
      query.trim().isEmpty;

  int total = 0;
  final depths = <String, int>{};
  List<LibraryAsset> _nested(List<LibraryAsset> items) {
    final inside = <String, List<LibraryAsset>>{};
    for (final e in items) {
      (inside[lib.entries.containsKey(e.parent) ? e.parent : ''] ??= []).add(e);
    }
    final rows = <LibraryAsset>[];
    void add(String id, int depth) {
      for (final e in inside[id] ?? const <LibraryAsset>[]) {
        depths[e.id] = depth;
        rows.add(e);
        if (e.kind == AssetKind.folder &&
            depth < 128 &&
            !b.shut.contains(e.id)) {
          add(e.id, depth + 1);
        }
      }
    }

    add(b.folder, 0);
    return rows;
  }

  Widget _twirl(LumitTheme t, LibraryAsset e) => Padding(
      padding: EdgeInsetsDirectional.only(
          start: math.min(math.min(depths[e.id] ?? 0, 5) * projectIndentPerDepth,
              math.max(0, layout.width - 150)),
          end: projectRowGap),
      child: SizedBox(
          width: projectRowIconSize,
          child: e.kind != AssetKind.folder
              ? null
              : projectTwirl(
                  t,
                  'library-twirl-${e.id}',
                  !b.shut.contains(e.id),
                  () => _fold(e.id, !b.shut.contains(e.id)))));

  void _fold(String id, bool shut) {
    shut ? b.shut.add(id) : b.shut.remove(id);
    b.save();
    _redraw();
  }

  (Set<String>, String?, String?) _beforeBox = (const {}, null, null);
  Set<String> _boxedOnto = const {};

  void _boxSelect(Rect box, Set<Object> _) {
    final boxed = [for (final i in layout.intersecting(box)) current[i].id];
    final next = {..._boxedOnto, ...boxed};
    if (setEquals(next, selected)) return;
    selected
      ..clear()
      ..addAll(next);
    if (boxed.isNotEmpty) anchor = cursor = boxed.last;
    _redraw();
  }

  void _select(LibraryAsset e,
      {bool keyboardMove = false, bool replace = false}) {
    final keys = HardwareKeyboard.instance;
    cursor = e.id;
    final from = current.indexWhere((v) => v.id == anchor);
    if (!replace && keys.isShiftPressed && from >= 0) {
      final to = current.indexOf(e);
      selected
        ..clear()
        ..addAll(current
            .sublist(math.min(from, to), math.max(from, to) + 1)
            .map((v) => v.id));
    } else if (!keyboardMove && (keys.isControlPressed || keys.isMetaPressed)) {
      if (!selected.remove(e.id)) selected.add(e.id);
      anchor = e.id;
    } else {
      selected
        ..clear()
        ..add(e.id);
      anchor = e.id;
    }
    focus.unfocus();
    _redraw();
  }

  void _deleteSelected() {
    if (selected.isEmpty &&
        b.folder != '' &&
        HardwareKeyboard.instance
            .isLogicalKeyPressed(LogicalKeyboardKey.backspace)) {
      _enter(find(b.folder)?.parent ?? '', 0);
      return;
    }
    if (selected.isNotEmpty && selected.every(lib.entries.containsKey)) {
      _remove();
    }
  }

  bool _onKey(LogicalKeyboardKey key) {
    final keys = HardwareKeyboard.instance;
    if (keys.isControlPressed || keys.isAltPressed || keys.isMetaPressed) {
      return false;
    }
    final e = _picked.firstOrNull;
    if (key == LogicalKeyboardKey.enter) {
      if (e != null && selected.length == 1) _use(e);
    } else if (key == LogicalKeyboardKey.f2 &&
        e != null &&
        selected.length == 1 &&
        lib.entries.containsKey(e.id)) {
      _editName(e);
    } else if (_folds &&
        e?.kind == AssetKind.folder &&
        selected.length == 1 &&
        (key == LogicalKeyboardKey.arrowLeft ||
            key == LogicalKeyboardKey.arrowRight)) {
      _fold(e!.id, key == LogicalKeyboardKey.arrowLeft);
    } else {
      final from = current.indexWhere((a) => a.id == cursor);
      final delta = layout.step(from, key);
      if (delta == 0 || current.isEmpty) return false;
      final index = from < 0 ? 0 : (from + delta).clamp(0, current.length - 1);
      _select(current[index], keyboardMove: true);
      layout.reveal(scroll, index);
    }
    return true;
  }

  Widget _drop(String folder, Widget child, {bool moves = true}) =>
      folder.isNotEmpty && lib.entries[folder]?.kind != AssetKind.folder
          ? child
          : _saveTarget(context, folder, child, moves: moves);
  Future<List<_Source>> _inside(LibraryAsset folder) async {
    var items = folder.kind == AssetKind.external
        ? (await _listFolder(folder.path, folder.id, deep: false)).items
        : [
            for (final e in lib.entries.values)
              if (!e.folder && _under(e, folder.id)) e
          ];
    items = [
      for (final e in items)
        if (!e.folder && _kind(e) != _Kind.audio) e
    ];
    return [for (final e in items.take(4)) _sourceOf(e)];
  }

  _Source _sourceOf(LibraryAsset e) =>
      _Source(path: lib.resolve(e), package: e.package, poster: e.poster);

  Widget _tile(LumitTheme t, LibraryAsset e, bool pick, {bool strip = false}) {
    final view = strip ? _View.strips : b.view;
    final type = _kind(e);
    final saved = lib.entries.containsKey(e.id);
    final title = Directionality(
        textDirection: nameDirection(e.name) ?? Directionality.of(context),
        child: MiddleEllipsis(e.name,
            style: t.body
                .copyWith(color: pick ? t.textPrimary : t.textSecondary)));
    final star = saved ? () => _star(e) : null;
    final twirl = _folds && !strip ? _twirl(t, e) : null;
    if (e.folder) {
      return _FolderTile(
          key: ValueKey((e.id, view)),
          view: view,
          title: title,
          twirl: twirl,
          connected: saved && e.kind == AssetKind.external,
          tint: _folderColour(t, e.id),
          count: e.kind == AssetKind.external ? null : folderCounts[e.id] ?? 0,
          selected: pick,
          favourite: e.favourite,
          onStar: star,
          stamp: (refreshEpoch, _listingEpoch),
          pictures: () => _inside(e));
    }
    final path = lib.resolve(e);
    final tile = _AssetTile(
        key: ValueKey((e.id, path, e.poster, view, refreshEpoch)),
        view: view,
        title: title,
        twirl: twirl,
        icon: switch (type) {
          _Kind.audio => LumitIcons.audioFile,
          _Kind.stills => LumitIcons.still,
          _Kind.comps => LumitIcons.composition,
          _Kind.graphs => LumitIcons.nodes,
          _ => LumitIcons.footage,
        },
        type: type,
        source: _sourceOf(e),
        duration: e.seconds,
        longest: strip ? null : longest,
        info: facts[path],
        onFacts: (info) => _learn(path, info),
        range: lib.marks[path],
        onRange: e.kind == AssetKind.media
            ? (range) => lib.mark(path, range)
            : null,
        detail: switch (e.kind) {
          AssetKind.media => '',
          _ => _kindName(type),
        },
        selected: pick,
        favourite: e.favourite,
        onStar: star,
        onPosition: (f) => positions[e.id] = f);
    return view == _View.list
        ? HoverFill(
            selected: pick, inset: true, child: SizedBox.expand(child: tile))
        : tile;
  }

  final facts = <String, BridgeMediaInfo>{};
  final longest = ValueNotifier<double>(0);
  void _learn(String path, BridgeMediaInfo info) {
    if (facts[path] == info) return;
    facts[path] = info;
    if (!info.isStill && mounted) _redraw();
    if (!info.isStill && _seconds(info) > longest.value) {
      longest.value = _seconds(info);
    }
  }

  void _measure() {
    var most = 0.0;
    for (final e in current) {
      final info = e.package || e.folder ? null : facts[lib.resolve(e)];
      most = math.max(most,
          info?.isStill == true ? 0 : math.max(e.seconds, _seconds(info)));
    }
    if (most == longest.value) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) longest.value = most;
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  Widget _item(BuildContext context, int index) {
    final e = current[index];
    final t = ThemeScope.of(context).theme;
    final pick = selected.contains(e.id);
    final card = Semantics(
        container: true,
        button: true,
        selected: pick,
        value: e.folder && e.favourite ? l10n.assetsFavourites : null,
        child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () {
              final open = taps.tap() && tapped == e.id;
              tapped = e.id;
              _select(e);
              if (open && selected.length == 1) _use(e);
            },
            onSecondaryTapUp: (d) {
              if (!pick) _select(e, keyboardMove: true, replace: true);
              _menu(e, d.globalPosition);
            },
            child: _tile(t, e, pick)));
    final group = pick && selected.length > 1;
    final payload = group ? _groupPayload : _payload([e]);
    final child = e.folder
        ? _drop(e.id, card)
        : _folds
            ? _drop(e.parent, card)
            : card;
    if (payload == null) return child;
    return LiftDraggable<Object>(
        key: ValueKey(e.id),
        data: payload,
        feedback: FloatSurface(
            child: Padding(
                padding: const EdgeInsets.all(7),
                child: Text(
                    group ? l10n.projectItemCount(selected.length) : e.name,
                    style: t.body))),
        child: child);
  }

  Object? _groupPayload;
  Object? _payload(List<LibraryAsset> items) {
    if (items.isEmpty) return null;
    final first = items.first;
    final ids = items.map((e) => e.id).where(lib.entries.containsKey).toSet();
    if (first.folder ||
        items.length > 1 && items.any((e) => e.kind != AssetKind.media)) {
      return ids.length == items.length ? _FolderMove(ids) : null;
    }
    final label =
        items.length > 1 ? l10n.projectItemCount(items.length) : first.name;
    if (first.package) {
      return _LibraryTemplate(lib.resolve(first), label, ids,
          seconds: first.seconds, pictureInput: first.input, unpackable: first.kind == AssetKind.composition);
    }
    return LibraryDragData(items.map(lib.resolve).toList(), ids.toList(), label);
  }

  final folderCounts = <String, int>{};

  int get _at => current.indexWhere((e) => e.id == cursor);
  void _hold() => layout.hold(b, scroll, _at, (i) => current[i].id);
  void _resize(double size) {
    final view = b.view;
    layout.resize(b, size, scroll, _at, (i) => current[i].id);
    if (b.view != view) _redraw();
  }

  Widget _tree() => widget.owner._tree(this);
  Widget _tools(LumitTheme t, double width) => _browserHeader(context, b, width,
      owner: widget.owner,
      clearSelection: _clear,
      query: search,
      search: SizedBox(
          height: wellHeight,
          child: HouseTextField(
              key: const ValueKey('library-search'),
              controller: search,
              focusNode: focus,
              hint: l10n.assetsSearch,
              width: double.infinity,
              leading: glyph.LumitIcon(LumitIcons.search,
                  size: 12, colour: t.textMuted),
              padding: const EdgeInsets.symmetric(horizontal: 6))),
      sorts: [
        (_Sort.name, l10n.assetsByName),
        (_Sort.type, l10n.assetsType),
        (_Sort.added, l10n.assetsNewest),
        (_Sort.used, l10n.assetsRecent),
      ],
      redraw: _redraw);

  Widget _addButton(LumitTheme t) => Builder(
      builder: (context) => HouseButton(
          frameless: true,
          small: true,
          onPressed: () {
            final box = context.findRenderObject() as RenderBox;
            _options(context, box.localToGlobal(Offset.zero), _addMenu);
          },
          child: Row(mainAxisSize: MainAxisSize.min, children: [
            glyph.LumitIcon(LumitIcons.import,
                size: 14, colour: t.textSecondary),
            const SizedBox(width: 6),
            ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 59),
                child: Text(l10n.fxAdd,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.body)),
            const SizedBox(width: 5),
            Caret(colour: t.textMuted)
          ])));

  Widget _info(LumitTheme t, LibraryAsset item) {
    final path = item.path.isEmpty ? null : lib.resolve(item);
    final kind = switch (item.kind) {
      AssetKind.media =>
        item.managed ? l10n.assetsManaged : l10n.assetsReference,
      AssetKind.folder => l10n.projectItemCount(folderCounts[item.id] ?? 0),
      AssetKind.external => l10n.assetsExternal,
      _ => _kindName(_kind(item)),
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
      decoration: BoxDecoration(
          border: Border(top: BorderSide(width: t.m.edge, color: t.m.line))),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        LayoutBuilder(
            builder: (_, box) => Row(children: [
                  Expanded(
                      child: MiddleEllipsis(item.name, style: t.bodyPrimary)),
                  if (box.maxWidth >= 240 || path == null) ...[
                    const SizedBox(width: 8),
                    ConstrainedBox(
                        constraints:
                            BoxConstraints(maxWidth: box.maxWidth * .4),
                        child: Text(kind,
                            style: t.kicker,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis)),
                  ]
                ])),
        if (path != null)
          MiddleEllipsis(path, style: t.body.copyWith(color: t.textMuted)),
        if (item.tags.isNotEmpty)
          Text(item.tags,
              maxLines: 1, overflow: TextOverflow.ellipsis, style: t.kicker),
      ]),
    );
  }

  Widget _bar(LumitTheme t, double width) {
    final item = _picked.firstOrNull;
    final use = canUse && item != null && boundState.project != null;
    final small = width < 320;
    final sized = width >= (use ? 520 : 210);
    final picked = _picked.where((e) => !e.folder).length;
    final count = Flexible(
        child: Text(
            picked > 1
                ? l10n.projectPickedCount(picked, total)
                : l10n.projectItemCount(total),
            style: t.kicker,
            maxLines: 1,
            overflow: TextOverflow.ellipsis));
    return Container(
        height: projectBarHeight(t),
        padding: const EdgeInsets.symmetric(horizontal: 5),
        decoration: BoxDecoration(
            border: Border(top: BorderSide(width: t.m.edge, color: t.m.line))),
        child: Row(children: [
          if (!connected) ...[
            if (width >= 410)
              _addButton(t)
            else
              _button(t, l10n.assetsAdd, LumitIcons.import,
                  (at) => _options(context, at, _addMenu)),
            _button(
                t, l10n.assetsNew, LumitIcons.newFolder, (_) => _newFolder()),
            if (width >= 285)
              _button(
                  t, l10n.assetsConnect, LumitIcons.link, (_) => _connect()),
          ] else
            _button(t, l10n.assetsRefresh, LumitIcons.loop, (_) => _refresh()),
          if (lib.busy)
            _button(t, l10n.assetsCancel, LumitIcons.stop, (_) => lib.cancel()),
          Expanded(
              child: LayoutBuilder(
                  builder: (_, box) => box.maxWidth < 54
                      ? const SizedBox.shrink()
                      : Padding(
                          padding: const EdgeInsets.symmetric(horizontal: 6),
                          child: Row(
                              mainAxisAlignment: use
                                  ? MainAxisAlignment.start
                                  : MainAxisAlignment.end,
                              children: [
                                if (sized && !use && box.maxWidth >= 104) ...[
                                  _sizeSlider(t, b, _resize),
                                  const SizedBox(width: 12),
                                ],
                                count,
                              ])))),
          if (use) ...[
            if (sized) ...[
              _sizeSlider(t, b, _resize),
              const SizedBox(width: 6),
            ],
            if (small)
              _button(t, l10n.assetsImport, LumitIcons.addToQueue,
                  (_) => _use(item, projectOnly: true))
            else
              ConstrainedBox(
                  constraints: BoxConstraints(maxWidth: width * .38),
                  child: HouseButton(
                      small: true,
                      frameless: canPlace,
                      onPressed: () => _use(item, projectOnly: true),
                      child: Text(l10n.assetsImport,
                          maxLines: 1, overflow: TextOverflow.ellipsis))),
            if (canPlace) const SizedBox(width: 4),
            if (canPlace && width >= 208)
              ConstrainedBox(
                  constraints: BoxConstraints(maxWidth: width * .26),
                  child: LumitTooltip(
                      message: l10n.assetsPlace,
                      child: HouseButton(
                          small: true,
                          onPressed:
                              canPlace ? () => _use(item, place: true) : null,
                          child: Text(l10n.sourceInsert,
                              maxLines: 1, overflow: TextOverflow.ellipsis))))
            else if (canPlace)
              _button(t, l10n.assetsPlace, LumitIcons.rippleTrim,
                  canPlace ? (_) => _use(item, place: true) : null),
          ]
        ]));
  }

  LumitState get boundState => context.read<LumitState>();

  Widget _empty(LumitTheme t) {
    final failed = lib.failed || missing;
    final filtered = b.smart || search.text.isNotEmpty || b.kind != null;
    return Center(
        child: SingleChildScrollView(
            child: Wrap(
                alignment: WrapAlignment.center,
                crossAxisAlignment: WrapCrossAlignment.center,
                spacing: 6,
                runSpacing: 5,
                children: [
          if (failed || filtered || connected)
            Text(failed ? l10n.assetsUnavailable : l10n.noMatches,
                style: t.body.copyWith(color: t.textMuted))
          else ...[
            HouseButton(
                onPressed: () => _addFiles(false),
                child: Text(l10n.assetsFiles)),
            HouseButton(onPressed: _connect, child: Text(l10n.assetsConnect)),
          ],
          if (missing && lib.entries[b.folder] != null)
            HouseButton(
                onPressed: () => _locate(lib.entries[b.folder]!),
                child: Text(l10n.assetsLocate)),
        ])));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    context
        .select<LumitUiState, CompositionReference?>((ui) => ui.selectedComp);
    context.select<LumitState, ProjectReference?>((app) => app.project);
    return _browserPane(
        b,
        _enter,
        DropTarget(onDragDone: (d) async {
          if (connected) {
            boundState.postNotice(l10n.assetsExternal);
            return;
          }
          final app = boundState;
          final dest = _destination;
          await _addPaths(app, await droppedPaths(d.files), dest);
        }, child: LayoutBuilder(builder: (context, box) {
          final width = box.maxWidth;
          final height = box.maxHeight;
          final room = height >= 146;
          b.nav.beside = b.tree && width >= _treeRoom;
          final listing = (
            b.folder,
            b.flat,
            _folds ? b.shut.length : null,
            b.sort,
            b.down,
            query,
            b.kind
          );
          if (listing != _listing) {
            _listing = listing;
            _listingEpoch++;
            current = _results();
            _measure();
            folderCounts.clear();
            for (final e in lib.entries.values) {
              folderCounts.update(e.parent, (n) => n + 1, ifAbsent: () => 1);
            }
            if (selected.isNotEmpty) {
              selected.retainAll(current.map((e) => e.id).toSet());
            }
          }
          _groupPayload =
              selected.length > 1 ? _payload(_picked.toList()) : null;
          return ValueListenableBuilder<double>(
              valueListenable: b.zoom,
              builder: (context, _, __) {
                layout = _BrowserLayout(
                    b, _besideWidth(b, width), current.length,
                    folders: current.takeWhile((e) => e.folder).length,
                    rtl: Directionality.of(context) == TextDirection.rtl)
                  ..anchor(b, scroll, (i) => current[i].id);
                final item = _picked.firstOrNull;
                final body = GestureDetector(
                    behavior: HitTestBehavior.opaque,
                    onTap: () {
                      _clear();
                      focus.unfocus();
                      _redraw();
                    },
                    onSecondaryTapUp: (d) =>
                        _options(context, d.globalPosition, [
                          if (!connected) ...[..._addMenu, ('', null, null)],
                          (l10n.assetsRefresh, _refresh, null),
                          (
                            l10n.assetsInfo,
                            () {
                              b.info = !b.info;
                              b.save();
                              _redraw();
                            },
                            b.info
                          ),
                        ]),
                    child: current.isEmpty
                        ? _empty(t)
                        : RowMarquee(
                            scroll: scroll,
                            onStart: (additive) {
                              focus.unfocus();
                              _beforeBox = ({...selected}, anchor, cursor);
                              _boxedOnto = additive ? {...selected} : const {};
                            },
                            onCancel: () {
                              final (ids, from, to) = _beforeBox;
                              selected
                                ..clear()
                                ..addAll(ids);
                              anchor = from;
                              cursor = to;
                              _redraw();
                            },
                            onSelect: _boxSelect,
                            child: layout.content(
                                scroll,
                                current.length,
                                (context, i) =>
                                    NoRowMarquee(child: _item(context, i)))));
                return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (height > 120 || width >= 478 && height > 90)
                        _tools(t, width),
                      Expanded(
                          child: _besideTree(
                              context,
                              b,
                              width,
                              _redraw,
                              _tree,
                              Column(
                                  crossAxisAlignment:
                                      CrossAxisAlignment.stretch,
                                  children: [
                                    if (_navigates(b) && room)
                                      _navigation(
                                          context, b, _trail, _enter, _drop),
                                    Expanded(
                                        child: _drop(b.folder, body,
                                            moves: !b.flat &&
                                                query.trim().isEmpty)),
                                    if (b.strip &&
                                        !b.strips &&
                                        selected.length == 1 &&
                                        item != null &&
                                        !item.folder &&
                                        height >= 300 &&
                                        _kind(item) != _Kind.stills)
                                      _selectionStrip(
                                          t,
                                          _tile(t, item, false, strip: true),
                                          _payload([item]),
                                          item.name),
                                  ]))),
                      if (height > 360 &&
                          selected.length == 1 &&
                          item != null &&
                          (b.info || b.byType && _kind(item) == _Kind.stills))
                        _info(t, item),
                      if (lib.busy && room)
                        ValueListenableBuilder<double>(
                            valueListenable: lib.progress,
                            builder: (_, v, __) =>
                                HouseProgressBar(fraction: v)),
                      _bar(t, width),
                    ]);
              });
        })));
  }
}

class _FolderMove {
  final Set<String> ids;
  const _FolderMove(this.ids);
}
