import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart' show DateFormat, NumberFormat;

import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../state/win32.dart'
    if (dart.library.js_interop) '../state/win32_web.dart';
import '../theme/portfolio_ink.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'portfolio_page_tiles.dart';

String portfolioCount(int n) => NumberFormat.decimalPattern().format(n);

final Map<String, String> _countries = {};

String _country(String code) => _countries[code] ??= countryName(code);

String portfolioDayLabel(String day) {
  final at = DateTime.tryParse(day);
  if (at == null) return day;
  try {
    final tag = l10n.localeName;
    return DateFormat.MMMd(tag == 'en' ? 'en_GB' : tag).format(at);
  } catch (_) {
    return DateFormat.MMMd().format(at);
  }
}

class PortfolioStatsTab extends StatefulWidget {
  final PortfolioState portfolio;
  final bool light;
  const PortfolioStatsTab(
      {super.key, required this.portfolio, required this.light});

  @override
  State<PortfolioStatsTab> createState() => _PortfolioStatsTabState();
}

class _PortfolioStatsTabState extends State<PortfolioStatsTab> {
  int? _day;
  final _chartFocus = FocusNode();

  @override
  void dispose() {
    _chartFocus.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final p = widget.portfolio;
    final s = p.stats;
    final live = ThemeScope.of(context).motion.carries;
    final swap = ThemeScope.of(context).motion.swap;
    for (final (place, _) in s.where) {
      _country(place);
    }
    Widget figure(String id, String label, String value, num n, String under) =>
        Container(
          key: ValueKey<String>('portfolio-stat-$id'),
          width: 190,
          padding: const EdgeInsets.only(right: 20),
          margin: const EdgeInsets.only(right: 20),
          decoration: BoxDecoration(
            border: Border(right: BorderSide(color: t.hairline)),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(label, style: t.small.copyWith(color: t.textSecondary)),
              const SizedBox(height: 6),
              PopDigits(value,
                  value: n,
                  live: live,
                  style: t.mono.copyWith(fontSize: 24, color: t.textPrimary)),
              const SizedBox(height: 6),
              Text(under,
                  style: t.mono.copyWith(fontSize: 10, color: t.textMuted)),
            ],
          ),
        );
    final end = s.plays == 0 ? 0 : (s.finished * 100 / s.plays).round();
    final pieces = [...p.pieces]..sort((a, b) => b.plays.compareTo(a.plays));
    return SingleChildScrollView(
      padding: const EdgeInsets.fromLTRB(22, 18, 22, 18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Expanded(
                child: Wrap(
                  runSpacing: 12,
                  children: [
                    figure('views', l10n.portfolioViews,
                        portfolioCount(s.views), s.views,
                        l10n.portfolioBefore(
                            portfolioCount(s.viewsBefore), p.days)),
                    figure('plays', l10n.portfolioPlays,
                        portfolioCount(s.plays), s.plays,
                        l10n.portfolioBefore(
                            portfolioCount(s.playsBefore), p.days)),
                    figure('end', l10n.portfolioWatchedEnd, '$end%', end, ''),
                  ],
                ),
              ),
              _legend(t),
            ],
          ),
          const SizedBox(height: 18),
          Entrance.fade(
            key: ObjectKey(s),
            spec: swap,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
          Focus(
            focusNode: _chartFocus,
            onFocusChange: (_) => setState(() {}),
            onKeyEvent: (_, e) {
              if (e is! KeyDownEvent && e is! KeyRepeatEvent) {
                return KeyEventResult.ignored;
              }
              final n = s.days.length;
              if (n == 0) return KeyEventResult.ignored;
              if (e.logicalKey == LogicalKeyboardKey.arrowLeft) {
                setState(() => _day = ((_day ?? n) - 1).clamp(0, n - 1));
                return KeyEventResult.handled;
              }
              if (e.logicalKey == LogicalKeyboardKey.arrowRight) {
                setState(() => _day = ((_day ?? -1) + 1).clamp(0, n - 1));
                return KeyEventResult.handled;
              }
              return KeyEventResult.ignored;
            },
            child: SizedBox(
              key: const ValueKey('portfolio-chart'),
              height: 150,
              child: LayoutBuilder(
                builder: (context, box) => MouseRegion(
                  onHover: (e) {
                    final n = s.days.length;
                    if (n == 0) return;
                    final x = (e.localPosition.dx - 28) / (box.maxWidth - 34);
                    setState(() => _day = (x * (n - 1)).round().clamp(0, n - 1));
                  },
                  onExit: (_) => setState(() => _day = null),
                  child: GestureDetector(
                    onTap: _chartFocus.requestFocus,
                    child: CustomPaint(
                      size: Size(box.maxWidth, 150),
                      painter: _Chart(
                        days: s.days,
                        line: t.textPrimary,
                        bar: t.m.inkAt(0.28),
                        grid: t.hairline,
                        label: t.mono.copyWith(fontSize: 9, color: t.textMuted),
                        day: _day,
                        tip: t.textPrimary,
                        tipInk: t.surface0,
                        tipStyle: t.mono.copyWith(fontSize: 10, color: t.surface0),
                        words: (d) => [
                          portfolioDayLabel(d.$1),
                          l10n.portfolioDayViews(d.$2),
                          l10n.portfolioPlaysCount(d.$3),
                        ],
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
          const SizedBox(height: 22),
          Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Expanded(
                flex: 5,
                child: _card(t, 'previews', l10n.reviewTitle, quarters: true, [
                  for (final x in pieces.take(8))
                    _bar(t, x.shownTitle, x.plays,
                        pieces.first.plays, x,
                        light: widget.light),
                ]),
              ),
              const SizedBox(width: 12),
              Expanded(
                flex: 3,
                child: _card(t, 'from', l10n.portfolioFrom, [
                  for (final (site, n) in s.from)
                    _bar(t, site == '' ? l10n.portfolioDirect : site, n,
                        s.from.first.$2, null),
                ]),
              ),
              const SizedBox(width: 12),
              Expanded(
                flex: 3,
                child: _card(t, 'where', l10n.portfolioWhere, [
                  for (final (place, n) in s.where)
                    _bar(t, _country(place), n, s.where.first.$2, null),
                ]),
              ),
            ],
          ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  Widget _legend(LumitTheme t) => Row(
        children: [
          Container(width: 14, height: 1.5, color: t.textPrimary),
          const SizedBox(width: 6),
          Text(l10n.portfolioViews, style: t.small),
          const SizedBox(width: 14),
          Container(width: 8, height: 8, color: t.m.inkAt(0.28)),
          const SizedBox(width: 6),
          Text(l10n.portfolioPlays, style: t.small),
        ],
      );

  Widget _card(LumitTheme t, String id, String title, List<Widget> rows,
          {bool quarters = false}) =>
      Container(
        key: ValueKey<String>('portfolio-list-$id'),
        padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
        decoration: BoxDecoration(
          color: t.m.wash,
          borderRadius: BorderRadius.circular(t.m.rMd),
        ),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                Expanded(
                    child: Text(title,
                        style: t.small.copyWith(color: t.textSecondary))),
                if (quarters && rows.isNotEmpty) ...[
                  for (final (i, q) in const [0.25, 0.5, 0.75, 1.0].indexed) ...[
                    if (i > 0) const SizedBox(width: 3),
                    SizedBox(
                      width: 22,
                      child: Text(NumberFormat.percentPattern().format(q),
                          textAlign: TextAlign.center,
                          style:
                              t.mono.copyWith(fontSize: 8, color: t.textMuted)),
                    ),
                  ],
                  const SizedBox(width: 18 + 36),
                ],
              ],
            ),
            const SizedBox(height: 8),
            if (rows.isEmpty)
              Text('–', style: t.small.copyWith(color: t.textMuted))
            else
              ...rows,
          ],
        ),
      );

  Widget _bar(LumitTheme t, String name, int n, int most, PortfolioPiece? piece,
      {bool light = false}) {
    final share = most <= 0 ? 0.0 : n / most;
    return Padding(
      padding: const EdgeInsets.only(bottom: 4),
      child: SizedBox(
        height: 23,
        child: Stack(
          alignment: AlignmentDirectional.centerStart,
          children: [
            FractionallySizedBox(
              widthFactor: 0.72 * share + 0.04,
              child: Container(
                decoration: BoxDecoration(
                  color: t.m.fill,
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                ),
              ),
            ),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8),
              child: Row(
                children: [
                  if (piece != null) ...[
                    ClipRRect(
                      borderRadius: BorderRadius.circular(2),
                      child: SizedBox(
                        width: 28,
                        height: 16,
                        child: PortfolioPoster(piece,
                            PortfolioInk.of(light: light, accent: 0)),
                      ),
                    ),
                    const SizedBox(width: 8),
                  ],
                  Expanded(
                    child: Text(name,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: t.bodyPrimary),
                  ),
                  if (piece != null) ...[
                    _watch(t, piece),
                    const SizedBox(width: 10),
                  ],
                  SizedBox(
                    width: piece == null ? null : 36,
                    child: Text(portfolioCount(n),
                        textAlign: TextAlign.end,
                        style:
                            t.mono.copyWith(fontSize: 10, color: t.textMuted)),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _watch(LumitTheme t, PortfolioPiece piece) {
    final plays = math.max(1, piece.plays);
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        for (final (i, n) in piece.watch.indexed) ...[
          if (i > 0) const SizedBox(width: 3),
          Container(
            width: 22,
            height: 3,
            decoration: BoxDecoration(
              color: t.m.inkAt(0.15 + 0.7 * (n / plays).clamp(0, 1)),
              borderRadius: BorderRadius.circular(1),
            ),
          ),
        ],
      ],
    );
  }
}

class _Chart extends CustomPainter {
  final List<(String, int, int)> days;
  final Color line, bar, grid, tip, tipInk;
  final TextStyle label, tipStyle;
  final int? day;
  final List<String> Function((String, int, int)) words;

  const _Chart({
    required this.days,
    required this.line,
    required this.bar,
    required this.grid,
    required this.label,
    required this.day,
    required this.tip,
    required this.tipInk,
    required this.tipStyle,
    required this.words,
  });

  void _text(Canvas canvas, String s, Offset at, TextStyle style,
      {bool right = false, bool centre = false}) {
    final p = TextPainter(
        text: TextSpan(text: s, style: style),
        textDirection: TextDirection.ltr)
      ..layout();
    final dx = right ? -p.width : (centre ? -p.width / 2 : 0.0);
    p.paint(canvas, at + Offset(dx, -p.height / 2));
    p.dispose();
  }

  @override
  void paint(Canvas canvas, Size size) {
    const left = 28.0, bottom = 16.0, right = 6.0;
    final w = size.width - left - right, h = size.height - bottom - 8;
    final most = math.max(
        4, days.fold(0, (m, d) => math.max(m, math.max(d.$2, d.$3))));
    final step = (most / 3).ceil();
    final top = step * 3;
    for (var i = 0; i <= 3; i++) {
      final y = 8 + h - h * i / 3;
      canvas.drawRect(Rect.fromLTWH(left, y, w, 0.6), Paint()..color = grid);
      _text(canvas, '${step * i}', Offset(left - 6, y), label, right: true);
    }
    if (days.isEmpty) return;
    double x(int i) => left + (days.length == 1 ? w / 2 : w * i / (days.length - 1));
    double y(int v) => 8 + h - h * v / top;
    final barW = math.max(2.0, w / days.length * 0.32);
    for (final (i, d) in days.indexed) {
      if (d.$3 > 0) {
        canvas.drawRect(
            Rect.fromLTRB(x(i) - barW / 2, y(d.$3), x(i) + barW / 2, 8 + h),
            Paint()..color = bar);
      }
    }
    final path = Path();
    for (final (i, d) in days.indexed) {
      i == 0 ? path.moveTo(x(i), y(d.$2)) : path.lineTo(x(i), y(d.$2));
    }
    canvas.drawPath(
        path,
        Paint()
          ..color = line
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5
          ..strokeJoin = StrokeJoin.round);
    final marks = days.length <= 7 ? days.length : 5;
    for (var k = 0; k < marks; k++) {
      final i = marks == 1 ? 0 : (k * (days.length - 1) / (marks - 1)).round();
      _text(canvas, portfolioDayLabel(days[i].$1), Offset(x(i), size.height - 6),
          label,
          centre: k > 0 && k < marks - 1, right: k == marks - 1 && marks > 1);
    }
    final at = day;
    if (at == null || at >= days.length) return;
    final d = days[at];
    canvas.drawRect(Rect.fromLTWH(x(at), 8, 0.8, h), Paint()..color = line);
    canvas.drawCircle(Offset(x(at), y(d.$2)), 3.5, Paint()..color = line);
    final lines = words(d);
    const pad = 8.0, lh = 15.0;
    final boxW = 80.0, boxH = pad * 2 + lh * lines.length;
    var bx = x(at) + 10;
    if (bx + boxW > size.width) bx = x(at) - 10 - boxW;
    final rect = Rect.fromLTWH(bx, 8, boxW, boxH);
    canvas.drawRRect(RRect.fromRectAndRadius(rect, const Radius.circular(4)),
        Paint()..color = tip);
    for (final (i, s) in lines.indexed) {
      _text(canvas, s, Offset(bx + pad, 8 + pad + lh * i + lh / 2), tipStyle);
    }
  }

  @override
  bool shouldRepaint(_Chart old) =>
      old.days != days || old.day != day || old.line != line;
}
