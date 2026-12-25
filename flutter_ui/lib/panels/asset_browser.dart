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

enum _View { list, grid, details }

enum _Filter {
  all,
  favourites,
  recent,
  unused,
  missing,
  comps,
  graphs,
  video,
  stills,
  audio
}

String _filterTitle(_Filter f) => [
      l10n.assetsAll,
      l10n.assetsFavourites,
      l10n.assetsRecent,
      l10n.assetsUnused,
      l10n.assetsMissing,
      l10n.assetsComps,
      l10n.assetsGraphs,
      l10n.assetsVideo,
      l10n.assetsStills,
      l10n.assetsAudio
    ][f.index];

class _Browse {
  final Workspace workspace;
  final String key;
  late final ValueNotifier<double> zoom;
  double get size => zoom.value;
  _View get view => size == 0
      ? _View.list
      : size < 40
          ? _View.details
          : _View.grid;
  ({int index, double offset})? focus;

  late bool info;
  final selection = <String>{};
  String query = "";
  String? anchor, cursor;

  late bool filmstrip;
  _Filter filter = _Filter.all;
  final back = <String>[], forward = <String>[];
  String folder = '';
  final external = <String, LibraryAsset>{};

  bool newest = false;
  final offsets = <String, double>{};
  _Browse(this.workspace, bool library)
      : key = (library ? 'library.' : 'project.') +
            (workspace.activeUserWorkspace ??
                workspace.activePreset?.name ??
                'edit') {
    final saved = workspace.assetBrowser[key] as Map?;
    final initial = switch (saved?['view']) {
      'grid' =>
        40.0 + (((saved?['size'] as num?)?.toDouble() ?? 152) - 100) * .3,
      'details' => 21.0,
      'list' => 0.0,
      _ => library || workspace.activePreset == WorkspacePreset.cut ? 21.0 : 0.0
    };
    zoom = ValueNotifier(
        ((saved?['zoom'] as num?)?.toDouble() ?? initial).clamp(0, 100));
    info = saved?['info'] ?? (view == _View.list);

    newest = saved?['newest'] == true;
    filmstrip = saved?['filmstrip'] == true;
  }
  void displayLike(_Browse other) {
    zoom.value = other.size;
    filmstrip = other.filmstrip;
    info = other.info;
  }

