part of 'project_panel_frb.dart';

Widget _browserWidth(_Browse b, WidgetBuilder build) => LayoutSelector<bool>(
    select: (box) => b.tree && box.maxWidth >= _treeRoom,
    builder: (context, beside) {
      b.nav.beside = beside;
      return Builder(builder: build);
    });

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

typedef _Location = ({
  double offset,
  String query,
  _Kind? kind,
  Set<String> ids,
  String? cursor,
  String? anchor,
  Map<String, dynamic> look,
  double size,
  bool strips,
  _Sort sort,
  bool down
});

class _Navigation {
  final Workspace workspace;
  late Map<String, dynamic> look;
  late bool visible;
  late double width;
  bool overlay = false, beside = false;
  final scroll = ScrollController();
  _Navigation(this.workspace) {
    load();
  }
  void load() {
    look = workspace.assetLook;
    visible = look['navigator'] == true;
    width = (look['navigator_width'] as num?)?.toDouble() ?? 178;
    overlay = false;
  }

  void save() {
    look
      ..['navigator'] = visible
      ..['navigator_width'] = width;
    workspace.save();
  }
}

class _Browse {
  final _Navigation nav;
  Workspace get workspace => nav.workspace;
  final bool library;
  var contents = GlobalKey<_LibraryContentsState>();
  final zoom = ValueNotifier<double>(0);
  double get size => zoom.value;
  _Kind? kind;
  bool strips = false;
  _View get view => strips
      ? _View.strips
      : size < _pictureStart
          ? _View.list
          : _View.pictures;
  bool get tree => nav.visible;
  late bool info, down, strip, byType;
  bool get stillInfo => info || byType;
  late _Sort sort;
  _BrowseAnchor? focus, pending;
  final selection = <String>{};
  final shut = <String>{};
  String query = '';
  String? anchor, cursor;
  final back = <String>[], forward = <String>[];
  String folder = '';
  final external = <String, LibraryAsset>{};
  final locations = <String, _Location>{};
  bool get smart => folder.startsWith('~');
  bool get flat =>
      smart || folder.isEmpty && (view == _View.list ? nav.beside : tree);
  String get _key => library ? 'library' : 'project';

  _Browse(this.nav, {required this.library}) {
    final saved = workspace.assetBrowser[_key];
    final from = saved is Map ? saved : const {};
    if (library && from['folder'] is String) folder = from['folder'];
    if (from['closed'] case final List closed) {
      shut.addAll(closed.whereType<String>());
    }
    load();
  }
  void load() {
    final saved = nav.look[_key];
    final from = saved is Map ? saved : const {};
    strips = from['strips'] == true || from['view'] == 'strips';
    zoom.value = ((from['size'] as num?)?.toDouble() ?? 0).clamp(0, 100);
    focus = null;
    info = from['info'] == true;
    strip = from['selection_strip'] != false;
    byType = strip && (from['selection_by_type'] ?? !info) == true;
    sort = _Sort.values.asNameMap()[from['sort']] ??
        (library ? _Sort.name : _Sort.manual);
    down = from['down'] == true;
  }

  void _keep() => nav.look[_key] = {
        'size': size,
        'strips': strips,
        'info': info,
        'sort': sort.name,
        'down': down,
        'selection_strip': strip,
        'selection_by_type': byType,
      };

  void save() {
    _keep();
    final shared = workspace.assetBrowser[_key];
    workspace.assetBrowser[_key] = {
      if (shared is Map) ...shared,
      'closed': shut.toList(),
      if (library) 'folder': folder,
    };
    workspace.save();
  }

  void remember(ScrollController scroll) {
    final top =
        scroll.hasClients ? scroll.offset : locations[folder]?.offset ?? 0.0;
    locations[folder] = (
      offset: top,
      query: query,
      kind: kind,
      ids: {...selection},
      cursor: cursor,
      anchor: anchor,
      look: nav.look,
      size: size,
      strips: strips,
      sort: sort,
      down: down
    );
  }

