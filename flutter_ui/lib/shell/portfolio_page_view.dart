import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../theme/portfolio_ink.dart';
import '../widgets/controls.dart';
import 'portfolio_in_place.dart';
import 'portfolio_page_tiles.dart';
import 'wordmark.dart';

final ValueNotifier<Offset?> portfolioCarried = ValueNotifier(null);

int? portfolioLead(List<PortfolioItem> items) {
  for (final (i, item) in items.indexed) {
    if (item is PortfolioPiece && item.featured && item.removed == null) {
      return i;
    }
  }
  return null;
}

Rect? portfolioBoxOf(BuildContext context) {
  final box = context.findRenderObject();
  if (box is! RenderBox || !box.hasSize) return null;
  return Rect.fromPoints(box.localToGlobal(Offset.zero),
      box.localToGlobal(box.size.bottomRight(Offset.zero)));
}

class PortfolioPageHooks {
  final void Function(int? at) choose;
  final void Function(int at, BuildContext tile) open;
  final void Function(String? field) edit;
  final void Function(String field, String text) keep;
  final void Function(int? link, BuildContext at) link;
  final void Function(BuildContext at) picture;
  final VoidCallback available;
  final void Function(int at) feature, remove;
  final void Function(PortfolioCarry carry, int at) drop;
  final void Function(PortfolioCarry carry) dropLead;
  final void Function(int at, Offset where) menu;
  final bool Function() accepting;

  const PortfolioPageHooks({
    required this.choose,
    required this.open,
    required this.edit,
    required this.keep,
    required this.link,
    required this.picture,
    required this.available,
    required this.feature,
    required this.remove,
    required this.drop,
    required this.dropLead,
    required this.menu,
    required this.accepting,
  });
}

class PortfolioPageView extends StatefulWidget {
  final PortfolioPage page;
  final List<PortfolioItem> items;
  final String name;
  final double width;
  final bool light, editable;
  final int? chosen;
  final String? editing;
  final PortfolioPageHooks hooks;
  final Map<int, GlobalKey> keys;
  final Map<int, List<int>> rows;

  const PortfolioPageView({
    super.key,
    required this.page,
    required this.items,
    required this.name,
    required this.width,
    required this.light,
    required this.editable,
    required this.chosen,
    required this.editing,
    required this.hooks,
    required this.keys,
    required this.rows,
  });

  @override
  State<PortfolioPageView> createState() => _PortfolioPageViewState();
}

class _PortfolioPageViewState extends State<PortfolioPageView> {
  int? _dropAt;
  final _ground = GlobalKey();
  final Map<String, GlobalKey> _glides = {};
  Set<String>? _seen;
  Set<String> _fresh = const {};
  final Map<String, (double, double)> _sizes = {};
  final List<(Offset, PortfolioPiece, double, double, int)> _leaving = [];
  String? _settle;
  int _runs = 0, _settled = 0;

  @override
  void initState() {
    super.initState();
    portfolioCarried.addListener(_carried);
  }

  @override
  void dispose() {
    portfolioCarried.removeListener(_carried);
    super.dispose();
  }

  void _carried() {
    if (portfolioCarried.value == null && _dropAt != null && mounted) {
      setState(() => _dropAt = null);
    }
  }

  void _hoverAt(int at) {
    if (_dropAt != at) setState(() => _dropAt = at);
  }

  void _dropped(PortfolioCarry carry, int at) {
    final from = carry.from == null ? null : widget.items[carry.from!];
    setState(() {
      _dropAt = null;
      _settle = carry.review ?? (from is PortfolioPiece ? from.review : null);
      _settled++;
    });
    widget.hooks.drop(carry, at);
  }

