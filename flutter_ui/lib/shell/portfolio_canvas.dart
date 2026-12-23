import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'portfolio_page_view.dart';

class PortfolioCanvas extends StatefulWidget {
  final PortfolioPage? page;
  final List<PortfolioItem> items;
  final String name;
  final bool phone, light, editable, failed;
  final int? chosen;
  final String? editing;
  final PortfolioPageHooks hooks;
  final ScrollController scroll;
  final Map<int, GlobalKey> keys;
  final Map<int, List<int>> rows;
  final VoidCallback onRetry;

  const PortfolioCanvas({
    super.key,
    required this.page,
    required this.items,
    required this.name,
    required this.phone,
    required this.light,
    required this.editable,
    required this.failed,
    required this.chosen,
    required this.editing,
    required this.hooks,
    required this.scroll,
    required this.keys,
    required this.rows,
    required this.onRetry,
  });

  @override
  State<PortfolioCanvas> createState() => _PortfolioCanvasState();
}

class _PortfolioCanvasState extends State<PortfolioCanvas> {
  Timer? _edge;

  @override
  void initState() {
    super.initState();
    portfolioCarried.addListener(_carried);
  }

  @override
  void didUpdateWidget(PortfolioCanvas old) {
    super.didUpdateWidget(old);
    final chosen = widget.chosen;
    if (chosen != null && chosen != old.chosen) {
      WidgetsBinding.instance.addPostFrameCallback((_) => _reveal(chosen));
    }
  }

  @override
  void dispose() {
    portfolioCarried.removeListener(_carried);
    _edge?.cancel();
    super.dispose();
  }

  void _reveal(int at) {
    final target = widget.keys[at]?.currentContext;
    if (!mounted || target == null) return;
    final spec = ThemeScope.of(context).motion.scroll;
    final box = target.findRenderObject();
    final view = context.findRenderObject();
    if (box is RenderBox && view is RenderBox && box.hasSize) {
      final top = box.localToGlobal(Offset.zero).dy -
          view.localToGlobal(Offset.zero).dy;
      final bottom = top +
          box.localToGlobal(box.size.bottomLeft(Offset.zero)).dy -
          box.localToGlobal(Offset.zero).dy;
      if (top >= 0 && bottom <= view.size.height) return;
    }
    unawaited(Scrollable.ensureVisible(target,
        alignment: 0.2, duration: spec.duration, curve: spec.curve));
  }

  void _carried() {
    if (portfolioCarried.value == null) {
      _edge?.cancel();
      _edge = null;
    } else {
      _edge ??=
          Timer.periodic(const Duration(milliseconds: 16), (_) => _scroll());
    }
  }

  void _scroll() {
    final at = portfolioCarried.value;
    final box = context.findRenderObject();
    if (at == null || box is! RenderBox || !widget.scroll.hasClients) return;
    final local = box.globalToLocal(at);
    if (local.dx < 0 || local.dx > box.size.width) return;
    const edge = 56.0;
    final h = box.size.height;
    final step = local.dy < edge
        ? -(edge - local.dy) / 3
        : local.dy > h - edge
            ? (local.dy - h + edge) / 3
            : 0.0;
    if (step == 0) return;
    final p = widget.scroll.position;
    p.jumpTo((p.pixels + step).clamp(p.minScrollExtent, p.maxScrollExtent));
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final m = t.m;
    final inset = m.timeline.trayInset;
    final radius = m.timeline.trayRadius;
    return Padding(
      padding: EdgeInsets.all(inset),
      child: Container(
        key: const ValueKey('portfolio-tray'),
        decoration: m.trayBox(context, radius: radius),
        foregroundDecoration: m.trayEdge(radius: radius),
        clipBehavior: Clip.antiAlias,
        child: LayoutBuilder(builder: (context, box) {
          final page = widget.page;
          if (page == null) {
            return widget.failed ? _failed(t) : _loading(t, box.maxWidth);
          }
          final room = box.maxWidth - 24;
          final width = widget.phone ? 390.0 : math.max(1280.0, room);
          final scale = widget.phone ? math.min(1.0, room / 390) : room / width;
          final look = '${page.layout}${page.ground}${page.type}'
              '${page.accent}${page.captions}${widget.phone}${widget.light}';
          final drawn = PortfolioPageView(
            key: ValueKey<String>(look),
            page: page,
            items: widget.items,
            name: widget.name,
            width: width,
            light: widget.light,
            editable: widget.editable,
            chosen: widget.chosen,
            editing: widget.editing,
            hooks: widget.hooks,
            keys: widget.keys,
            rows: widget.rows,
          );
          return GestureDetector(
            behavior: HitTestBehavior.translucent,
            onTap: () => widget.hooks.choose(null),
            child: SingleChildScrollView(
              key: const ValueKey('portfolio-canvas'),
              controller: widget.scroll,
              padding: EdgeInsets.symmetric(
                  vertical: widget.phone ? 24 : 12,
                  horizontal: (box.maxWidth - width * scale) / 2),
              child: Container(
                width: width * scale,
                decoration: BoxDecoration(
                  borderRadius:
                      BorderRadius.circular(widget.phone ? 28 * scale : 2),
                  border: widget.phone
                      ? Border.all(color: t.hairlineStrong)
                      : null,
                ),
                clipBehavior: Clip.antiAlias,
                child: FittedBox(
                  fit: BoxFit.fitWidth,
                  alignment: Alignment.topLeft,
                  child: SizedBox(
                    width: width,
                    child: Entrance.fade(
                        key: ValueKey<String>(look),
                        spec: scope.motion.swap,
                        child: drawn),
                  ),
                ),
              ),
            ),
          );
        }),
      ),
    );
  }

  Widget _loading(LumitTheme t, double width) {
    final bar = t.m.inkAt(0.09);
    Widget block(double w, double h) => Container(
          width: w,
          height: h,
          decoration: BoxDecoration(
              color: bar, borderRadius: BorderRadius.circular(t.m.rMd)),
        );
    return Shimmer(
      key: const ValueKey('portfolio-loading'),
      base: bar,
      highlight: t.m.inkAt(0.16),
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Container(
              width: 40,
              height: 40,
              decoration: BoxDecoration(color: bar, shape: BoxShape.circle),
            ),
            const SizedBox(height: 16),
            block(width * 0.36, 28),
            const SizedBox(height: 24),
            block(width - 48, 160),
          ],
        ),
      ),
    );
  }

  Widget _failed(LumitTheme t) => Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(l10n.portfolioCouldNotLoad,
                key: const ValueKey('portfolio-failed'), style: t.body),
            const SizedBox(height: 12),
            HouseButton(
              key: const ValueKey('portfolio-retry'),
              onPressed: widget.onRetry,
              child: Text(l10n.backupTryAgain),
            ),
          ],
        ),
      );
}

Widget portfolioShelfLoading(LumitTheme t) {
  final bar = t.m.inkAt(0.09);
  return Shimmer(
    base: bar,
    highlight: t.m.inkAt(0.16),
    child: Padding(
      padding: const EdgeInsets.fromLTRB(12, 44, 12, 12),
      child: Column(
        children: [
          for (var i = 0; i < 3; i++)
            Padding(
              padding: const EdgeInsets.only(bottom: 18),
              child: Row(
                children: [
                  Container(width: 64, height: 36, color: bar),
                  const SizedBox(width: 10),
                  Expanded(child: Container(height: 10, color: bar)),
                ],
              ),
            ),
        ],
      ),
    ),
  );
}