  void go(String dest, ScrollController? scroll, {int history = 0}) {
    if (scroll != null) remember(scroll);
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
    final saved = locations[dest];
    selection
      ..clear()
      ..addAll(saved?.ids ?? const {});
    cursor = saved?.cursor;
    anchor = saved?.anchor;
    query = saved?.query ?? '';
    kind = saved?.kind;
    if (saved != null && identical(saved.look, nav.look)) {
      zoom.value = saved.size;
      strips = saved.strips;
      sort = saved.sort;
      down = saved.down;
      _keep();
    }
    if (scroll != null) _restoreScroll(scroll, this);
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
        {bool active = false, Color? colour, Key? key}) =>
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
                    colour: colour ??
                        (run == null
                            ? t.textDisabled
                            : active
                                ? t.textPrimary
                                : t.textMuted)))));

void _restoreScroll(ScrollController scroll, _Browse b) {
  WidgetsBinding.instance.addPostFrameCallback((_) {
    if (scroll.hasClients) {
      scroll.jumpTo((b.locations[b.folder]?.offset ?? 0)
          .clamp(0, scroll.position.maxScrollExtent));
    }
  });
}

const double _treeRoom = 400;

Widget _browserHeader(
  BuildContext context,
  _Browse b,
  double width, {
  required _ProjectPanelFrbState owner,
  required VoidCallback clearSelection,
  required Widget search,
  required TextEditingController query,
  required List<(_Sort, String)> sorts,
  required VoidCallback redraw,
}) {
  final t = ThemeScope.of(context).theme;
  void set(VoidCallback change) {
    change();
    b.save();
    redraw();
  }

  final nav = b.nav;
  final narrow = width < _treeRoom;
  final treeButton = DragTarget<Object>(
      onWillAcceptWithDetails: (d) {
        if ((!b.tree || narrow) && !nav.overlay) {
          nav.overlay = true;
          redraw();
        }
        return false;
      },
      builder: (_, __, ___) =>
          _button(t, l10n.assetsSidebar, LumitIcons.folders, (_) {
            if (narrow) {
              nav.overlay = !nav.overlay;
            } else {
              nav.visible = !nav.visible;
              nav.overlay = false;
              nav.save();
            }
            redraw();
          },
              active: nav.overlay || !narrow && b.tree,
              key: const ValueKey('asset-tree')));
  final field = ValueListenableBuilder<TextEditingValue>(
      valueListenable: query,
      child: search,
      builder: (_, value, field) => Row(children: [
            Expanded(child: field!),
            if (value.text.isNotEmpty && width >= 224)
              _button(t, l10n.clear, LumitIcons.close, (_) => query.clear())
          ]));
  void filter(_Kind? next) {
    if (next == b.kind) return;
    clearSelection();
    b.kind = next;
    redraw();
  }

  final types = <_Choice>[
    (l10n.presetAllTypes, () => filter(null), b.kind == null),
    for (final kind in _Kind.values.where((e) => e != _Kind.other))
      (_kindName(kind), () => filter(kind), b.kind == kind),
  ];
  final sortOptions = <_Choice>[
    for (final (sort, name) in sorts)
      (name, () => set(() => b.sortBy(sort)), b.sort == sort),
    if (b.sort != _Sort.manual) ...[
      ('', null, null),
      (l10n.assetsAscending, () => set(() => b.down = false), !b.down),
      (l10n.assetsDescending, () => set(() => b.down = true), b.down)
    ],
  ];
  void preview({bool info = false, bool strip = false, bool byType = false}) {
    set(() {
      b.info = info;
      b.strip = strip || byType;
      b.byType = byType;
    });
    if (!b.library) owner._publishPicks();
  }

  final showStrip = width >= 300;
  final showSort = width >= 265;
  final showTree = width >= 188;
  void toggleStrips() => set(() => b.strips = !b.strips);
  return Padding(
      padding: const EdgeInsetsDirectional.fromSTEB(6, 5, 6, 5),
      child: Row(children: [
        if (showTree) ...[treeButton, const SizedBox(width: 4)],
        if (!kIsWeb) ...[
          owner._switcher(t, width),
          const SizedBox(width: 4),
        ],
        Expanded(child: field),
        if (showStrip)
          _button(t, l10n.assetsStrips, LumitIcons.filmstrips,
              (_) => toggleStrips(),
              active: b.strips, key: const ValueKey('asset-view-strips')),
        if (showSort)
          _button(t, l10n.projectSortBy, LumitIcons.sort,
              (at) => _options(context, at, sortOptions),
              key: const ValueKey('asset-sort')),
        _button(
            t,
            l10n.assetsView,
            LumitIcons.more,
            (at) => _options(context, at, [
                  if (!showTree)
                    (
                      l10n.assetsSidebar,
                      () {
                        nav.overlay = !nav.overlay;
                        redraw();
                      },
                      nav.overlay
                    ),
                  if (!showStrip) (l10n.assetsStrips, toggleStrips, b.strips),
                  if (!showStrip) ('', null, null),
                  ...types,
                  ('', null, null),
                  (l10n.assetsPreview, null, null),
                  (
                    l10n.assetsPreviewByType,
                    () => preview(byType: true),
                    b.byType
                  ),
                  (l10n.assetsInfo, () => preview(info: true), b.info),
                  (
                    l10n.assetsSelectionStrip,
                    () => preview(strip: true),
                    b.strip && !b.byType
                  ),
                  (l10n.off, () => preview(), !b.strip && !b.info),
                  if (!showSort) ...[('', null, null), ...sortOptions],
                ]),
            active: b.kind != null,
            key: const ValueKey('asset-filter')),
      ]));
}

