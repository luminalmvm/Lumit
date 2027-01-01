import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../panels/timeline_extras_frb.dart' show Segment, SegmentOption;
import '../state/portfolio.dart';
import '../theme/portfolio_ink.dart';
import '../theme/theme.dart';
import '../widgets/accent_swatches.dart';
import '../widgets/controls.dart';
import 'portfolio_page_tiles.dart';

typedef PortfolioEdit = PortfolioPage Function(PortfolioPage);

class PortfolioLookTab extends StatefulWidget {
  final PortfolioPage page;
  final bool editable;
  final FocusNode focus;
  final ValueChanged<PortfolioEdit?> onShow;
  final ValueChanged<PortfolioEdit> onSet;

  const PortfolioLookTab({
    super.key,
    required this.page,
    required this.editable,
    required this.focus,
    required this.onShow,
    required this.onSet,
  });

  @override
  State<PortfolioLookTab> createState() => _PortfolioLookTabState();
}

class _PortfolioLookTabState extends State<PortfolioLookTab> {
  int _group = 0, _at = 0;
  bool _keyed = false;

  List<List<PortfolioEdit>> get _choices => [
        [
          for (final l in PortfolioLayout.values) (p) => p.copyWith(layout: l)
        ],
        [
          for (final g in PortfolioGround.values) (p) => p.copyWith(ground: g)
        ],
        [for (final y in PortfolioType.values) (p) => p.copyWith(type: y)],
        [
          for (final a in PortfolioAccent.values) (p) => p.copyWith(accent: a)
        ],
        [(p) => p.copyWith(captions: !p.captions)],
      ];

  KeyEventResult _key(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final k = event.logicalKey;
    final all = _choices;
    if (k == LogicalKeyboardKey.enter || k == LogicalKeyboardKey.space) {
      if (widget.editable) widget.onSet(all[_group][_at]);
      return KeyEventResult.handled;
    }
    var g = _group, i = _at;
    final on = Directionality.of(context) == TextDirection.rtl ? -1 : 1;
    switch (k) {
      case LogicalKeyboardKey.arrowDown:
        g = (g + 1).clamp(0, all.length - 1);
      case LogicalKeyboardKey.arrowUp:
        g = (g - 1).clamp(0, all.length - 1);
      case LogicalKeyboardKey.arrowRight:
        i += on;
      case LogicalKeyboardKey.arrowLeft:
        i -= on;
      default:
        return KeyEventResult.ignored;
    }
    if (g != _group) i = 0;
    i = i.clamp(0, all[g].length - 1);
    setState(() {
      _group = g;
      _at = i;
      _keyed = true;
    });
    widget.onShow(g < 4 ? all[g][i] : null);
    return KeyEventResult.handled;
  }

  Widget _hover(int group, int at, Widget child) => MouseRegion(
        onEnter: (_) {
          if (_keyed) setState(() => _keyed = false);
          widget.onShow(_choices[group][at]);
        },
        onExit: (_) => widget.onShow(null),
        child: child,
      );

  bool _cursor(int group, int at) =>
      _keyed && widget.focus.hasFocus && _group == group && _at == at;

  Widget _ringed(LumitTheme t, int group, int at, Widget child) =>
      Container(
        foregroundDecoration: _cursor(group, at)
            ? t.m.focusRing(radius: t.m.rMd)
            : const BoxDecoration(),
        child: child,
      );

  Widget _label(LumitTheme t, String words) => Padding(
        padding: const EdgeInsets.only(top: 14, bottom: 6),
        child: Text(words, style: t.small.copyWith(color: t.textSecondary)),
      );

