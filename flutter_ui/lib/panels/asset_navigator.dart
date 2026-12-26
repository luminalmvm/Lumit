part of 'project_panel_frb.dart';

List<_Place> _libraryPlaces(MediaLibrary lib, List<(String, String)> open) {
  final folderCounts = <String, int>{};
  final inside = <String, List<LibraryAsset>>{};
  var all = 0, stars = 0;
  for (final e in lib.entries.values) {
    final parent = lib.entries.containsKey(e.parent) ? e.parent : '';
    folderCounts.update(parent, (n) => n + 1, ifAbsent: () => 1);
    if (e.folder) {
      (inside[parent] ??= []).add(e);
      if (e.kind == AssetKind.external) all++;
    } else {
      all++;
    }
    if (e.favourite) stars++;
  }

  List<_Place> under(String id, int depth) {
    final rows = <_Place>[];
    for (final e in [...?inside[id]]
      ..sort((a, c) => a.name.toLowerCase().compareTo(c.name.toLowerCase()))) {
      final connected = e.kind == AssetKind.external;
      var below = depth > 64 ? const <_Place>[] : under(e.id, depth + 1);
      if (connected) {
        below = [
          for (final (i, (id, name))
              in open.where((v) => v.$1.startsWith('${e.id}|')).indexed)
            (
              id: id,
              name: name,
              icon: LumitIcons.folder,
              depth: depth + 1 + i,
              count: null,
              folds: false
            )
        ];
      }
      rows.add((
        id: e.id,
        name: e.name,
        icon: LumitIcons.folder,
        depth: depth,
        count: connected ? null : folderCounts[e.id] ?? 0,
        folds: below.isNotEmpty
      ));
      rows.addAll(below);
    }
    return rows;
  }

  return [
    (
      id: '',
      name: l10n.assetsAllMedia,
      icon: LumitIcons.allMedia,
      depth: 0,
      count: all,
      folds: false
    ),
    ...under('', 0),
    (
      id: _favourites,
      name: _smartName(_favourites),
      icon: LumitIcons.star,
      depth: 0,
      count: stars,
      folds: false
    ),
  ];
}

typedef _Node = ({_Browse scope, _Place place, bool pin});

extension _AssetNavigator on _ProjectPanelFrbState {
  List<String> _pins(_Browse b) {
    if (!b.library) return _boundUi!.projectPins;
    final saved = b.workspace.assetBrowser['library_tabs'];
    return saved is List ? saved.whereType<String>().toList() : const [];
  }

  String _pinLabel(_Browse b, String id) =>
      _pins(b).contains(id) ? l10n.assetsUnpinFolder : l10n.assetsPinFolder;
  void _pin(_Browse b, String id) {
    final pins = [..._pins(b)];
    if (!pins.remove(id)) pins.add(id);
    if (b.library) {
      b.workspace.assetBrowser['library_tabs'] = pins;
      b.save();
    } else {
      _boundUi!.projectPins = pins;
      _boundUi!.rememberSession();
    }
    _redraw();
  }

  void _visit(_Browse b, String id) {
    _nav.overlay = false;
    if (id != b.folder) {
      if (!b.library) {
        _enterFolder(id, 0);
      } else if (_libraryState case final live?) {
        live._enter(id, 0);
      } else {
        b.go(id, null);
        b.save();
      }
    }
    if (_shown != b) {
      _show(b);
    } else {
      _redraw();
    }
  }