BorderRadius _browserRadius(LumitTheme t) =>
    BorderRadius.circular(t.m.rowInset > 0 ? t.m.rSm : 0);

Color _folderColour(LumitTheme t, String id, [int label = 0]) =>
    t.labelColour(label != 0
        ? label
        : 1 + id.codeUnits.fold<int>(0, (n, c) => (n * 31 + c) % 7));

Widget _connectedMark(LumitTheme t) => Padding(
    padding: const EdgeInsetsDirectional.only(start: 4),
    child: LumitTooltip(
        message: l10n.assetsExternal,
        child:
            glyph.LumitIcon(LumitIcons.link, size: 12, colour: t.textMuted)));

Widget _dropFrame(BuildContext context, bool over, Widget child) {
  final t = ThemeScope.of(context).theme;
  return Container(
      foregroundDecoration: over
          ? BoxDecoration(
              border: Border.all(color: t.m.drop, width: 1.5),
              borderRadius: _browserRadius(t))
          : null,
      child: child);
}

typedef _Place = ({
  String id,
  String name,
  String icon,
  String? parent,
  int? count,
});

Widget _besideTree(BuildContext context, _Browse b, double width,
    VoidCallback redraw, Widget Function() places, Widget child) {
  if (!b.nav.beside) {
    return Stack(fit: StackFit.expand, children: [
      child,
      if (b.nav.overlay) ...[
        GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: () {
              b.nav.overlay = false;
              redraw();
            }),
        Align(
            alignment: AlignmentDirectional.centerStart,
            child: FloatSurface(
                width: math.min(width, math.max(190, b.nav.width)),
                child: places())),
      ]
    ]);
  }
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
              b.nav.width = _treeWidth(b, width) +
                  (rtl ? -d.primaryDelta! : d.primaryDelta!);
              b.nav.width = _treeWidth(b, width);
              redraw();
            },
            onHorizontalDragEnd: (_) => b.nav.save(),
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
    b.nav.width.clamp(110, math.max(110, width * .5));
double _besideWidth(_Browse b, double width) =>
    b.nav.beside ? width - _treeWidth(b, width) - _treeEdge : width;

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

bool _navigates(_Browse b) =>
    b.folder.isNotEmpty || b.back.isNotEmpty || b.forward.isNotEmpty;

Widget _sizeSlider(LumitTheme t, _Browse b, ValueChanged<double> resize) =>
    LumitTooltip(
        message: l10n.assetsPreviewSize,
        child: ValueListenableBuilder<double>(
            valueListenable: b.zoom,
            builder: (_, size, __) => HouseSlider(
                  key: const ValueKey('asset-size'),
                  width: 74,
                  min: 0,
                  max: 100,
                  value: size,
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

Widget _selectionStrip(
        LumitTheme t, Widget strip, Object? payload, String name) =>
    Container(
        key: const ValueKey('asset-selected-strip'),
        height: 92,
        padding: const EdgeInsetsDirectional.fromSTEB(8, 7, 8, 2),
        decoration: BoxDecoration(
            border: Border(top: BorderSide(width: t.m.edge, color: t.m.line))),
        child: payload == null
            ? strip
            : LiftDraggable<Object>(
                data: payload,
                feedback: FloatSurface(
                    child: Padding(
                        padding: const EdgeInsets.all(7),
                        child: Text(name, style: t.body))),
                child: strip));
