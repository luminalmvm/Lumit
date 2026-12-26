part of 'project_panel_frb.dart';

Widget _browserPane(
        _Browse b, void Function(String, int) enter, Widget child) =>
    Listener(onPointerDown: (e) {
      if (e.buttons == kBackMouseButton && b.back.isNotEmpty) {
        enter(b.back.last, -1);
      }
      if (e.buttons == kForwardMouseButton && b.forward.isNotEmpty) {
        enter(b.forward.last, 1);
      }
    }, child: LayoutBuilder(builder: (context, box) {
      if (box.maxWidth >= 150 && box.maxHeight >= 90) return child;
      return SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: SizedBox(
              width: math.max(150, box.maxWidth),
              child: box.maxHeight >= 90
                  ? child
                  : SingleChildScrollView(
                      child: SizedBox(height: 120, child: child))));
    }));

enum _View { list, pictures, strips }

enum _Kind { other, comps, graphs, video, stills, audio }

/// The smart folders, which stand in [_Browse.folder] as any folder does. No
/// item's id starts with a tilde.
const _favourites = '~favourites', _unused = '~unused', _lost = '~missing';

String _smartName(String place) => switch (place) {
      _favourites => l10n.assetsFavourites,
      _unused => l10n.assetsUnused,
      _ => l10n.assetsMissing,
    };

String _kindName(_Kind kind) => switch (kind) {
      _Kind.comps => l10n.assetsComps,
      _Kind.graphs => l10n.assetsGraphs,
      _Kind.video => l10n.assetsVideo,
      _Kind.stills => l10n.assetsStills,
      _Kind.audio => l10n.assetsAudio,
      _Kind.other => '',
    };

enum _Sort {
  manual,
  name,
  items,
  size,
  fps,
  duration,
  date,
  path,
  type,
  added,
  used;

  ProjectColumn? get column => ProjectColumn.values.asNameMap()[this.name];
  static _Sort of(ProjectColumn? column) =>
      values.asNameMap()[column?.name] ?? manual;
}

/// What one of the panel's tabs shows, and how: Project, Library, or a folder
/// of either opened by itself.
class _Browse {
  final Workspace workspace;
  final bool library;

  /// The folder a tab of its own was opened on. Empty for Project and Library.
  final String root;

  final contents = GlobalKey<_LibraryContentsState>();
  final ValueNotifier<double> zoom = ValueNotifier(50);
  double get size => zoom.value;
  late _View view;
  late bool tree, info, down;
  late double treeWidth;
  late _Sort sort;

  ({int index, double offset})? focus;
  final selection = <String>{};
  final shut = <String>{};
  String query = '';
  bool searching = false;
  String? anchor, cursor;
  final back = <String>[], forward = <String>[];
  String folder;
  final external = <String, LibraryAsset>{};
  final offsets = <String, double>{};

  bool get own => root.isNotEmpty;
  bool get smart => folder.startsWith('~');

  /// Everything at once: the top of the tree beside it already holds the
  /// folders. Without the tree, the folders are how to reach what is in them.
  bool get flat => smart || folder.isEmpty && tree;

  String get _key => own
      ? 'tab.$root'
      : library
          ? 'library'
          : 'project';

  _Browse(this.workspace, {required this.library, this.root = '', _Browse? like})
      : folder = root {
    final saved = workspace.assetBrowser[_key];
    final from = saved is Map ? saved : like?._settings ?? const {};
    double number(String key, double or, double low, double high) =>
        (from[key] is num ? (from[key] as num).toDouble() : or)
            .clamp(low, high);
    view = _View.values.asNameMap()[from['view']] ??
        (library ? _View.pictures : _View.list);
    zoom.value = number('size', 50, 0, 100);
    tree = !own && (from['tree'] is bool ? from['tree'] : library);
    treeWidth = number('tree_width', 160, 90, 400);
    info = from['info'] is bool ? from['info'] : !library;
    sort = _Sort.values.asNameMap()[from['sort']] ??
        (library ? _Sort.name : _Sort.manual);
    down = from['down'] == true;
    if (library && !own && from['folder'] is String) folder = from['folder'];
  }

  Map<String, dynamic> get _settings => {
        'view': view.name,
        'size': size,
        'tree': tree,
        'tree_width': treeWidth,
        'info': info,
        'sort': sort.name,
        'down': down,
        if (library && !own) 'folder': folder,
      };

  void save() {
    workspace.assetBrowser[_key] = _settings;
    workspace.save();
  }

  void forget() {
    if (workspace.assetBrowser.remove(_key) != null) workspace.save();
  }

