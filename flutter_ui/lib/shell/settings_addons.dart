import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart';

import '../icons/icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../state/addons.dart';
import '../state/external_links.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/tab_wheel.dart';
import 'pro_window.dart' show writtenDay;
import 'settings_rows.dart';

class SettingsPageHeight extends InheritedWidget {
  final double height;
  const SettingsPageHeight(
      {super.key, required this.height, required super.child});

  static double of(BuildContext context) =>
      context
          .dependOnInheritedWidgetOfExactType<SettingsPageHeight>()
          ?.height ??
      600;

  @override
  bool updateShouldNotify(SettingsPageHeight old) => old.height != height;
}

const double _boxLeast = 280;
const double _belowBox = 58;
const double _tabsHeight = 42;
const double _footHeight = 34;
const double _inset = 7;

const double _sizeWidth = 50;
const double _licenceWidth = 310;
const double _columnGap = 12;
const double _narrow = 560;

const Duration _oneTurn = Duration(milliseconds: 250);

const _order = [
  'matte',
  'depth',
  'segmentation',
  'synthesis',
  'speech',
  'alignment',
  'diarization',
  'voice',
  'files',
];

String _tabOf(String task) =>
    task == 'alignment' || task == 'diarization' ? 'speech' : task;

const _alsoCalled = {'segmentation': 'rotoscoping segmentation tracing'};

typedef AddonGroup = ({String task, String title, List<Addon> addons});

List<AddonGroup> addonGroups(AddonService service) {
  final by = <String, List<Addon>>{};
  for (final addon in service.listed) {
    final task = addon.kind == AddonKind.program ? 'files' : addon.task;
    (by[task] ??= []).add(addon);
  }
  final speech = _Speech.of(service);
  int place(Addon addon) {
    final spoken = speech.order.indexOf(addon.id);
    if (spoken >= 0) return spoken;
    return addon.nonCommercial ? 1 << 50 : addon.sizeBytes;
  }

  return [
    for (final task in {..._order, ...by.keys})
      if (by[task] case final addons?)
        (
          task: task,
          title: addonTask(task),
          addons: [
            for (final (_, addon) in addons.indexed.toList()
              ..sort((a, b) {
                final by = place(a.$2).compareTo(place(b.$2));
                return by != 0 ? by : a.$1.compareTo(b.$1);
              }))
              addon,
          ],
        ),
  ];
}

String addonSearchWords(AddonService service, AddonGroup group, Addon addon) {
  final speech = _Speech.of(service);
  final codes = speech.languages[addon.id] ?? const [];
  return [
    addon.name,
    group.title,
    addonTask(_tabOf(group.task)),
    _alsoCalled[group.task] ?? '',
    addonLicence(addon),
    if (codes.isNotEmpty) l10n.speechInstallLanguages(codes.length),
    for (final code in codes) ...[
      speech.names[code] ?? '',
      _english[code] ?? '',
    ],
  ].join(' ');
}

String addonName(Addon addon) => addon.name.isEmpty ? addon.id : addon.name;

String addonLicence(Addon addon) {
  final either = addon.licence.contains(' OR ');
  final parts = addon.licence.split(either ? ' OR ' : ' AND ');
  final list = parts.sublist(0, parts.length - 1).join(', ');
  final licence = list.isEmpty
      ? addon.licence
      : either
          ? l10n.addonLicenceOr(list, parts.last)
          : l10n.addonLicenceAnd(list, parts.last);
  final terms = addon.nonCommercial
      ? l10n.addonNonCommercial
      : addon.notes.contains('non-commercial')
          ? l10n.addonTrainingData
          : null;
  return terms == null ? licence : '$licence\u00a0· $terms';
}

class _Speech {
  final Map<String, List<String>> languages;
  final Map<String, String> names;

  final List<String> order;

  final Set<String> recommended;

  _Speech._(this.languages, this.names, this.order, this.recommended);

  static final _read = Expando<_Speech>();

  static _Speech of(AddonService service) =>
      _read[service.entries] ??= _Speech._from(service.entries);