  void save() {
    workspace.assetBrowser[key] = {
      'zoom': size,
      'info': info,
      'filmstrip': filmstrip,
      'newest': newest,
    };
    final other = (key.startsWith('library.') ? 'project.' : 'library.') +
        key.substring(key.indexOf('.') + 1);
    workspace.assetBrowser[other] = {
      ...?workspace.assetBrowser[other] as Map?,
      'zoom': size,
      'filmstrip': filmstrip,
      'info': info
    };
    workspace.save();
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
    filter = _Filter.all;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (scroll.hasClients && folder == dest) {
        scroll.jumpTo(
            (offsets[dest] ?? 0).clamp(0, scroll.position.maxScrollExtent));
      }
    });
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
        {bool active = false}) =>
    Builder(
        builder: (context) => LumitTooltip(
            message: label,
            child: HouseButton(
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

Widget _browserHeader(
  BuildContext context,
  _Browse b,
  double width, {
  required bool library,
  required Widget search,
  required TextEditingController query,
  required VoidCallback switchScope,
  required ValueChanged<_Filter> filter,
  required ValueChanged<double> resize,
  required VoidCallback redraw,
  bool hasMissing = false,
  Widget Function(Widget)? libraryButton,
  Widget Function(Widget)? projectButton,
  List<_Choice> Function()? extra,
}) {
  final t = ThemeScope.of(context).theme;
  final height =
      math.max(Segment.height, t.density.timelineChromeControl ?? 0.0);
  Widget scope(String text, bool selected) {
    return SegmentOption(
        active: selected,
        horizontalPadding: width < 205 ? 4 : 8,
        onTap: selected ? () {} : switchScope,
        child: Text(t.kickerCase(text),
            style: selected ? t.kickerOn : t.kicker,
            maxLines: 1,
            overflow: TextOverflow.ellipsis));
  }

  final local = scope(l10n.panelProject, !library);
  final shared = scope(l10n.assetsLibrary, library);
  final tabs = Segment(tall: height, children: [
    Flexible(child: projectButton?.call(local) ?? local),
    if (!kIsWeb) Flexible(child: libraryButton?.call(shared) ?? shared)
  ]);
  final single = width >= 480;
  final narrow = width < 222;
  final slider = _sizeSlider(
      t,
      b,
      resize,
      narrow
          ? width - 2 * projectRowPadding
          : width < 265
              ? 68
              : width < 540
                  ? 96
                  : 120);
  final tools = Row(children: [
    Expanded(
        child: ValueListenableBuilder<TextEditingValue>(
            valueListenable: query,
            child: search,
            builder: (_, value, field) => Row(children: [
                  Expanded(child: field!),
                  if (value.text.isNotEmpty)
                    _button(t, l10n.clear, LumitIcons.close, (_) {
                      query.clear();
                    }),
                ]))),
    const SizedBox(width: 4),
    if (width >= 240)
      _button(
          t,
          l10n.assetsFavourites,
          LumitIcons.star,
          (_) => filter(b.filter == _Filter.favourites
              ? _Filter.all
              : _Filter.favourites),
          active: b.filter == _Filter.favourites),
    _filters(context, b, filter, library: library, hasMissing: hasMissing),
    _viewMenu(context, b, redraw, library: library, extra: extra)
  ]);
  return Padding(
      padding: EdgeInsetsDirectional.fromSTEB(
          projectRowPadding, 6, projectRowPadding, 5),
      child: Column(mainAxisSize: MainAxisSize.min, children: [
        Row(children: [
          Flexible(
              fit: single ? FlexFit.loose : FlexFit.tight,
              child: Align(
                  widthFactor: 1,
                  alignment: AlignmentDirectional.centerStart,
                  child: tabs)),
          if (single) ...[
            const SizedBox(width: 8),
            Expanded(flex: 2, child: tools)
          ],
          if (!narrow) ...[const SizedBox(width: 8), slider]
        ]),
        if (!single) ...[const SizedBox(height: 5), tools],
        if (narrow) Align(alignment: Alignment.centerRight, child: slider),
      ]));
}

Widget _viewMenu(BuildContext context, _Browse b, VoidCallback redraw,
    {required bool library, List<_Choice> Function()? extra}) {
  final t = ThemeScope.of(context).theme;
  void set(VoidCallback change) {
    change();
    b.save();
    redraw();
  }

  return _button(
      t,
      l10n.assetsView,
      LumitIcons.more,
      (at) => _options(context, at, [
            if (library) ...[
              (l10n.assetsByName, () => set(() => b.newest = false), !b.newest),
              (l10n.assetsNewest, () => set(() => b.newest = true), b.newest),
            ],
            (l10n.assetsInfo, () => set(() => b.info = !b.info), b.info),
            if (b.view != _View.list)
              (
                l10n.assetsFilmstrip,
                () => set(() => b.filmstrip = !b.filmstrip),
                b.filmstrip
              ),
            if (extra != null) ...[('', null, null), ...extra()],
          ]));
}

Widget _filters(BuildContext context, _Browse b, void Function(_Filter) filter,
    {required bool library, bool hasMissing = false}) {
  final t = ThemeScope.of(context).theme;
  return _button(
      t,
      l10n.assetsFilters,
      LumitIcons.switches,
      (at) => _options(context, at, [
            for (final f in _Filter.values)
              if ((!library || f != _Filter.unused) &&
                  (hasMissing || f != _Filter.missing))
                (_filterTitle(f), () => filter(f), b.filter == f)
          ]),
      active: b.filter != _Filter.all);
}

Widget _navigation(
    BuildContext context,
    _Browse b,
    List<(String, String)> trail,
    void Function(String, int) enter,
    void Function(_Filter) filter,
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
                          for (final (id, title) in trail) ...[
                            if (id.isNotEmpty)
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
            if (b.filter != _Filter.all)
              Flexible(
                  child: HouseButton(
                      small: true,
                      active: true,
                      onPressed: () => filter(_Filter.all),
                      child: Row(mainAxisSize: MainAxisSize.min, children: [
                        Flexible(
                            child: Text(_filterTitle(b.filter),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: t.body)),
                        const SizedBox(width: 5),
                        glyph.LumitIcon(LumitIcons.close,
                            size: 10, colour: t.textSecondary)
                      ]))),
          ])));
}

Widget _sizeSlider(
        LumitTheme t, _Browse b, ValueChanged<double> resize, double width) =>
    LumitTooltip(
        message: l10n.assetsPreviewSize,
        child: Row(mainAxisSize: MainAxisSize.min, children: [
          if (width >= 90) ...[
            glyph.LumitIcon(LumitIcons.still, size: 13, colour: t.textMuted),
            const SizedBox(width: 5)
          ],
          ValueListenableBuilder<double>(
              valueListenable: b.zoom,
              builder: (_, size, __) => HouseSlider(
                    key: const ValueKey('asset-size'),
                    width: width >= 90 ? width - 18 : width,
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
                  ))
        ]));