  void go(String dest, ScrollController scroll, {int history = 0}) {
    if (scroll.hasClients) offsets[folder] = scroll.offset;
    if (history == 0) {
      if (folder != dest) back.add(folder);
      forward.clear();
    }
    if (history < 0) {
      forward.add(folder);
      back.removeLast();
    }
    if (history > 0) {
      back.add(folder);
      forward.removeLast();
    }
    folder = dest;
    searching = false;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (scroll.hasClients && folder == dest) {
        scroll.jumpTo(
            (offsets[dest] ?? 0).clamp(0, scroll.position.maxScrollExtent));
      }
    });
  }

  void sortBy(_Sort next) {
    if (sort != next) down = next == _Sort.added || next == _Sort.used;
    sort = next;
  }
}

typedef _Choice = (String, VoidCallback?, bool?);
void _options(BuildContext context, Offset at, List<_Choice> choices) {
  showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) => [
            for (final (name, run, tick) in choices)
              if (name.isEmpty)
                const MenuDivider()
              else
                MenuRow(
                    enabled: run != null,
                    onPressed: () {
                      close(null);
                      run?.call();
                    },
                    child: MenuLabel(name, enabled: run != null, ticked: tick))
          ]);
}

Widget _button(
        LumitTheme t, String label, String icon, void Function(Offset)? run,
        {bool active = false, Key? key}) =>
    Builder(
        builder: (context) => LumitTooltip(
            message: label,
            child: HouseButton(
                key: key,
                small: true,
                frameless: true,
                active: active,
                padding: const EdgeInsets.all(4),
                onPressed: run == null
                    ? null
                    : () {
                        final box = context.findRenderObject() as RenderBox;
                        run(box.localToGlobal(Offset(0, box.size.height)));
                      },
                child: glyph.LumitIcon(icon,
                    size: 14,
                    colour: run == null
                        ? t.textDisabled
                        : active
                            ? t.textPrimary
                            : t.textMuted))));

void _restoreScroll(ScrollController scroll, _Browse b) {
  WidgetsBinding.instance.addPostFrameCallback((_) {
    if (scroll.hasClients) {
      scroll.jumpTo(
          (b.offsets[b.folder] ?? 0).clamp(0, scroll.position.maxScrollExtent));
    }
  });
}

/// How wide the panel has to be for the tree to stand beside the items rather
/// than fold into a drop-down.
const double _treeRoom = 400;

double _browserRowHeight(LumitTheme t) =>
    math.max(Segment.height, t.density.timelineChromeControl ?? 0.0);

void _focusBrowserSearch(_Browse b, FocusNode focus, VoidCallback redraw) {
  if (focus.context != null) {
    focus.requestFocus();
    return;
  }
  b.searching = true;
  redraw();
  WidgetsBinding.instance.addPostFrameCallback((_) {
    if (focus.context?.mounted == true) focus.requestFocus();
  });
}