  factory _Speech._from(List<Addon> entries) {
    final models = speechModels(manifests: [
      for (final entry in entries)
        if (entry.manifest case final manifest?) jsonEncode(manifest),
    ]);
    final routes = speechRoutes();
    final any = routes.where((r) => r.language.isEmpty).firstOrNull;
    return _Speech._(
      {
        for (final model in models)
          if (model.languages.isNotEmpty) model.id: model.languages,
      },
      {for (final l in transcriptionLanguages()) l.code: l.name},
      {
        for (final route in routes) ...route.models,
        for (final route in routes) ...route.aligners,
      }.toList(),
      {...?any?.models.take(1), ...?any?.aligners.take(1)},
    );
  }
}

class AddonCatalogue extends StatefulWidget {
  final AddonService service;

  final String? wanted;
  final ValueChanged<Addon> onInstall;
  final ValueChanged<Addon> onRemove;
  final VoidCallback onFile;

  const AddonCatalogue({
    super.key,
    required this.service,
    this.wanted,
    required this.onInstall,
    required this.onRemove,
    required this.onFile,
  });

  @override
  State<AddonCatalogue> createState() => _AddonCatalogueState();
}

class _AddonCatalogueState extends State<AddonCatalogue> {
  AddonService get _service => widget.service;

  final _scroll = ScrollController();
  final _sections = <String, (GlobalKey, GlobalKey)>{};
  final _tabs = <String, GlobalKey>{};
  final _wantedKey = GlobalKey();

  bool _only = false;
  String? _tab;

  String? _pressed;
  double? _sent;
  int _goes = 0;
  late String? _wanted = widget.wanted;
  Duration _turned = Duration.zero;
  (bool, bool) _atEnd = (false, false);

  int? _free;
  List<Addon>? _weighed;

  List<AddonGroup> _groups = const [];

  @override
  void initState() {
    super.initState();
    _scroll.addListener(_follow);
  }

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  bool _here(Addon addon) =>
      _service.installedById(addon.id) != null ||
      _service.isWaiting(addon.id) ||
      _service.isComing(addon.id);

  Future<void> _weigh() async {
    if (identical(_weighed, _service.installed)) return;
    _weighed = _service.installed;
    final free = await _service.space();
    if (mounted && free != _free) setState(() => _free = free);
  }

  List<double> _starts() {
    double extent(GlobalKey key) =>
        (key.currentContext?.findRenderObject() as RenderSliver?)
            ?.geometry
            ?.scrollExtent ??
        0;
    final starts = <double>[];
    var at = 0.0;
    for (final group in _groups) {
      starts.add(at);
      final (most, last) = _sections[group.task]!;
      at += extent(most) + extent(last);
    }
    return starts;
  }

  void _follow() {
    if (!mounted || !_scroll.hasClients || _groups.isEmpty) return;
    if (_sent case final sent? when (sent - _scroll.offset).abs() > 1) {
      _pressed = _sent = null;
    }
    var now = _pressed;
    if (now == null) {
      final position = _scroll.position;
      final gone = position.maxScrollExtent <= 0
          ? 0.0
          : position.pixels / position.maxScrollExtent;
      final at = position.pixels + gone * position.viewportDimension * 0.9 + 8;
      final starts = _starts();
      final reading = starts.lastIndexWhere((start) => start <= at);
      now = _tabOf(_groups[math.max(0, reading)].task);
    }
    if (now == _tab) return;
    setState(() => _tab = now);
    _centre(now);
  }

  void _centre(String tab) {
    final spec = ThemeScope.of(context).motion.slide;
    if (_tabs[tab]?.currentContext case final button?) {
      unawaited(Scrollable.of(button).position.ensureVisible(
          button.findRenderObject()!,
          alignment: 0.5,
          duration: spec.duration,
          curve: spec.curve));
    }
  }