  Widget _tree([_LibraryContentsState? live]) {
    final t = ThemeScope.of(context).theme;
    final pinned = <_Node>[], rows = <_Node>[];
    void section(_Browse b, List<_Place> places) {
      final pins = _pins(b).toSet();
      final title = b.library ? l10n.assetsLibrary : l10n.panelProject;
      final root = (
        id: '',
        name: title,
        depth: 0,
        icon: b.library ? LumitIcons.folders : LumitIcons.allMedia,
        folds: true,
        count: places.first.count
      );
      rows.add((scope: b, place: root, pin: false));
      int? under = b.shut.contains('') ? -1 : null;
      for (final p in [
        ...places.where((v) => v.id.startsWith('~')),
        ...places.skip(1).where((v) => !v.id.startsWith('~'))
      ]) {
        if (pins.contains(p.id)) pinned.add((scope: b, place: p, pin: true));
        if (under != null && p.depth > under) continue;
        under = p.folds && b.shut.contains(p.id) ? p.depth : null;
        rows.add((scope: b, place: p, pin: false));
      }
    }

    section(_browse, _places());
    if (_heardLibrary case final lib?) {
      section(_shelf, _libraryPlaces(lib, live?._trail ?? const []));
    }
    final entries = [...pinned, ...rows];
    final height = math.max(
        t.tokens.roomed ? 29.0 : 25.0, t.density.timelineChromeControl ?? 0.0);
    return EdgeFade(
        axis: Axis.vertical,
        reach: 16,
        child: ListView.builder(
            controller: _nav.scroll,
            padding: const EdgeInsetsDirectional.fromSTEB(5, 5, 5, 8),
            itemExtent: height,
            itemCount: entries.length + (pinned.isEmpty ? 0 : 1),
            itemBuilder: (context, index) {
              if (pinned.isNotEmpty && index == 0) {
                return Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: Padding(
                        padding: const EdgeInsetsDirectional.only(start: 7),
                        child: Text(t.kickerCase(l10n.fxPinned),
                            style: t.kicker)));
              }
              final node = entries[index - (pinned.isEmpty ? 0 : 1)];
              return Padding(
                  padding:
                      EdgeInsets.symmetric(vertical: t.tokens.roomed ? 1 : 0),
                  child: LayoutBuilder(
                      builder: (context, box) =>
                          _navRow(t, node, box.maxWidth, live)));
            }));
  }

  Widget _navRow(
      LumitTheme t, _Node node, double width, _LibraryContentsState? live) {
    final (:scope, :place, :pin) = node;
    final id = place.id,
        root = id.isEmpty,
        folder = id.isNotEmpty && !id.startsWith('~');
    final active = scope == _shown && scope.folder == id;
    final canPin = folder && !id.contains('|');
    final fold = !pin && place.folds;
    final closed = scope.shut.contains(id);
    final label = scope.library ? 0 : _labels[id] ?? 0;
    final icon = folder ? _folderColour(t, id, label) : t.textMuted;
    final entry = scope.library ? _heardLibrary?.entries[id] : null;
    final key = root
        ? 'asset-tab-${scope._key}'
        : pin
            ? 'asset-pin-${scope._key}-$id'
            : 'asset-place-${scope.library ? "library-" : ""}$id';
    void toggle() {
      if (!scope.shut.remove(id)) scope.shut.add(id);
      scope.save();
      _redraw();
    }

    void menu(Offset at) {
      if (_itemById[id] case final ItemReference_Folder f when !scope.library) {
        _itemMenu(f, at);
        return;
      }
      if (live?.lib.entries[id] case final LibraryAsset e
          when scope.library && live != null) {
        live._menu(e, at, only: true);
        return;
      }
      if (canPin) {
        _options(
            context, at, [(_pinLabel(scope, id), () => _pin(scope, id), null)]);
      }
    }

    final row = HoverFill(
        selected: active,
        radius: _browserRadius(t),
        child: ControlTap(
            key: ValueKey(key),
            onTap: () {
              final keys = HardwareKeyboard.instance;
              if (canPin && (keys.isControlPressed || keys.isMetaPressed)) {
                _pin(scope, id);
              } else {
                _visit(scope, id);
              }
            },
            onTertiaryTapUp: canPin ? (_) => _pin(scope, id) : null,
            onSecondaryTapUp: folder ? (d) => menu(d.globalPosition) : null,
            child: Padding(
                padding: EdgeInsetsDirectional.only(
                    start: pin
                        ? 7
                        : root
                            ? 3
                            : math.min(10 + place.depth * 12.0, width * .32),
                    end: pin ? 3 : 8),
                child: Row(children: [
                  if (!pin)
                    SizedBox(
                        width: 16,
                        child: fold
                            ? ControlTap(
                                key: ValueKey(
                                    'asset-fold-${scope.library ? "library-" : ""}$id'),
                                onTap: toggle,
                                child: Center(
                                    child: Caret(
                                        colour: t.textMuted,
                                        direction: !closed
                                            ? AxisDirection.down
                                            : Directionality.of(context) ==
                                                    TextDirection.rtl
                                                ? AxisDirection.left
                                                : AxisDirection.right)))
                            : null),
                  glyph.LumitIcon(place.icon, size: 14, colour: icon),
                  const SizedBox(width: 6),
                  Expanded(
                      child: Text(place.name,
                          style: t.body.copyWith(
                              color: active || root
                                  ? t.textPrimary
                                  : t.textSecondary,
                              fontWeight: root ? FontWeight.w600 : null),
                          textDirection: nameDirection(place.name),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis)),
                  if (entry?.kind == AssetKind.external) _connectedMark(t),
                  if (pin)
                    _button(t, l10n.assetsUnpinFolder, LumitIcons.close,
                        (_) => _pin(scope, id),
                        key: ValueKey('asset-unpin-${scope._key}-$id'))
                  else if (root && width >= 120)
                    Padding(
                        padding: const EdgeInsetsDirectional.only(start: 4),
                        child: Text('${place.count ?? 0}',
                            style: projectMetaStyle(t)))
                ]))));
    if (!folder && !root) return row;
    Widget result = row;

    final projectFolder = _itemById[id];
    final Object? data = !folder
        ? null
        : scope.library
            ? entry == null
                ? null
                : _FolderMove({id})
            : projectFolder is ItemReference_Folder
                ? ProjectItemsDragData([projectFolder], place.name)
                : null;
    if (data != null) {
      result = LiftDraggable<Object>(
          data: data,
          feedback: FloatSurface(
              child: Padding(
                  padding: const EdgeInsets.all(7),
                  child: Text(place.name, style: t.body))),
          child: row);
    }
    if (scope.library) {
      if (folder && entry?.kind != AssetKind.folder) return result;
      return _saveTarget(context, id, result);
    }
    return _libraryDrop(id, _folderDrop(id, result));
  }
}