Widget _browserHeader(
  BuildContext context,
  _Browse b,
  double width, {
  required Widget tabs,
  required int tabCount,
  required Widget search,
  required FocusNode focus,
  required TextEditingController query,
  required List<_Place> Function() places,
  required String place,
  required void Function(String) go,
  required List<(_Sort, String)> sorts,
  required VoidCallback redraw,
}) {
  final t = ThemeScope.of(context).theme;
  void set(VoidCallback change) {
    change();
    b.save();
    redraw();
  }

  final folded = b.tree && width < _treeRoom;
  final finding = !folded || b.searching || query.text.isNotEmpty;
  final views = [
    (_View.list, l10n.assetsList, LumitIcons.list),
    (_View.pictures, l10n.assetsPictures, LumitIcons.pictures),
    (_View.strips, l10n.assetsStrips, LumitIcons.filmstrips),
  ];
  final field = Expanded(
      child: ValueListenableBuilder<TextEditingValue>(
          valueListenable: query,
          child: search,
          builder: (_, value, field) => Row(children: [
                Expanded(child: field!),
                if (value.text.isNotEmpty || folded)
                  _button(t, l10n.clear, LumitIcons.close, (_) {
                    query.clear();
                    b.searching = false;
                    redraw();
                  }),
              ])));
  final tools = Row(children: [
    if (!b.own) ...[
      _button(t, l10n.assetsSidebar, LumitIcons.folders,
          (_) => set(() => b.tree = !b.tree),
          active: b.tree, key: const ValueKey('asset-tree')),
      const SizedBox(width: 4),
    ],
    if (finding)
      field
    else ...[
      Expanded(child: _placeButton(context, b, place, places, go)),
      _button(t, l10n.assetsSearchTip, LumitIcons.search,
          (_) => _focusBrowserSearch(b, focus, redraw)),
    ],
    const SizedBox(width: 6),
    if (width >= 250)
      Segment(tall: _browserRowHeight(t), children: [
        for (final (view, name, icon) in views)
          LumitTooltip(
              message: name,
              child: SegmentOption(
                  key: ValueKey('asset-view-${view.name}'),
                  active: b.view == view,
                  focusable: true,
                  horizontalPadding: 6,
                  onTap: () => set(() => b.view = view),
                  child: Semantics(
                      label: name,
                      button: true,
                      selected: b.view == view,
                      child: glyph.LumitIcon(icon,
                          size: 13,
                          colour: b.view == view
                              ? t.textPrimary
                              : t.textMuted)))),
      ])
    else
      _button(
          t,
          l10n.assetsView,
          views[b.view.index].$3,
          (at) => _options(context, at, [
                for (final (view, name, _) in views)
                  (name, () => set(() => b.view = view), b.view == view)
              ])),
    const SizedBox(width: 2),
    _button(
        t,
        l10n.projectSortBy,
        LumitIcons.sort,
        (at) => _options(context, at, [
              for (final (sort, name) in sorts)
                (name, () => set(() => b.sortBy(sort)), b.sort == sort),
              if (b.sort != _Sort.manual) ...[
                ('', null, null),
                (l10n.assetsAscending, () => set(() => b.down = false), !b.down),
                (l10n.assetsDescending, () => set(() => b.down = true), b.down),
              ],
            ]),
        key: const ValueKey('asset-sort')),
  ]);
  final single = width >= 620 && tabCount == 2;
  return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(
          projectRowPadding, 6, projectRowPadding, 5),
      child: single
          ? Row(children: [
              tabs,
              const SizedBox(width: 10),
              Expanded(child: tools),
            ])
          : Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [tabs, const SizedBox(height: 5), tools]));
}

typedef _Tab = ({
  _Browse browse,
  String name,
  Widget Function(Widget child) drop,
});

/// Project, Library and the folders opened by themselves.
Widget _tabRow(BuildContext context, List<_Tab> tabs, _Browse shown,
    ValueChanged<_Browse> show, ValueChanged<_Browse> close) {
  final t = ThemeScope.of(context).theme;
  return Align(
      widthFactor: 1,
      alignment: AlignmentDirectional.centerStart,
      child: SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: Segment(tall: _browserRowHeight(t), children: [
            for (final (:browse, :name, :drop) in tabs)
              drop(Semantics(
                button: true,
                selected: browse == shown,
                child: GestureDetector(
                  onTertiaryTapUp: browse.own ? (_) => close(browse) : null,
                  child: SegmentOption(
                      key: ValueKey('asset-tab-${browse._key}'),
                      active: browse == shown,
                      focusable: true,
                      onTap: () => show(browse),
                      child: Row(mainAxisSize: MainAxisSize.min, children: [
                        ConstrainedBox(
                            constraints: const BoxConstraints(maxWidth: 140),
                            child: Text(browse.own ? name : t.kickerCase(name),
                                style: browse == shown ? t.kickerOn : t.kicker,
                                maxLines: 1,
                                textDirection:
                                    browse.own ? nameDirection(name) : null,
                                overflow: TextOverflow.ellipsis)),
                        if (browse.own) ...[
                          const SizedBox(width: 6),
                          LumitTooltip(
                              message: l10n.assetsCloseTab,
                              child: ControlTap(
                                  key: ValueKey('asset-close-${browse._key}'),
                                  onTap: () => close(browse),
                                  child: HoverMark(
                                      builder: (_, lit) => glyph.LumitIcon(
                                          LumitIcons.close,
                                          size: 10,
                                          colour: Color.lerp(t.textMuted,
                                              t.textPrimary, lit)!)))),
                        ],
                      ]))))),
          ])));
}

typedef _Place = ({
  String id,
  String name,
  String icon,
  int depth,
  int? count,
  bool folds,
});

const double _placeHeight = 24;