  void _go(String tab) {
    final at = _groups.indexWhere((group) => _tabOf(group.task) == tab);
    if (at < 0) return;
    _pressed = tab;
    _sent = null;
    _follow();
    final to = math.min(_starts()[at], _scroll.position.maxScrollExtent);
    final spec = ThemeScope.of(context).motion.content;
    if (spec.isStill) {
      _scroll.jumpTo(to);
      _sent = to;
    } else {
      final go = ++_goes;
      unawaited(_scroll
          .animateTo(to, duration: spec.duration, curve: spec.curve)
          .whenComplete(() {
        if (go == _goes && _pressed == tab) _sent = to;
      }));
    }
  }

  void _toWanted() {
    final row = _wantedKey.currentContext;
    if (!mounted || row == null) return;
    _wanted = null;
    unawaited(_scroll.position
        .ensureVisible(row.findRenderObject()!, alignment: 0.35));
  }

  void _uncover(BuildContext row, String title, {bool again = true}) {
    final box = row.findRenderObject()! as RenderBox;
    final list = RenderAbstractViewport.of(box) as RenderBox;
    final heading =
        lineSize(context, title, _titleStyle(ThemeScope.of(context).theme));
    final top = box.localToGlobal(Offset.zero, ancestor: list).dy;
    final by = math.min(
        top - heading.height - _titlePadding.vertical,
        math.max(0.0, top + box.size.height - list.size.height));
    if (by == 0) return;
    _scroll.jumpTo(
        (_scroll.offset + by).clamp(0, _scroll.position.maxScrollExtent));
    if (!again) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (row.mounted) _uncover(row, title, again: false);
    });
  }

  bool _drag(ScrollNotification said) {
    final page = Scrollable.maybeOf(context)?.position;
    bool leaves(double by) => by < 0 ? _atEnd.$1 : by > 0 && _atEnd.$2;
    switch (said) {
      case ScrollStartNotification(dragDetails: _?, :final metrics):
        _atEnd = (metrics.extentBefore <= 0, metrics.extentAfter <= 0);
      case OverscrollNotification(dragDetails: _?, :final overscroll)
          when leaves(overscroll):
        page?.pointerScroll(overscroll);
      case ScrollEndNotification(dragDetails: final end?)
          when page is ScrollPositionWithSingleContext:
        final speed = -(end.primaryVelocity ?? 0);
        if (leaves(speed)) page.goBallistic(speed);
      default:
    }
    return true;
  }

  void _wheel(PointerSignalEvent event) {
    if (event is! PointerScrollEvent || !_scroll.hasClients) return;
    final position = _scroll.position;
    final moves = event.scrollDelta.dy < 0
        ? position.extentBefore > 0
        : position.extentAfter > 0;
    final same = event.timeStamp - _turned < _oneTurn;
    if (moves || same) _turned = event.timeStamp;
    if (!moves && same) {
      GestureBinding.instance.pointerSignalResolver.register(event, (_) {});
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    unawaited(_weigh());
    if (_service.packs.isEmpty) _only = false;
    final all = addonGroups(_service);
    _groups = [
      for (final group in all)
        if ((_only ? group.addons.where(_here).toList() : group.addons)
            case final addons when addons.isNotEmpty)
          (task: group.task, title: group.title, addons: addons),
    ];
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_wanted != null) _toWanted();
      _follow();
    });
    return Padding(
      padding: const EdgeInsets.fromLTRB(
          settingsPagePadding, settingsPagePadding, settingsPagePadding, 0),
      child: Container(
        key: const ValueKey('settings-addons'),
        height: math.max(_boxLeast,
            SettingsPageHeight.of(context) - settingsPagePadding - _belowBox),
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(
          color: t.m.wash,
          borderRadius: BorderRadius.circular(t.m.rMd),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _rail(t, {for (final group in all) _tabOf(group.task)}.toList()),
            Expanded(
                child: _groups.isEmpty
                    ? _nothing(t)
                    : FocusTraversalGroup(child: _list(t))),
            _foot(t),
          ],
        ),
      ),
    );
  }

  Widget _rail(LumitTheme t, List<String> tabs) {
    final showing = [
      for (final tab in tabs)
        if (_groups.any((group) => _tabOf(group.task) == tab)) tab,
    ];
    return Container(
      height: _tabsHeight,
      padding: const EdgeInsets.symmetric(horizontal: 9),
      decoration:
          BoxDecoration(border: Border(bottom: BorderSide(color: t.m.line))),
      child: Row(
        children: [
          Expanded(
            child: TabWheel(
              count: showing.length,
              front: () => math.max(0, showing.indexOf(_tab ?? '')),
              onFront: (at) => _go(showing[at]),
              child: EdgeFade(
                child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  padding: const EdgeInsets.symmetric(horizontal: 2),
                  child: Center(
                    child: SlideTray(
                      chip: t.m
                          .currentBox(context, const {WidgetState.selected}),
                      child: Row(
                        children: [
                          for (final tab in tabs)
                            KeyedSubtree(
                              key: _tabs[tab] ??= GlobalKey(),
                              child: Focus(
                                canRequestFocus: false,
                                skipTraversal: true,
                                onFocusChange: (inside) {
                                  if (inside) _centre(tab);
                                },
                                child: _tabButton(
                                    t, tab, showing.contains(tab)),
                              ),
                            ),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
          if (_service.packs.isNotEmpty)
            Semantics(
              toggled: _only,
              child: HouseButton(
                key: const ValueKey('settings-addons-installed'),
                small: true,
                frameless: true,
                active: _only,
                onPressed: () {
                  setState(() {
                    _only = !_only;
                    _pressed = _sent = null;
                  });
                  _scroll.jumpTo(0);
                },
                padding: _tabPadding,
                child: _tabName(t, l10n.settingsGroupAddonsInstalled),
              ),
            ),
        ],
      ),
    );
  }

  Widget _tabButton(LumitTheme t, String tab, bool shows) => Semantics(
        selected: tab == _tab,
        child: HouseButton(
          key: ValueKey<String>('settings-addons-tab-$tab'),
          small: true,
          frameless: true,
          current: tab == _tab,
          padding: _tabPadding,
          onPressed: shows ? () => _go(tab) : null,
          child: _tabName(t, addonTask(tab)),
        ),
      );

  static const _tabPadding = EdgeInsets.symmetric(horizontal: 5, vertical: 4);

  Widget _tabName(LumitTheme t, String name) => Builder(
        builder: (context) {
          final lit = DefaultTextStyle.of(context).style.color == t.textPrimary;
          return Text(name,
              style: TextStyle(
                  fontSize: 10.5, color: lit ? t.textPrimary : t.textMuted));
        },
      );

  Widget _list(LumitTheme t) {
    final wanted = _groups
        .expand((group) => group.addons)
        .where((addon) =>
            addon.id == widget.wanted || addon.name == widget.wanted)
        .firstOrNull;
    Widget row(AddonGroup group, Addon addon) {
      final row = Builder(
        key: ValueKey<String>('settings-addon-${addon.id}'),
        builder: (context) => Focus(
          canRequestFocus: false,
          skipTraversal: true,
          onFocusChange: (inside) {
            if (inside) _uncover(context, group.title);
          },
          child: AddonRow(
            service: _service,
            addon: addon,
            onInstall: widget.onInstall,
            onRemove: widget.onRemove,
          ),
        ),
      );
      return identical(addon, wanted)
          ? KeyedSubtree(key: _wantedKey, child: row)
          : row;
    }

    Widget inset(List<Widget> rows, {double below = 0}) => Padding(
          padding: EdgeInsets.fromLTRB(_inset, 0, _inset, below),
          child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch, children: rows),
        );

    return NotificationListener<ScrollMetricsNotification>(
      onNotification: (_) => true,
      child: NotificationListener<ScrollNotification>(
        onNotification: _drag,
        child: EdgeFade(
          axis: Axis.vertical,
          before: false,
          child: Listener(
            onPointerSignal: _wheel,
            child: ScrollConfiguration(
              behavior: const HouseScrollBehavior(),
              child: CustomScrollView(
                key: const ValueKey('settings-addons-list'),
                controller: _scroll,
                physics: const ClampingScrollPhysics(),
                slivers: [
                  for (final (i, group) in _groups.indexed) ...[
                    SliverMainAxisGroup(
                      key: (_sections[group.task] ??=
                              (GlobalKey(), GlobalKey()))
                          .$1,
                      slivers: [
                        PinnedHeaderSliver(child: _heading(t, group.title)),
                        _BelowHeading(
                          child: inset([
                            for (final addon
                                in group.addons.take(group.addons.length - 1))
                              row(group, addon),
                          ]),
                        ),
                      ],
                    ),
                    SliverToBoxAdapter(
                      key: _sections[group.task]!.$2,
                      child: inset([row(group, group.addons.last)],
                          below: i == _groups.length - 1 ? 14 : 8),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _heading(LumitTheme t, String title) => Listener(
        behavior: HitTestBehavior.opaque,
        child: Padding(
          padding: _titlePadding,
          child: Semantics(
            header: true,
            child: Text(title, style: _titleStyle(t)),
          ),
        ),
      );

  static const _titlePadding = EdgeInsets.fromLTRB(
      settingsRowPadding + 1, 13, settingsRowPadding + 1, 5);

  TextStyle _titleStyle(LumitTheme t) =>
      t.bodyPrimary.copyWith(fontSize: 13, fontWeight: FontWeight.w500);

  Widget _nothing(LumitTheme t) => Center(
        child: _service.listFailure == null
            ? _service.fresh
                ? null
                : const DoneMark(done: false)
            : Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(l10n.settingsAddonsNoList,
                      style: t.body.copyWith(color: t.textMuted)),
                  const SizedBox(height: 10),
                  _again(t),
                ],
              ),
      );

  Widget _again(LumitTheme t) => HouseButton(
        key: const ValueKey('settings-addons-again'),
        small: true,
        onPressed: _service.checking ? null : () => unawaited(_service.check()),
        child: Text(l10n.backupTryAgain, style: t.small),
      );

  Widget _foot(LumitTheme t) {
    final packs = _service.packs;
    final lost = _service.listFailure != null;
    final listed = _service.listedOn;
    final runtime = _service.runtimeDownload;
    final said = _groups.isEmpty
        ? ''
        : lost
            ? listed == null
                ? l10n.settingsAddonsNoList
                : l10n.settingsAddonsListFrom(writtenDay(listed))
            : packs.isNotEmpty
                ? [
                    l10n.settingsAddonsTotal(packs.length,
                        byteSize(packs.fold(0, (n, a) => n + a.sizeBytes))),
                    if (_free case final free?) l10n.exportFree(_room(free)),
                  ].join(' · ')
                : _service.hasRuntime || runtime == 0 || _tab == 'files'
                    ? ''
                    : l10n.settingsAddonsFirst(byteSize(runtime));
    return Container(
      height: _footHeight,
      padding: const EdgeInsetsDirectional.only(
          start: settingsRowPadding + 1, end: 10),
      decoration:
          BoxDecoration(border: Border(top: BorderSide(color: t.m.line))),
      child: Row(
        children: [
          Expanded(
            child: Text(said,
                key: const ValueKey('settings-addons-foot'),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.small.copyWith(color: t.textMuted)),
          ),
          if (lost && _groups.isNotEmpty) ...[
            const SizedBox(width: 8),
            _again(t),
          ],
          const SizedBox(width: 8),
          HouseButton(
            key: const ValueKey('settings-addon-install-from-file'),
            small: true,
            onPressed: widget.onFile,
            child: Text(l10n.settingsAddonsInstallFromFile, style: t.small),
          ),
        ],
      ),
    );
  }
}

String _room(int bytes) =>
    bytes < 10 << 30 ? byteSize(bytes) : '${bytes >> 30} ${l10n.unitGb}';

class _BelowHeading extends SliverToBoxAdapter {
  const _BelowHeading({super.child});

  @override
  RenderSliverToBoxAdapter createRenderObject(BuildContext context) =>
      _RenderBelowHeading();
}

class _RenderBelowHeading extends RenderSliverToBoxAdapter {
  final _clip = LayerHandle<ClipRectLayer>();

  @override
  void paint(PaintingContext context, Offset offset) {
    final under = constraints.overlap;
    if (under <= 0) {
      _clip.layer = null;
      return super.paint(context, offset);
    }
    if (geometry!.paintExtent <= under) return;
    _clip.layer = context.pushClipRect(
        needsCompositing,
        offset,
        Rect.fromLTRB(
            0, under, constraints.crossAxisExtent, geometry!.paintExtent),
        super.paint,
        oldLayer: _clip.layer);
  }

  @override
  void dispose() {
    _clip.layer = null;
    super.dispose();
  }
}

class AddonRow extends StatefulWidget {
  final AddonService service;
  final Addon addon;
  final ValueChanged<Addon> onInstall;
  final ValueChanged<Addon> onRemove;

  const AddonRow({
    super.key,
    required this.service,
    required this.addon,
    required this.onInstall,
    required this.onRemove,
  });

  @override
  State<AddonRow> createState() => _AddonRowState();
}

class _AddonRowState extends State<AddonRow> {
  static const double _hang = 6;

  bool _open = false;

  AddonService get _service => widget.service;
  Addon get _addon => widget.addon;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final languages =
        _Speech.of(_service).languages[_addon.id] ?? const <String>[];
    return HoverFill(
      radius: BorderRadius.circular(t.m.rSm),
      child: Padding(
        padding: const EdgeInsetsDirectional.only(start: 10 - _hang, end: 6),
        child: LayoutBuilder(
          builder: (context, box) {
            Widget hung(Widget child) => Padding(
                padding: const EdgeInsetsDirectional.only(start: _hang),
                child: child);
            final speaks = languages.isNotEmpty;
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                hung(box.maxWidth < _narrow
                    ? _stacked(t, below: speaks ? 0 : 7)
                    : _line(t, joined: speaks)),
                if (speaks) ...[
                  _twirl(t, languages.length),
                  const SizedBox(height: 5),
                  OpenReveal(
                      open: _open, child: hung(_languages(t, languages))),
                ],
              ],
            );
          },
        ),
      ),
    );
  }

  bool get _coming => _service.isComing(_addon.id);
  bool get _busy => _coming || _service.isWaiting(_addon.id);

  Widget _line(LumitTheme t, {required bool joined}) => Container(
        padding: joined ? const EdgeInsets.only(top: 7) : EdgeInsets.zero,
        constraints: BoxConstraints(minHeight: joined ? 27 : settingsRowHeight),
        child: Row(
          children: [
            Expanded(child: _name(t)),
            const SizedBox(width: _columnGap),
            if (_busy)
              SizedBox(
                width: _sizeWidth + _columnGap + _licenceWidth,
                child: Row(children: [
                  const SizedBox(width: _columnGap),
                  Expanded(child: _progress(t)),
                  const SizedBox(width: 8),
                  ..._buttons(t),
                ]),
              )
            else ...[
              SizedBox(
                width: _sizeWidth,
                child: _size(t, TextAlign.end),
              ),
              const SizedBox(width: _columnGap),
              SizedBox(
                width: _licenceWidth,
                child: Row(children: [
                  Expanded(child: _licence(t)),
                  const SizedBox(width: 8),
                  ..._buttons(t),
                ]),
              ),
            ],
          ],
        ),
      );

  Widget _stacked(LumitTheme t, {required double below}) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: Row(children: [
              Expanded(child: _name(t)),
              const SizedBox(width: 8),
              ..._buttons(t),
            ]),
          ),
          Padding(
            padding: EdgeInsets.only(bottom: below),
            child: _busy
                ? _progress(t)
                : Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      SizedBox(width: 44, child: _size(t, TextAlign.start)),
                      const SizedBox(width: 8),
                      Expanded(child: _licence(t)),
                    ],
                  ),
          ),
        ],
      );

  Widget _name(LumitTheme t) => Row(
        children: [
          Flexible(
            child: Text(addonName(_addon),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.bodyPrimary.copyWith(fontWeight: FontWeight.w500)),
          ),
          if (_Speech.of(_service).recommended.contains(_addon.id)) ...[
            const SizedBox(width: 7),
            HouseBadge(label: l10n.firstRunRecommended, dot: false),
          ],
          if (_why == null && !_busy && _installed != null) ...[
            const SizedBox(width: 7),
            Semantics(
              label: l10n.speechInstallInstalled,
              child: DoneMark(
                  plain: true, arrives: _service.finished == _addon.id),
            ),
          ],
        ],
      );

  Widget _size(LumitTheme t, TextAlign align) => Text(
        byteSize(_addon.sizeBytes),
        textAlign: align,
        maxLines: 1,
        style: t.body.copyWith(color: t.textMuted),
      );

  Addon? get _installed => _service.installedById(_addon.id);

  String? get _why {
    final failed = _service.failureOf(_addon.id);
    if (failed != null) return addonFailureText(failed);
    final here = _installed;
    if (here == null) return null;
    if (here.broken) return l10n.settingsAddonsBroken;
    return _service.runsAlone(here) ? null : l10n.settingsAddonsNeedsRuntime;
  }

  Widget _licence(LumitTheme t) {
    if (_why case final why?) {
      return Text(why, style: t.bodyStrong.copyWith(color: t.warning));
    }
    final licence = addonLicence(_addon);
    final muted = t.body.copyWith(color: t.textMuted);
    if (_addon.licenceUrl.isEmpty) return Text(licence, style: muted);
    void open() => unawaited(openExternalLink(_addon.licenceUrl));
    return Align(
      alignment: AlignmentDirectional.centerStart,
      child: HoverMark(
        onPressed: open,
        ringRadius: 2,
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('settings-addon-licence-${_addon.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: open,
          child: Text(
            licence,
            semanticsLabel: '${l10n.settingsAddonsLicence}, $licence',
            style: muted.copyWith(
              color: Color.lerp(t.textMuted, t.textPrimary, lit),
              decoration:
                  lit > 0.5 ? TextDecoration.underline : TextDecoration.none,
              decorationColor: t.textMuted,
            ),
          ),
        ),
      ),
    );
  }

  Widget _progress(LumitTheme t) {
    final muted = t.body.copyWith(color: t.textMuted);
    if (!_coming) return Text(l10n.exportQueueWaiting, style: muted);
    if (_service.stage != AddonStage.downloading) {
      return const Align(
        alignment: AlignmentDirectional.centerStart,
        child: DoneMark(done: false),
      );
    }
    final whole = _service.toFetch;
    final here = _service.fetched;
    return Row(
      children: [
        Expanded(
          child: HouseProgressBar(
              fraction: whole == 0 ? 0 : here / whole, height: 5),
        ),
        const SizedBox(width: 10),
        ConstrainedBox(
          constraints: const BoxConstraints(minWidth: 84),
          child: Text(
            l10n.remoteSizeOf(byteCount(here, whole), byteSize(whole)),
            textAlign: TextAlign.end,
            style: muted,
          ),
        ),
      ],
    );
  }

  List<Widget> _buttons(LumitTheme t) {
    Widget button(String key, String label, VoidCallback? onPressed,
            {bool quiet = false}) =>
        Semantics(
          label: addonName(_addon),
          child: HouseButton(
            key: ValueKey<String>('settings-addon-$key-${_addon.id}'),
            small: true,
            frameless: quiet,
            onPressed: onPressed,
            child: Text(label, style: t.small),
          ),
        );
    if (_busy) {
      return [
        button(
            'cancel',
            l10n.cancel,
            _coming && _service.stage == AddonStage.installing
                ? null
                : () => _service.stop(_addon.id),
            quiet: true),
      ];
    }
    final here = _installed;
    final failed = _service.failureOf(_addon.id) != null;
    return [
      if (here != null)
        button(
            'remove',
            l10n.settingsAddonsRemove,
            _service.canRemove(_addon.id)
                ? () => widget.onRemove(_addon)
                : null,
            quiet: true),
      if (_service.offers(_addon.id)) ...[
        if (here != null) const SizedBox(width: 2),
        button(
            'install',
            failed
                ? l10n.backupTryAgain
                : here == null || here.broken
                    ? l10n.settingsAddonsInstall
                    : l10n.settingsAddonsUpdate,
            () => widget.onInstall(_addon)),
      ],
    ];
  }

  Widget _twirl(LumitTheme t, int count) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: Semantics(
          expanded: _open,
          label: addonName(_addon),
          child: HouseButton(
            key: ValueKey<String>('settings-addon-languages-${_addon.id}'),
            small: true,
            frameless: true,
            padding: const EdgeInsetsDirectional.only(end: 5)
                .resolve(Directionality.of(context)),
            onPressed: () => setState(() => _open = !_open),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                TwirlTurn(
                  open: _open,
                  child: lumitIcon(
                      _open ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                      size: iconSize,
                      color: t.textMuted),
                ),
                Text(l10n.speechInstallLanguages(count),
                    style: t.small.copyWith(color: t.textMuted)),
              ],
            ),
          ),
        ),
      );

  Widget _languages(LumitTheme t, List<String> codes) {
    final names = _Speech.of(_service).names;
    return Padding(
      padding: const EdgeInsets.only(bottom: 11),
      child: LayoutBuilder(
        builder: (context, box) {
          final across = math.max(1, (box.maxWidth + 10) ~/ 114);
          return Wrap(
            runSpacing: 4,
            children: [
              for (final code in codes)
                SizedBox(
                  width: (box.maxWidth / across).floorToDouble(),
                  child: Row(
                    children: [
                      Container(
                        width: 3,
                        height: 3,
                        decoration: BoxDecoration(
                            color: t.textMuted, shape: BoxShape.circle),
                      ),
                      const SizedBox(width: 7),
                      Expanded(
                        child: Text(names[code] ?? code,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: t.body),
                      ),
                    ],
                  ),
                ),
            ],
          );
        },
      ),
    );
  }
}

String byteCount(int bytes, int whole) => whole >= 1 << 30
    ? (bytes / (1 << 30)).toStringAsFixed(1)
    : (bytes / (1 << 20)).toStringAsFixed(0);

final Map<String, String> _english = {
  for (final pair in _englishNames.split(', '))
    pair.substring(0, pair.indexOf(' ')): pair.substring(pair.indexOf(' ') + 1),
};

const _englishNames =
    'en English, zh Chinese, de German, es Spanish, ru Russian, ko Korean, '
    'fr French, ja Japanese, pt Portuguese, tr Turkish, pl Polish, '
    'ca Catalan, nl Dutch, ar Arabic, sv Swedish, it Italian, id Indonesian, '
    'hi Hindi, fi Finnish, vi Vietnamese, he Hebrew, uk Ukrainian, el Greek, '
    'ms Malay, cs Czech, ro Romanian, da Danish, hu Hungarian, ta Tamil, '
    'no Norwegian, th Thai, ur Urdu, hr Croatian, bg Bulgarian, '
    'lt Lithuanian, la Latin, mi Māori, ml Malayalam, cy Welsh, sk Slovak, '
    'te Telugu, fa Persian, lv Latvian, bn Bengali, sr Serbian, '
    'az Azerbaijani, sl Slovenian, kn Kannada, et Estonian, mk Macedonian, '
    'br Breton, eu Basque, is Icelandic, hy Armenian, ne Nepali, '
    'mn Mongolian, bs Bosnian, kk Kazakh, sq Albanian, sw Swahili, '
    'gl Galician, mr Marathi, pa Punjabi, si Sinhala, km Khmer, sn Shona, '
    'yo Yoruba, so Somali, af Afrikaans, oc Occitan, ka Georgian, '
    'be Belarusian, tg Tajik, sd Sindhi, gu Gujarati, am Amharic, '
    'yi Yiddish, lo Lao, uz Uzbek, fo Faroese, ht Haitian Creole, ps Pashto, '
    'tk Turkmen, nn Norwegian Nynorsk, mt Maltese, sa Sanskrit, '
    'lb Luxembourgish, my Burmese, bo Tibetan, tl Filipino Tagalog, '
    'mg Malagasy, as Assamese, tt Tatar, haw Hawaiian, ln Lingala, ha Hausa, '
    'ba Bashkir, jw Javanese, su Sundanese, yue Cantonese';
