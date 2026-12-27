part of 'project_panel_frb.dart';

List<_Place> _libraryPlaces(MediaLibrary lib, List<(String, String)> open) {
  final folderCounts = <String, int>{};
  final folders = <LibraryAsset>[];
  var all = 0, stars = 0;
  for (final e in lib.entries.values) {
    folderCounts.update(e.parent, (n) => n + 1, ifAbsent: () => 1);
    if (e.folder) folders.add(e);
    if (!e.folder || e.kind == AssetKind.external) all++;
    if (e.favourite) stars++;
  }
  folders.sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));
  return [
    (
      id: '',
      name: l10n.assetsAllMedia,
      icon: LumitIcons.allMedia,
      parent: null,
      count: all
    ),
    (
      id: _favourites,
      name: _smartName(_favourites),
      icon: LumitIcons.star,
      parent: null,
      count: stars
    ),
    for (final folder in folders)
      (
        id: folder.id,
        name: folder.name,
        icon: LumitIcons.folder,
        parent: lib.entries.containsKey(folder.parent) ? folder.parent : '',
        count: folder.kind == AssetKind.external
            ? null
            : folderCounts[folder.id] ?? 0
      ),
    for (final (i, (id, name)) in open.indexed)
      if (i > 0 && id.contains('|'))
        (
          id: id,
          name: name,
          icon: LumitIcons.folder,
          parent: open[i - 1].$1,
          count: null
        )
  ];
}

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

  Widget _switcher(LumitTheme t, double width) {
    final icons = width < 252;
    Widget option(_Browse b, String title, String icon) {
      final on = b == _shown;
      return LumitTooltip(
          message: title,
          child: Semantics(
              button: true,
              selected: on,
              label: icons ? title : null,
              child: SegmentOption(
                  key: ValueKey('asset-tab-${b._key}'),
                  active: on,
                  focusable: true,
                  horizontalPadding: icons
                      ? 5
                      : width < 360
                          ? 6
                          : 9,
                  onTap: () => _show(b),
                  child: icons
                      ? glyph.LumitIcon(icon,
                          size: 13, colour: on ? t.textPrimary : t.textMuted)
                      : ConstrainedBox(
                          constraints:
                              BoxConstraints(maxWidth: width < 360 ? 45 : 75),
                          child: Text(t.kickerCase(title),
                              style: on ? t.kickerOn : t.kicker,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis)))));
    }

    return Segment(
        tall: math.max(Segment.height, t.density.timelineChromeControl ?? 0.0),
        children: [
          _libraryDrop(
              '', option(_browse, l10n.panelProject, LumitIcons.allMedia)),
          _saveTarget(context, '',
              option(_shelf, l10n.assetsLibrary, LumitIcons.folders)),
        ]);
  }

  Widget _tree([_LibraryContentsState? live]) {
    final t = ThemeScope.of(context).theme;
    final scope = _shown;
    final places =
        live == null ? _places() : _libraryPlaces(live.lib, live._trail);
    final pins = _pins(scope).toSet();
    final filters = <_Place>[];
    final pinned = <_Place>[];
    final children = <String, List<_Place>>{};
    for (final place in places) {
      final parent = place.parent;
      if (parent == null) {
        filters.add(place);
      } else if (pins.contains(place.id)) {
        pinned.add(place);
      } else {
        (children[parent] ??= []).add(place);
      }
    }
    final folders = <(_Place, int)>[];
    void add(_Place place, int depth) {
      folders.add((place, depth));
      if (depth >= 128 || scope.shut.contains(place.id)) return;
      for (final child in children[place.id] ?? const <_Place>[]) {
        add(child, depth + 1);
      }
    }

    for (final folder in [...pinned, ...?children['']]) {
      add(folder, 0);
    }
    final carets = folders.any((f) => children.containsKey(f.$1.id));
    final height = math.max(
        t.tokens.roomed ? 29.0 : 25.0, t.density.timelineChromeControl ?? 0.0);
    return EdgeFade(
        axis: Axis.vertical,
        reach: 16,
        child: ListView.builder(
            key: PageStorageKey('asset-navigation-${scope._key}'),
            controller: _nav.scroll,
            padding: const EdgeInsetsDirectional.fromSTEB(5, 5, 5, 8),
            itemExtent: height,
            itemCount: filters.length + folders.length + 2,
            itemBuilder: (context, index) {
              final folderStart = filters.length + 2;
              if (index == 0 || index == folderStart - 1) {
                return Container(
                    alignment: AlignmentDirectional.centerStart,
                    padding: const EdgeInsetsDirectional.only(start: 7),
                    decoration: index == 0
                        ? null
                        : BoxDecoration(
                            border: Border(
                                top: BorderSide(
                                    width: t.m.edge, color: t.m.line))),
                    child: Text(
                        t.kickerCase(index == 0
                            ? l10n.assetsFilters
                            : l10n.assetsSidebar),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: t.kicker));
              }
              final (place, depth) = index < folderStart
                  ? (filters[index - 1], 0)
                  : folders[index - folderStart];
              return Padding(
                  padding:
                      EdgeInsets.symmetric(vertical: t.tokens.roomed ? 1 : 0),
                  child: LayoutBuilder(
                      builder: (context, box) => _navRow(
                          t, scope, place, box.maxWidth, live,
                          depth: depth,
                          pin: pins.contains(place.id),
                          carets: carets,
                          fold: children.containsKey(place.id))));
            }));
  }

  Widget _navRow(LumitTheme t, _Browse scope, _Place place, double width,
      _LibraryContentsState? live,
      {required int depth,
      required bool pin,
      required bool carets,
      required bool fold}) {
    final id = place.id,
        root = id.isEmpty,
        folder = id.isNotEmpty && !id.startsWith('~');
    final active = scope.folder == id;
    final canPin = folder && !id.contains('|');
    final closed = scope.shut.contains(id);
    final label = scope.library ? 0 : _labels[id] ?? 0;
    final icon = folder ? _folderColour(t, id, label) : t.textMuted;
    final entry = scope.library ? _heardLibrary?.entries[id] : null;
    final key = root
        ? 'asset-all-${scope._key}'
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
                _nav.overlay = false;
                if (id == scope.folder) {
                  _redraw();
                } else if (live != null) {
                  live._enter(id, 0);
                } else {
                  _enterFolder(id, 0);
                }
              }
            },
            onTertiaryTapUp: canPin ? (_) => _pin(scope, id) : null,
            onSecondaryTapUp: folder ? (d) => menu(d.globalPosition) : null,
            child: Padding(
                padding: EdgeInsetsDirectional.only(
                    start: folder && carets
                        ? math.min(3 + depth * 12.0, math.max(3.0, width - 110))
                        : 7,
                    end: 8),
                child: Row(children: [
                  if (folder && carets)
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
                              color: active ? t.textPrimary : t.textSecondary,
                              fontWeight: active ? FontWeight.w500 : null),
                          textDirection: nameDirection(place.name),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis)),
                  if (entry?.kind == AssetKind.external) _connectedMark(t),
                  if (canPin)
                    FxQuiet(
                        rest: pin ? 1 : 0,
                        child: _button(
                            t,
                            pin ? l10n.assetsUnpinFolder : l10n.assetsPinFolder,
                            pin ? LumitIcons.puppetPinOn : LumitIcons.puppetPin,
                            (_) => _pin(scope, id),
                            colour: pin ? t.textPrimary : null,
                            key: ValueKey(
                                'asset-${pin ? "unpin" : "pin-button"}-${scope._key}-$id'))),
                  if (place.count != null && width >= (folder ? 145 : 112))
                    Container(
                        constraints: const BoxConstraints(minWidth: 18),
                        alignment: AlignmentDirectional.centerEnd,
                        padding: const EdgeInsetsDirectional.only(start: 4),
                        child:
                            Text('${place.count}', style: projectMetaStyle(t))),
                ]))));
    if (!folder && !root) return row;
    Widget result = canPin ? FxRowHoverRegion(child: row) : row;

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
          child: result);
    }
    if (scope.library) {
      if (folder && entry?.kind != AssetKind.folder) return result;
      return _saveTarget(context, id, result);
    }
    return _libraryDrop(id, _folderDrop(id, result));
  }
}