  Widget _card(LumitTheme t, int group, int at, String id, bool chosen,
          Widget picture, String words) =>
      Expanded(
        child: _hover(
          group,
          at,
          _ringed(
            t,
            group,
            at,
            HouseCard(
              key: ValueKey<String>('portfolio-$id'),
              chosen: chosen,
              height: 66,
              padding: const EdgeInsets.fromLTRB(6, 8, 6, 6),
              onTap: widget.editable
                  ? () => widget.onSet(_choices[group][at])
                  : null,
              child: Column(
                children: [
                  Expanded(child: Center(child: picture)),
                  const SizedBox(height: 4),
                  Text(words,
                      style: chosen ? t.small.copyWith(color: t.textPrimary) : t.small),
                ],
              ),
            ),
          ),
        ),
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final page = widget.page;
    Widget gap() => const SizedBox(width: 6);
    return Focus(
      focusNode: widget.focus,
      onKeyEvent: _key,
      onFocusChange: (has) {
        if (!has && _keyed) widget.onShow(null);
        setState(() {});
      },
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(14, 0, 14, 14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            _label(t, l10n.portfolioLayout),
            Row(
              children: [
                for (final (i, l) in PortfolioLayout.values.indexed) ...[
                  if (i > 0) gap(),
                  _card(
                    t,
                    0,
                    i,
                    'layout-${l.name}',
                    page.layout == l,
                    CustomPaint(
                        size: const Size(40, 24),
                        painter: _LayoutPicture(l, t.m.inkAt(0.35))),
                    switch (l) {
                      PortfolioLayout.rows => l10n.portfolioLayoutRows,
                      PortfolioLayout.grid => l10n.portfolioLayoutGrid,
                      PortfolioLayout.column => l10n.portfolioLayoutColumn,
                    },
                  ),
                ],
              ],
            ),
            _label(t, l10n.portfolioBackground),
            Align(
              alignment: AlignmentDirectional.centerStart,
              child: Segment(
                tall: 24,
                children: [
                  for (final (i, g) in PortfolioGround.values.indexed)
                    _hover(
                      1,
                      i,
                      _ringed(
                        t,
                        1,
                        i,
                        SegmentOption(
                          key: ValueKey<String>('portfolio-ground-${g.name}'),
                          active: page.ground == g,
                          focusable: true,
                          onTap: () {
                            if (widget.editable) widget.onSet(_choices[1][i]);
                          },
                          child: Padding(
                            padding: const EdgeInsets.symmetric(horizontal: 10),
                            child: Text(
                                switch (g) {
                                  PortfolioGround.dark => l10n.schemeDark,
                                  PortfolioGround.light => l10n.schemeLight,
                                  PortfolioGround.auto =>
                                    l10n.portfolioGroundAuto,
                                },
                                style: t.small.copyWith(
                                    color: page.ground == g
                                        ? t.textPrimary
                                        : t.textSecondary)),
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
            _label(t, l10n.portfolioType),
            Row(
              children: [
                for (final (i, y) in PortfolioType.values.indexed) ...[
                  if (i > 0) gap(),
                  _card(
                    t,
                    2,
                    i,
                    'type-${y.name}',
                    page.type == y,
                    Text('Aa',
                        style: portfolioHeadStyle(y, 20, t.textPrimary,
                            height: 1)),
                    switch (y) {
                      PortfolioType.sans => l10n.portfolioTypeGrotesk,
                      PortfolioType.serif => l10n.portfolioTypeSerif,
                      PortfolioType.mono => l10n.portfolioTypeMono,
                    },
                  ),
                ],
              ],
            ),
            _label(t, l10n.settingsAccent),
            Align(
              alignment: AlignmentDirectional.centerStart,
              child: AccentSwatches(
                colours: PortfolioInk.accents,
                chosen: page.accent.index,
                ringed: _keyed && widget.focus.hasFocus && _group == 3
                    ? _at
                    : null,
                size: 18,
                gap: 6,
                radius: 9,
                keyOf: (i) =>
                    'portfolio-accent-${PortfolioAccent.values[i].name}',
                onShow: (i) =>
                    widget.onShow(i == null ? null : _choices[3][i]),
                onPick: (i) {
                  if (widget.editable) widget.onSet(_choices[3][i]);
                },
              ),
            ),
            const SizedBox(height: 14),
            _ringed(
              t,
              4,
              0,
              Row(
                children: [
                  Expanded(child: Text(l10n.portfolioTitles, style: t.bodyPrimary)),
                  HouseToggle(
                    key: const ValueKey('portfolio-titles'),
                    value: page.captions,
                    onChanged: (_) {
                      if (widget.editable) widget.onSet(_choices[4][0]);
                    },
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _LayoutPicture extends CustomPainter {
  final PortfolioLayout layout;
  final Color ink;
  const _LayoutPicture(this.layout, this.ink);

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()..color = ink;
    void box(double x, double y, double w, double h) => canvas.drawRRect(
        RRect.fromRectAndRadius(
            Rect.fromLTWH(x, y, w, h), const Radius.circular(1.5)),
        paint);
    final w = size.width, h = size.height;
    switch (layout) {
      case PortfolioLayout.rows:
        box(0, 0, w * 0.3, h * 0.45);
        box(w * 0.34, 0, w * 0.3, h * 0.45);
        box(w * 0.68, 0, w * 0.32, h * 0.45);
        box(0, h * 0.55, w * 0.62, h * 0.45);
        box(w * 0.66, h * 0.55, w * 0.34, h * 0.45);
      case PortfolioLayout.grid:
        for (var r = 0; r < 2; r++) {
          for (var c = 0; c < 3; c++) {
            box(c * w * 0.345, r * h * 0.55, w * 0.31, h * 0.45);
          }
        }
      case PortfolioLayout.column:
        box(0, 0, w, h * 0.45);
        box(0, h * 0.55, w, h * 0.45);
    }
  }

  @override
  bool shouldRepaint(_LayoutPicture old) =>
      old.layout != layout || old.ink != ink;
}