  @override
  void didUpdateWidget(PortfolioPageView old) {
    super.didUpdateWidget(old);
    if (ThemeScope.of(context).motion.reveal.isStill) return;
    final now = {for (final p in widget.items.whereType<PortfolioPiece>()) p.review};
    final ground = _ground.currentContext?.findRenderObject();
    for (final p in old.items.whereType<PortfolioPiece>()) {
      final box = _glides[p.review]?.currentContext?.findRenderObject();
      final size = _sizes[p.review];
      if (now.contains(p.review) ||
          box is! RenderBox ||
          ground is! RenderBox ||
          !box.hasSize ||
          size == null) {
        continue;
      }
      _leaving.add((
        box.localToGlobal(Offset.zero, ancestor: ground),
        p,
        size.$1,
        size.$2,
        ++_runs
      ));
    }
  }

  PortfolioInk get _ink =>
      PortfolioInk.of(light: widget.light, accent: widget.page.accent.index);

  double get _w => widget.width;
  bool get _narrow => _w <= 600;
  bool get _mid => _w <= 960;
  double get _gutter => _narrow ? 20 : (_w * 0.04).clamp(20, 72).toDouble();

  GlobalKey _keyOf(int i) => widget.keys.putIfAbsent(i, GlobalKey.new);

  @override
  Widget build(BuildContext context) {
    final ink = _ink;
    final items = widget.items;
    final lead = portfolioLead(items);
    final g = _gutter;
    final cw = _w - 2 * g;
    final sections = <({int? heading, List<int> pieces})>[];
    var current = (heading: null as int?, pieces: <int>[]);
    for (final (i, item) in items.indexed) {
      if (item is PortfolioHeading) {
        if (current.heading != null || current.pieces.isNotEmpty) {
          sections.add(current);
        }
        current = (heading: i, pieces: <int>[]);
      } else if (i != lead) {
        current.pieces.add(i);
      }
    }
    if (current.heading != null || current.pieces.isNotEmpty) {
      sections.add(current);
    }
    final jumps = [
      for (final s in sections)
        if (s.heading != null && s.pieces.isNotEmpty)
          (items[s.heading!] as PortfolioHeading).text,
    ];
    final empty = items.whereType<PortfolioPiece>().isEmpty;
    final ids = {for (final p in items.whereType<PortfolioPiece>()) p.review};
    _fresh = _seen == null ? const {} : ids.difference(_seen!);
    _seen = ids;
    widget.rows.clear();
    final motion = ThemeScope.of(context).motion;
    return DefaultTextStyle(
      style: portfolioSans(16, ink.fg2),
      child: Container(
        key: _ground,
        width: _w,
        color: ink.ink,
        child: Stack(children: [
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _bar(ink, g),
            Padding(
              padding: EdgeInsets.fromLTRB(
                  g, _narrow ? 20 : 44, g, _narrow ? 28 : 44),
              child: _head(ink, cw),
            ),
            if (jumps.length >= 2)
              Padding(
                padding: EdgeInsets.fromLTRB(g, 0, g, _narrow ? 20 : 28),
                child: Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final words in jumps)
                      PortfolioPill(
                          ink: ink,
                          label: words.isEmpty ? l10n.portfolioHeading : words),
                  ],
                ),
              ),
            if (lead != null)
              Entrance(
                key: ValueKey<String>(
                    'lead-${(items[lead] as PortfolioPiece).review}'),
                spec: motion.swap,
                child: Padding(
                  padding: EdgeInsets.symmetric(horizontal: g),
                  child: _lead(ink, lead, cw),
                ),
              ),
            if (empty)
              Padding(
                padding: EdgeInsets.symmetric(horizontal: g),
                child: _emptySlots(ink, cw),
              ),
            for (final s in sections) _section(ink, s.heading, s.pieces, g, cw),
            if (sections.isEmpty && !empty && _dropAt != null)
              _section(ink, null, const [], g, cw),
            _foot(ink, g),
          ],
        ),
        for (final (at, piece, w, h, run) in _leaving)
          Positioned(
            key: ValueKey<int>(run),
            left: at.dx,
            top: at.dy,
            child: IgnorePointer(
              child: PortfolioOnce(
                spec: motion.reveal.exit,
                onDone: () => setState(() => _leaving.removeWhere((x) => x.$5 == run)),
                builder: (t) => EdgeReveal(
                  progress: 1 - t,
                  child: PortfolioTile(
                    index: -1,
                    piece: piece,
                    ink: ink,
                    width: w,
                    height: h,
                    captions: widget.page.captions,
                    titleSize:
                        widget.page.layout == PortfolioLayout.column ? 22 : 15,
                    chosen: false,
                    editable: false,
                    onPress: () {},
                    onOpen: () {},
                    onFeature: () {},
                    onRemove: () {},
                    onDrop: (_, __) {},
                    accepting: () => false,
                  ),
                ),
              ),
            ),
          ),
        ]),
      ),
    );
  }

  Widget _bar(PortfolioInk ink, double g) {
    final page = widget.page;
    return SizedBox(
      height: _narrow ? 56 : 64,
      child: Padding(
        padding: EdgeInsets.symmetric(horizontal: g),
        child: Row(
          children: [
            const Spacer(),
            if (!_mid) ..._links(ink, words: true),
            if (!_mid && widget.editable && page.links.length < 8) ...[
              _plusLink(ink),
              const SizedBox(width: 28),
            ],
            if (_mail case final mail?)
              Builder(
                builder: (context) => PortfolioPill(
                  ink: ink,
                  label: l10n.portfolioGetInTouch,
                  solid: true,
                  dot: page.available,
                  height: 36,
                  size: 14,
                  pressKey: const ValueKey('portfolio-get-in-touch'),
                  onTap: widget.editable
                      ? () => widget.hooks.link(mail, context)
                      : null,
                ),
              ),
          ],
        ),
      ),
    );
  }

  int? get _mail {
    final at = widget.page.links.indexWhere((l) => l.startsWith('mailto:'));
    return at < 0 ? null : at;
  }

  Widget _plusLink(PortfolioInk ink) => Builder(
        builder: (context) => HoverMark(
          onPressed: () => widget.hooks.link(null, context),
          ringRadius: 4,
          builder: (_, __) => GestureDetector(
            key: const ValueKey('portfolio-link-add'),
            behavior: HitTestBehavior.opaque,
            onTap: () => widget.hooks.link(null, context),
            child: Text(l10n.portfolioLinkGhost,
                style: portfolioSans(15, ink.fg4, height: 1)),
          ),
        ),
      );

  List<Widget> _links(PortfolioInk ink, {required bool words}) => [
        for (final (i, link) in widget.page.links.indexed)
          if (i != _mail) ...[
          Builder(
            builder: (context) {
              final label = portfolioLinkLabel(link);
              final press = widget.editable
                  ? () => widget.hooks.link(i, context)
                  : null;
              if (!words) {
                return PortfolioPill(
                    ink: ink,
                    label: label,
                    pressKey: ValueKey<String>('portfolio-link-$i'),
                    onTap: press);
              }
              return HoverMark(
                onPressed: press,
                ringRadius: 4,
                builder: (_, __) => GestureDetector(
                  key: ValueKey<String>('portfolio-link-$i'),
                  behavior: HitTestBehavior.opaque,
                  onTap: press,
                  child:
                      Text(label, style: portfolioSans(15, ink.fg, height: 1)),
                ),
              );
            },
          ),
          SizedBox(width: words ? 28 : 8),
        ],
      ];

  Widget _text(
    PortfolioInk ink, {
    required String field,
    required String value,
    required String ghost,
    required TextStyle style,
    int max = 120,
    bool multiline = false,
    int lines = 1,
    int? clamp,
  }) =>
      PortfolioInPlace(
        id: field,
        value: value,
        ghost: ghost,
        style: style,
        ghostColour: ink.fg4,
        max: max,
        multiline: multiline,
        lines: lines,
        clamp: clamp,
        editable: widget.editable,
        editing: widget.editing == field,
        onStart: () => widget.hooks.edit(field),
        onKeep: (text) => widget.hooks.keep(field, text),
        onCancel: () => widget.hooks.edit(null),
      );

  Widget _head(PortfolioInk ink, double cw) {
    final page = widget.page;
    final type = page.type;
    final nameSize = _narrow
        ? (_w * 0.115).clamp(36, 48).toDouble()
        : switch (type) {
            PortfolioType.serif => (_w * 0.074).clamp(46, 112).toDouble(),
            PortfolioType.mono => (_w * 0.052).clamp(34, 80).toDouble(),
            PortfolioType.sans => (_w * 0.064).clamp(40, 96).toDouble(),
          };
    final avatarSize = _narrow ? 48.0 : 56.0;
    final initials = widget.name
        .split(RegExp(r'\s+'))
        .where((w) => w.isNotEmpty)
        .take(2)
        .map((w) => w.characters.first.toUpperCase())
        .join();
    final avatar = Builder(
      builder: (context) => HoverMark(
        onPressed: widget.editable ? () => widget.hooks.picture(context) : null,
        ringRadius: avatarSize / 2,
        cursor: widget.editable ? SystemMouseCursors.click : MouseCursor.defer,
        builder: (_, __) => GestureDetector(
        key: const ValueKey('portfolio-picture'),
        behavior: HitTestBehavior.opaque,
        onTap: widget.editable ? () => widget.hooks.picture(context) : null,
        child: Container(
          width: avatarSize,
          height: avatarSize,
          decoration: BoxDecoration(
            shape: BoxShape.circle,
            color: ink.ink3,
            boxShadow: [BoxShadow(color: ink.ring, spreadRadius: 1)],
          ),
          clipBehavior: Clip.antiAlias,
          alignment: Alignment.center,
          child: page.avatar == null
              ? Text(initials,
                  style: portfolioSans(avatarSize * 0.3, ink.fg, height: 1)
                      .copyWith(fontWeight: FontWeight.w500))
              : Image.network(page.avatar!,
                  fit: BoxFit.cover,
                  gaplessPlayback: true,
                  errorBuilder: (_, __, ___) => const SizedBox.shrink()),
        ),
      ),
      ),
    );
    final available = PortfolioPill(
      ink: ink,
      label: l10n.portfolioAvailable,
      dot: true,
      ghost: !page.available,
      pressKey: const ValueKey('portfolio-available'),
      onTap: widget.editable ? widget.hooks.available : null,
    );
    final left = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        avatar,
        SizedBox(height: _narrow ? 16 : 20),
        _text(ink,
            field: 'name',
            value: page.name.isEmpty ? widget.name : page.name,
            ghost: widget.name,
            max: 60,
            style: portfolioHeadStyle(type, nameSize, ink.fg, height: 0.98)),
        SizedBox(height: _narrow ? 12 : 18),
        Wrap(
          spacing: 12,
          runSpacing: 8,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: [
            ConstrainedBox(
              constraints: BoxConstraints(
                  maxWidth: math.max(120, cw * 0.5),
                  minWidth: widget.editing == 'headline' ? 320 : 0),
              child: _text(ink,
                  field: 'headline',
                  value: page.headline,
                  ghost: l10n.portfolioHeadlineGhost,
                  max: 80,
                  style:
                      portfolioSans(_narrow ? 16 : 19, ink.fg3, height: 1.3)),
            ),
            if (widget.editable || page.available) available,
          ],
        ),
      ],
    );
    final aboutStyle = portfolioSans(_narrow ? 15 : 16, ink.fg2);
    final about = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        _text(ink,
            field: 'about',
            value: page.about,
            ghost: l10n.portfolioAbout,
            max: 2000,
            multiline: true,
            lines: 6,
            clamp: _narrow ? 3 : 4,
            style: aboutStyle),
        if (page.about.isNotEmpty && widget.editing != 'about')
          LayoutBuilder(builder: (context, box) {
            final measure = TextPainter(
              text: TextSpan(text: page.about, style: aboutStyle),
              maxLines: _narrow ? 3 : 4,
              textDirection: Directionality.of(context),
              textScaler: MediaQuery.textScalerOf(context),
            )..layout(maxWidth: box.maxWidth);
            final over = measure.didExceedMaxLines;
            measure.dispose();
            if (!over) return const SizedBox.shrink();
            return Padding(
              padding: const EdgeInsets.only(top: 10),
              child: Text('${l10n.portfolioMore} →',
                  style: portfolioMono(13, ink.fg2)),
            );
          }),
        if (_mid) ...[
          const SizedBox(height: 18),
          Wrap(spacing: 0, runSpacing: 8, children: [
            ..._links(ink, words: false),
            if (widget.editable && page.links.length < 8) _plusLink(ink),
          ]),
        ],
      ],
    );
    if (_mid) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [left, const SizedBox(height: 22), about],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        Expanded(child: left),
        const SizedBox(width: 48),
        SizedBox(width: math.min(460, (cw - 48) / 2), child: about),
      ],
    );
  }

  Widget _lead(PortfolioInk ink, int at, double cw) {
    final piece = widget.items[at] as PortfolioPiece;
    final vh = _narrow ? 844.0 : _w * 10 / 16;
    final w = _narrow ? cw : math.min(cw, 0.85 * vh * piece.aspect);
    final h = _narrow ? math.min(cw / piece.aspect, 0.7 * vh) : w / piece.aspect;
    final picture = PortfolioTile(
      key: _keyOf(at),
      index: at,
      piece: piece,
      ink: ink,
      width: w,
      height: h,
      captions: false,
      chosen: widget.chosen == at,
      editable: widget.editable,
      accepting: widget.hooks.accepting,
      onPress: () => widget.hooks.choose(at),
      onOpen: () => _open(at),
      onFeature: () => widget.hooks.feature(at),
      onRemove: () => widget.hooks.remove(at),
      onDrop: (carry, _) => widget.hooks.dropLead(carry),
      onMenu: (o) => widget.hooks.menu(at, o),
    );
    final title = _text(ink,
        field: 'title:$at',
        value: piece.shownTitle,
        ghost: piece.preview.title,
        max: portfolioPieceTitle,
        style: portfolioHeadStyle(widget.page.type, _narrow ? 22 : 28, ink.fg));
    final words = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        title,
        if (piece.about.isNotEmpty)
          Padding(
            padding: const EdgeInsets.only(top: 6),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 620),
              child: Text(piece.about, style: portfolioSans(15, ink.fg3)),
            ),
          ),
      ],
    );
    final facts = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(portfolioFacts(piece), style: portfolioMono(11, ink.fg4)),
        const SizedBox(width: 18),
        PortfolioPill(
            ink: ink,
            label: '▶  ${l10n.portfolioWatch}',
            solid: true,
            height: 36,
            size: 14),
      ],
    );
    final zone = !widget.editable
        ? picture
        : Stack(children: [
            picture,
            Positioned.fill(
              child: IgnorePointer(
                child: ValueListenableBuilder<Offset?>(
                  valueListenable: portfolioCarried,
                  builder: (context, carried, _) {
                    final spec = ThemeScope.of(context).motion.dropZone;
                    final box = widget.keys[at]?.currentContext;
                    final rect = box == null ? null : portfolioBoxOf(box);
                    final over = carried != null &&
                        (rect?.contains(carried) ?? false);
                    return MotionVisibility(
                      visible: carried != null,
                      duration: spec.duration,
                      child: AnimatedPadding(
                        padding: EdgeInsets.all(over ? 0 : 18),
                        duration: spec.duration,
                        curve: spec.curve,
                        child: PortfolioSlot(
                            key: const ValueKey('portfolio-lead-zone'),
                            ink: ink),
                      ),
                    );
                  },
                ),
              ),
            ),
          ]);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Align(
            alignment: AlignmentDirectional.centerStart,
            child: _carryable(at, piece.aspect, zone)),
        Padding(
          padding: EdgeInsets.only(top: _narrow ? 14 : 18),
          child: _narrow
              ? Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [words, const SizedBox(height: 10), facts])
              : Row(
                  crossAxisAlignment: CrossAxisAlignment.end,
                  children: [
                    Expanded(child: words),
                    const SizedBox(width: 24),
                    facts,
                  ],
                ),
        ),
      ],
    );
  }

  void _open(int at) {
    final context = widget.keys[at]?.currentContext;
    if (context != null) widget.hooks.open(at, context);
  }

  Widget _carryable(int at, double aspect, Widget child) {
    if (!widget.editable ||
        widget.editing == 'title:$at' ||
        widget.editing == 'heading:$at') {
      return child;
    }
    final item = widget.items[at];
    return LiftDraggable<PortfolioCarry>(
      data: (from: at, review: null, aspect: aspect),
      onDragUpdate: (d) => portfolioCarried.value = d.globalPosition,
      onDragEnd: () => portfolioCarried.value = null,
      feedback: Builder(builder: (context) {
        final ink = _ink;
        return Container(
          width: 160,
          height: item is PortfolioPiece ? 160 / aspect.clamp(0.5, 2.4) : 40,
          decoration: BoxDecoration(
            color: ink.ink2,
            borderRadius: BorderRadius.circular(10),
          ),
          clipBehavior: Clip.antiAlias,
          alignment: Alignment.center,
          child: item is PortfolioPiece
              ? SizedBox.expand(child: PortfolioPoster(item, ink))
              : Text((item as PortfolioHeading).text,
                  style: portfolioSans(15, ink.fg)),
        );
      }),
      child: child,
    );
  }

  Widget _emptySlots(PortfolioInk ink, double cw) {
    final across = _narrow ? 1 : 3;
    final w = (cw - 20 * (across - 1)) / across;
    return DragTarget<PortfolioCarry>(
      onWillAcceptWithDetails: (_) => widget.hooks.accepting(),
      onAcceptWithDetails: (d) => _dropped(d.data, widget.items.length),
      builder: (context, _, __) => Padding(
        padding: const EdgeInsets.only(top: 0),
        child: Row(
          children: [
            for (var i = 0; i < across; i++) ...[
              if (i > 0) const SizedBox(width: 20),
              SizedBox(
                width: w,
                height: w * 9 / 16,
                child: PortfolioSlot(
                  ink: ink,
                  child: i == across ~/ 2
                      ? Text(l10n.portfolioEmptyLine,
                          key: const ValueKey('portfolio-empty-line'),
                          style: portfolioSans(17, ink.fg3))
                      : null,
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _section(PortfolioInk ink, int? heading, List<int> pieces, double g,
      double cw) {
    final items = widget.items;
    final layout = _narrow ? PortfolioLayout.column : widget.page.layout;
    final carried = portfolioCarried.value != null ? _dropAt : null;
    final placed = <PortfolioPlaced>[];
    final firstAt = heading == null ? 0 : heading + 1;
    final lastAt = pieces.isEmpty ? firstAt : pieces.last + 1;
    for (final i in pieces) {
      if (carried == i) placed.add((index: -1, aspect: 16 / 9, phantom: true));
      placed.add((
        index: i,
        aspect: (items[i] as PortfolioPiece).aspect,
        phantom: false
      ));
    }
    if (carried != null &&
        carried == lastAt &&
        !placed.any((p) => p.phantom) &&
        (pieces.isNotEmpty || carried == firstAt)) {
      placed.add((index: -1, aspect: 16 / 9, phantom: true));
    }
    Widget tile(PortfolioPlaced p, double w, double h) {
      if (p.phantom) {
        final minimal = !ThemeScope.of(context).motion.carries;
        return SizedBox(
          width: minimal ? 4 : w,
          height: h,
          child: minimal
              ? DecoratedBox(
                  decoration: BoxDecoration(
                      color: ink.fg, borderRadius: BorderRadius.circular(2)))
              : DragTarget<PortfolioCarry>(
                  onWillAcceptWithDetails: (_) => widget.hooks.accepting(),
                  onAcceptWithDetails: (d) => _dropped(d.data, carried!),
                  builder: (context, _, __) => PortfolioSlot(ink: ink),
                ),
        );
      }
      final i = p.index;
      final piece = items[i] as PortfolioPiece;
      final column = widget.page.layout == PortfolioLayout.column;
      _sizes[piece.review] = (w, h);
      final settle = ThemeScope.of(context).motion.settle;
      return PortfolioGlide(
        key: _glides.putIfAbsent(piece.review, GlobalKey.new),
        ground: _ground,
        rises: _fresh.contains(piece.review),
        carrying: portfolioCarried.value != null,
        child: _carryable(
          i,
          piece.aspect,
          PortfolioTile(
            key: _keyOf(i),
            index: i,
            piece: piece,
            ink: ink,
            width: w,
            height: h,
            captions: widget.page.captions,
            chosen: widget.chosen == i,
            editable: widget.editable,
            titleSize: column ? 22 : 15,
            title: _text(ink,
                field: 'title:$i',
                value: piece.shownTitle,
                ghost: piece.preview.title,
                max: portfolioPieceTitle,
                clamp: 1,
                style: portfolioSans(column ? 22 : 15,
                    piece.removed != null ? ink.fg3 : ink.fg,
                    height: 1.3)),
            ring: piece.review == _settle && !settle.isStill
                ? PortfolioOnce(
                    key: ValueKey<int>(_settled),
                    spec: settle,
                    builder: (t) => t >= 1 ? const SizedBox.shrink() : DecoratedBox(
                      decoration: BoxDecoration(
                        borderRadius: BorderRadius.circular(portfolioCard + 3),
                        border: Border.all(
                            color: ink.accent.withValues(alpha: 1 - 0.1 * t),
                            width: 3 * (1 - t),
                            strokeAlign: 3),
                      ),
                    ),
                  )
                : null,
            accepting: widget.hooks.accepting,
            onHover: (after) => _hoverAt(after ? i + 1 : i),
            onPress: () => widget.hooks.choose(i),
            onOpen: () => _open(i),
            onFeature: () => widget.hooks.feature(i),
            onRemove: () => widget.hooks.remove(i),
            onDrop: (carry, after) => _dropped(carry, after ? i + 1 : i),
            onMenu: (o) => widget.hooks.menu(i, o),
          ),
        ),
      );
    }

    final Widget tiles;
    switch (layout) {
      case PortfolioLayout.rows:
        final rows = portfolioRows(placed, cw, _mid ? 180 : 200, 20);
        for (final row in rows) {
          _row([for (final (p, _, _) in row) p.index]);
        }
        tiles = Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final (n, row) in rows.indexed) ...[
              if (n > 0) const SizedBox(height: 28),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  for (final (m, (p, w, h)) in row.indexed) ...[
                    if (m > 0) const SizedBox(width: 20),
                    tile(p, w, h),
                  ],
                ],
              ),
            ],
          ],
        );
      case PortfolioLayout.grid:
        final across = _mid ? 2 : math.max(1, ((cw + 20) / 380).floor());
        final w = (cw - 20 * (across - 1)) / across;
        for (var n = 0; n < placed.length; n += across) {
          _row([for (final p in placed.skip(n).take(across)) p.index]);
        }
        tiles = Wrap(
          spacing: 20,
          runSpacing: 28,
          children: [for (final p in placed) tile(p, w, w * 9 / 16)],
        );
      case PortfolioLayout.column:
        final w = _narrow ? cw : math.min(1200.0, cw);
        for (final p in placed) {
          _row([p.index]);
        }
        tiles = Center(
          child: Column(
            children: [
              for (final (n, p) in placed.indexed) ...[
                if (n > 0) SizedBox(height: _narrow ? 22 : 56),
                tile(
                    p,
                    w,
                    _narrow && p.aspect < 0.8
                        ? math.min(w / p.aspect, 560)
                        : w / p.aspect),
              ],
            ],
          ),
        );
    }
    final headingWidget = heading == null
        ? null
        : _headingRule(ink, heading, pieces.length);
    return Padding(
      padding: EdgeInsets.fromLTRB(
          g, heading == null ? (_narrow ? 32 : 48) : (_narrow ? 48 : 72), g, 0),
      child: DragTarget<PortfolioCarry>(
        onWillAcceptWithDetails: (_) => widget.hooks.accepting(),
        onMove: (_) {
          if (pieces.isEmpty) _hoverAt(firstAt);
        },
        onAcceptWithDetails: (d) => _dropped(d.data, _dropAt ?? lastAt),
        builder: (context, _, __) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            if (headingWidget != null) headingWidget,
            tiles,
          ],
        ),
      ),
    );
  }

  void _row(List<int> indices) {
    final row = [for (final i in indices) if (i >= 0) i];
    for (final i in row) {
      widget.rows[i] = row;
    }
  }

  Widget _headingRule(PortfolioInk ink, int at, int count) {
    final heading = widget.items[at] as PortfolioHeading;
    final size = _narrow ? 24.0 : (_w * 0.027).clamp(24, 36).toDouble();
    final chosen = widget.chosen == at;
    final rule = KeyedSubtree(
      key: _keyOf(at),
      child: Container(
        foregroundDecoration: chosen
            ? BoxDecoration(
                borderRadius: BorderRadius.circular(6),
                border: Border.all(
                    color: ink.fg.withValues(alpha: 0.75),
                    width: 2.5,
                    strokeAlign: 3),
              )
            : const BoxDecoration(),
        child: GestureDetector(
          key: ValueKey<String>('portfolio-heading-$at'),
          behavior: HitTestBehavior.opaque,
          onTap: () => widget.hooks.choose(at),
          onSecondaryTapUp: (d) => widget.hooks.menu(at, d.globalPosition),
          child: PortfolioRule(
            ink: ink,
            count: count,
            title: _text(ink,
                field: 'heading:$at',
                value: heading.text,
                ghost: l10n.portfolioHeading,
                max: portfolioHeadingMost,
                style: portfolioHeadStyle(widget.page.type, size, ink.fg)),
          ),
        ),
      ),
    );
    return DragTarget<PortfolioCarry>(
      onWillAcceptWithDetails: (_) => widget.hooks.accepting(),
      onMove: (_) => _hoverAt(at + 1),
      onAcceptWithDetails: (d) => _dropped(d.data, at + 1),
      builder: (context, _, __) =>
          _carryable(at, 4, rule),
    );
  }

  Widget _foot(PortfolioInk ink, double g) => Container(
        margin: EdgeInsets.fromLTRB(g, _narrow ? 64 : 96, g, 0),
        padding: const EdgeInsets.only(top: 22, bottom: 28),
        decoration: BoxDecoration(
          border: Border(top: BorderSide(color: ink.line)),
        ),
        child: DefaultTextStyle(
          style: portfolioSans(13, ink.fg3, height: 1),
          child: Wrap(
            spacing: 24,
            runSpacing: 14,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              SizedBox(
                width: _narrow ? double.infinity : _w - 2 * g - 260,
                child: Row(
                  children: [
                    const LumitMark(size: 16),
                    const SizedBox(width: 8),
                    Text(l10n.portfolioMadeWith,
                        style: portfolioSans(13, ink.fg2, height: 1)),
                  ],
                ),
              ),
              Text(l10n.portfolioReport),
              Text(l10n.portfolioPrivacy),
              Text(l10n.portfolioTerms),
            ],
          ),
        ),
      );
}