/// The folders of a tab, drawn beside the items or in the drop-down.
class _Places extends StatelessWidget {
  final _Browse b;
  final List<_Place> places;
  final void Function(String) go;
  final void Function(String) fold;
  final void Function(String)? open;
  final void Function(String, Offset)? menu;
  final Widget Function(String, Widget)? drop;
  const _Places(this.b, this.places,
      {required this.go,
      required this.fold,
      this.open,
      this.menu,
      this.drop});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final shown = <_Place>[];
    int? under;
    for (final place in places) {
      if (under != null && place.depth > under) continue;
      under = place.folds && b.shut.contains(place.id) ? place.depth : null;
      shown.add(place);
    }
    final firstSmart = shown.indexWhere((p) => p.id.startsWith('~'));
    return ListView.builder(
        padding: const EdgeInsets.only(top: 3, bottom: 8),
        itemExtent: _placeHeight,
        itemCount: shown.length + (firstSmart < 0 ? 0 : 1),
        itemBuilder: (context, i) {
          if (i == firstSmart && firstSmart >= 0) {
            return Align(
                alignment: const AlignmentDirectional(-1, .5),
                child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 10),
                    child: Text(t.kickerCase(l10n.assetsSmart),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: t.kicker)));
          }
          final place = shown[firstSmart >= 0 && i > firstSmart ? i - 1 : i];
          return LayoutBuilder(
              builder: (context, box) => _row(context, t, place, box.maxWidth));
        });
  }

  Widget _row(BuildContext context, LumitTheme t, _Place place, double width) {
    final on = b.folder == place.id;
    final folder = place.id.isNotEmpty && !place.id.startsWith('~');
    final row = Semantics(
        button: true,
        selected: on,
        expanded: place.folds ? !b.shut.contains(place.id) : null,
        child: HoverFill(
            selected: on,
            inset: true,
            child: ControlTap(
                key: ValueKey('asset-place-${place.id}'),
                onTap: () {
                  final keys = HardwareKeyboard.instance;
                  if (folder &&
                      open != null &&
                      (keys.isControlPressed || keys.isMetaPressed)) {
                    open!(place.id);
                  } else {
                    go(place.id);
                  }
                },
                onTertiaryTapUp:
                    folder && open != null ? (_) => open!(place.id) : null,
                onSecondaryTapUp: folder && menu != null
                    ? (d) => menu!(place.id, d.globalPosition)
                    : null,
                child: Padding(
                    padding: EdgeInsetsDirectional.only(
                        start: 5 + math.min(place.depth * 12.0,
                            (width - 104).clamp(0.0, 60.0)), end: 9),
                    child: Row(children: [
                      SizedBox(
                          width: 14,
                          child: place.folds
                              ? ControlTap(
                                  key: ValueKey('asset-fold-${place.id}'),
                                  onTap: () => fold(place.id),
                                  child: Center(
                                      child: Caret(
                                          colour: t.textMuted,
                                          direction: !b.shut.contains(place.id)
                                              ? AxisDirection.down
                                              : Directionality.of(context) ==
                                                      TextDirection.rtl
                                                  ? AxisDirection.left
                                                  : AxisDirection.right)))
                              : null),
                      const SizedBox(width: 3),
                      glyph.LumitIcon(place.icon,
                          size: 14,
                          colour: on ? t.textPrimary : t.textSecondary),
                      const SizedBox(width: 7),
                      Expanded(
                          child: Text(place.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              textDirection: nameDirection(place.name),
                              style: t.body.copyWith(
                                  color:
                                      on ? t.textPrimary : t.textSecondary))),
                      if (place.count case final count?) ...[
                        const SizedBox(width: 6),
                        ConstrainedBox(
                            constraints: BoxConstraints(maxWidth: width * .3),
                            child: Text('$count', style: projectMetaStyle(t),
                                maxLines: 1, overflow: TextOverflow.ellipsis)),
                      ],
                    ])))));
    return drop == null || place.id.startsWith('~')
        ? row
        : drop!(place.id, row);
  }
}

/// The items with the tree beside them, when there is room for it.
Widget _besideTree(BuildContext context, _Browse b, double width,
    VoidCallback redraw, Widget Function() places, Widget child) {
  if (!b.tree || width < _treeRoom) return child;
  final t = ThemeScope.of(context).theme;
  final rtl = Directionality.of(context) == TextDirection.rtl;
  return Row(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
    SizedBox(width: _treeWidth(b, width), child: places()),
    MouseRegion(
        cursor: SystemMouseCursors.resizeColumn,
        child: GestureDetector(
            key: const ValueKey('asset-tree-edge'),
            supportedDevices: dragDevices,
            behavior: HitTestBehavior.opaque,
            onHorizontalDragUpdate: (d) {
              b.treeWidth = _treeWidth(b, width) +
                  (rtl ? -d.primaryDelta! : d.primaryDelta!);
              b.treeWidth = _treeWidth(b, width);
              redraw();
            },
            onHorizontalDragEnd: (_) => b.save(),
            child: SizedBox(
                width: _treeEdge,
                child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: ColoredBox(
                        color: t.m.line,
                        child: SizedBox(
                            width: t.m.edge, height: double.infinity)))))),
    Expanded(child: child),
  ]);
}

const double _treeEdge = 5;
double _treeWidth(_Browse b, double width) =>
    b.treeWidth.clamp(110, math.max(110, width * .5));
double _besideWidth(_Browse b, double width) => b.tree && width >= _treeRoom
    ? width - _treeWidth(b, width) - _treeEdge
    : width;

Widget _placeButton(BuildContext context, _Browse b, String name,
    List<_Place> Function() places, void Function(String) go) {
  final t = ThemeScope.of(context).theme;
  return SizedBox(
      height: _browserRowHeight(t),
      child: Builder(
          builder: (context) => HouseButton(
              key: const ValueKey('asset-where'),
              dropdown: true,
              padding: const EdgeInsets.symmetric(horizontal: 6),
              onPressed: () {
                final box = context.findRenderObject() as RenderBox;
                final rows = places();
                showLumitPopup<void>(
                    context: context,
                    position: box.localToGlobal(Offset(0, box.size.height + 2)),
                    builder: (close) => FloatSurface(
                        width: math.max(box.size.width, 210),
                        child: SizedBox(
                            height: math.min(
                                320, (rows.length + 1) * _placeHeight + 12),
                            child: StatefulBuilder(
                                builder: (context, set) => _Places(b, rows,
                                        go: (id) {
                                      close(null);
                                      go(id);
                                    },
                                        fold: (id) => set(() {
                                              if (!b.shut.remove(id)) {
                                                b.shut.add(id);
                                              }
                                            }))))));
              },
              child: Row(children: [
                glyph.LumitIcon(LumitIcons.folder,
                    size: 13, colour: t.textSecondary),
                const SizedBox(width: 6),
                Expanded(
                    child: Text(name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        textDirection: nameDirection(name))),
                const SizedBox(width: 4),
                Caret(colour: t.textMuted),
              ]))));
}

Widget _navigation(
    BuildContext context,
    _Browse b,
    List<(String, String)> trail,
    void Function(String, int) enter,
    Widget Function(String, Widget) drop) {
  final t = ThemeScope.of(context).theme;
  return SizedBox(
      height: 28,
      child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 5),
          child: Row(children: [
            if (b.back.isNotEmpty || b.forward.isNotEmpty) ...[
              _button(t, l10n.assetsBack, LumitIcons.previousKey,
                  b.back.isEmpty ? null : (_) => enter(b.back.last, -1)),
              _button(t, l10n.assetsForward, LumitIcons.nextKey,
                  b.forward.isEmpty ? null : (_) => enter(b.forward.last, 1)),
            ],
            Expanded(
                child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: SingleChildScrollView(
                        scrollDirection: Axis.horizontal,
                        reverse: true,
                        child: Row(children: [
                          for (final (i, (id, title)) in trail.indexed) ...[
                            if (i > 0)
                              Text(' / ',
                                  style:
                                      t.body.copyWith(color: t.textDisabled)),
                            drop(
                                id,
                                HouseButton(
                                    small: true,
                                    frameless: true,
                                    padding: const EdgeInsets.symmetric(
                                        horizontal: 5),
                                    onPressed: () => enter(id, 0),
                                    child: Text(title,
                                        maxLines: 1,
                                        textDirection: nameDirection(title),
                                        style: t.body.copyWith(
                                            color: id == b.folder
                                                ? t.textPrimary
                                                : t.textMuted))))
                          ],
                        ])))),
          ])));
}

/// Whether the path to the open folder is worth a row: never while the tree or
/// the drop-down already says where this is.
bool _navigates(_Browse b) =>
    !b.tree &&
    (b.folder != b.root || b.back.isNotEmpty || b.forward.isNotEmpty);

Widget _sizeSlider(LumitTheme t, _Browse b, ValueChanged<double> resize) =>
    LumitTooltip(
        message: l10n.assetsPreviewSize,
        child: ValueListenableBuilder<double>(
            valueListenable: b.zoom,
            builder: (_, size, __) => HouseSlider(
                  key: const ValueKey('asset-size'),
                  width: 78,
                  min: 0,
                  max: 100,
                  value: size,
                  step: 1,
                  showValue: false,
                  onChangeLive: resize,
                  onChangeEnd: () {
                    b.focus = null;
                    b.save();
                  },
                  onChanged: (n) {
                    resize(n);
                    b.focus = null;
                    b.save();
                  },
                )));
