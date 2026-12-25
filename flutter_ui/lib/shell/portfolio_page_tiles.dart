import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../theme/motion.dart';
import '../theme/portfolio_ink.dart';
import '../widgets/controls.dart';

typedef PortfolioCarry = ({int? from, String? review, double aspect});

const double portfolioCard = 14;

String portfolioLength(PortfolioPiece piece) {
  final v = piece.shown;
  if (v == null || v.fpsNum <= 0) return '';
  final seconds = (v.frames * v.fpsDen / v.fpsNum).round();
  return '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
}

String portfolioFacts(PortfolioPiece piece) {
  final v = piece.shown;
  if (v == null) return '';
  final fps = v.fpsDen <= 0 ? 0 : (v.fpsNum / v.fpsDen);
  final rate = fps == fps.roundToDouble()
      ? fps.round().toString()
      : fps.toStringAsFixed(2);
  return '${v.width} × ${v.height}   $rate fps   ${portfolioLength(piece)}';
}

TextStyle portfolioSans(double size, Color colour, {double height = 1.5}) =>
    TextStyle(
        fontFamily: 'Hanken Grotesk',
        fontSize: size,
        height: height,
        color: colour,
        decoration: TextDecoration.none,
        fontWeight: FontWeight.w400);

TextStyle portfolioMono(double size, Color colour) => TextStyle(
    fontFamily: 'Paper Mono',
    fontSize: size,
    height: 1,
    color: colour,
    decoration: TextDecoration.none,
    fontFeatures: const [FontFeature.tabularFigures()]);

String portfolioDisplay(PortfolioType type) => switch (type) {
      PortfolioType.serif => 'Instrument Serif',
      PortfolioType.mono => 'Paper Mono',
      PortfolioType.sans => 'Hanken Grotesk',
    };

TextStyle portfolioHeadStyle(
        PortfolioType type, double size, Color colour, {double height = 1.1}) =>
    TextStyle(
        fontFamily: portfolioDisplay(type),
        fontSize: size,
        height: height,
        color: colour,
        decoration: TextDecoration.none,
        letterSpacing: size *
            switch (type) {
              PortfolioType.serif => -0.01,
              PortfolioType.mono => -0.04,
              PortfolioType.sans => -0.03,
            },
        fontWeight: FontWeight.w400);

class PortfolioSlot extends StatelessWidget {
  final PortfolioInk ink;
  final double radius;
  final Widget? child;
  const PortfolioSlot(
      {super.key, required this.ink, this.radius = portfolioCard, this.child});

  @override
  Widget build(BuildContext context) => CustomPaint(
        foregroundPainter: _Dashes(ink.fg.withValues(alpha: 0.34), radius),
        child: Container(
          decoration: BoxDecoration(
            color: ink.fg.withValues(alpha: 0.03),
            borderRadius: BorderRadius.circular(radius),
          ),
          alignment: Alignment.center,
          child: child,
        ),
      );
}

class _Dashes extends CustomPainter {
  final Color colour;
  final double radius;
  const _Dashes(this.colour, this.radius);

  @override
  void paint(Canvas canvas, Size size) {
    final path = Path()
      ..addRRect(RRect.fromRectAndRadius(
          (Offset.zero & size).deflate(0.75), Radius.circular(radius)));
    final paint = Paint()
      ..color = colour
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.5;
    for (final metric in path.computeMetrics()) {
      for (var d = 0.0; d < metric.length; d += 9) {
        canvas.drawPath(metric.extractPath(d, d + 5), paint);
      }
    }
  }

  @override
  bool shouldRepaint(_Dashes old) => old.colour != colour;
}

class PortfolioPoster extends StatelessWidget {
  final PortfolioPiece piece;
  final PortfolioInk ink;
  const PortfolioPoster(this.piece, this.ink, {super.key});

  @override
  Widget build(BuildContext context) {
    final url = piece.poster;
    final empty = ColoredBox(color: ink.ink3);
    if (url == null) return empty;
    return Image.network(
      url,
      fit: BoxFit.cover,
      gaplessPlayback: true,
      errorBuilder: (_, __, ___) => empty,
      frameBuilder: (_, child, frame, __) => frame == null ? empty : child,
    );
  }
}

class PortfolioTile extends StatefulWidget {
  final int index;
  final PortfolioPiece piece;
  final PortfolioInk ink;
  final double width, height;
  final bool captions, chosen, editable, dimmed;
  final double titleSize;
  final Widget? title, ring;
  final VoidCallback onPress, onOpen, onFeature, onRemove;
  final void Function(PortfolioCarry carry, bool after) onDrop;
  final void Function(bool after)? onHover;
  final bool Function() accepting;
  final ValueChanged<Offset>? onMenu;

  const PortfolioTile({
    super.key,
    required this.index,
    required this.piece,
    required this.ink,
    required this.width,
    required this.height,
    required this.captions,
    required this.chosen,
    required this.editable,
    required this.onPress,
    required this.onOpen,
    required this.onFeature,
    required this.onRemove,
    required this.onDrop,
    required this.accepting,
    this.onHover,
    this.onMenu,
    this.dimmed = false,
    this.titleSize = 15,
    this.title,
    this.ring,
  });

  @override
  State<PortfolioTile> createState() => _PortfolioTileState();
}

class _PortfolioTileState extends State<PortfolioTile> {
  bool _over = false;

  bool _after(Offset global) {
    final box = context.findRenderObject();
    if (box is! RenderBox) return false;
    return (box.globalToLocal(global).dx > box.size.width / 2) !=
        (Directionality.of(context) == TextDirection.rtl);
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final ink = widget.ink;
    final piece = widget.piece;
    final gone = piece.removed != null;
    final lit = _over && widget.editable;
    final media = AnimatedScale(
      scale: lit ? 1.015 : 1,
      duration: scope.motion.hoverIn.duration,
      curve: scope.motion.hoverIn.curve,
      child: Container(
        width: widget.width,
        height: widget.height,
        decoration: BoxDecoration(
          color: ink.ink2,
          borderRadius: BorderRadius.circular(portfolioCard),
          boxShadow: [
            BoxShadow(color: ink.ring, spreadRadius: 1),
            if (lit)
              BoxShadow(
                  color: ink.lift,
                  offset: const Offset(0, 22),
                  blurRadius: 48,
                  spreadRadius: -22),
          ],
        ),
        foregroundDecoration: widget.chosen
            ? BoxDecoration(
                borderRadius: BorderRadius.circular(portfolioCard + 2.5),
                border: Border.all(
                    color: ink.fg.withValues(alpha: 0.75),
                    width: 2.5,
                    strokeAlign: 3),
              )
            : const BoxDecoration(),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(portfolioCard),
          child: Stack(
            fit: StackFit.expand,
            children: [
              Opacity(
                opacity: gone || widget.dimmed ? 0.22 : 1,
                child: PortfolioPoster(piece, ink),
              ),
              Positioned(
                left: 0,
                right: 0,
                top: 0,
                height: 2,
                child: AnimatedFractionallySizedBox(
                  duration: scope.motion.reveal.duration,
                  curve: scope.motion.reveal.curve,
                  alignment: Alignment.centerLeft,
                  widthFactor: lit ? 1 : 0,
                  child: ColoredBox(color: ink.accent),
                ),
              ),
              if (gone)
                Positioned(
                  left: 12,
                  top: 12,
                  child: Transform.scale(
                    scale: 1.6,
                    alignment: Alignment.topLeft,
                    child: HouseBadge(
                        key: ValueKey<String>('portfolio-gone-${widget.index}'),
                        label: l10n.portfolioTakenDown,
                        hue: t.error),
                  ),
                ),
              if (widget.editable)
                Positioned(
                  top: 12,
                  right: 12,
                  child: MotionVisibility(
                    visible: _over,
                    duration: (_over
                            ? scope.motion.hoverIn
                            : scope.motion.hoverOut)
                        .duration,
                    child: IgnorePointer(
                      ignoring: !_over,
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          if (!gone)
                            _chip(
                                'portfolio-feature-${widget.index}',
                                piece.featured
                                    ? LumitIcons.starOn
                                    : LumitIcons.star,
                                piece.featured
                                    ? l10n.portfolioUnfeature
                                    : l10n.portfolioFeature,
                                widget.onFeature),
                          const SizedBox(width: 6),
                          _chip('portfolio-remove-${widget.index}',
                              LumitIcons.close, l10n.portfolioRemove,
                              widget.onRemove),
                        ],
                      ),
                    ),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
    final body = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (widget.ring case final ring?)
          Stack(children: [
            media,
            Positioned.fill(child: IgnorePointer(child: ring)),
          ])
        else
          media,
        if (widget.captions)
          Padding(
            padding: const EdgeInsets.fromLTRB(2, 12, 2, 0),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.center,
              children: [
                Expanded(
                  child: widget.title ??
                      Text(piece.shownTitle,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: portfolioSans(widget.titleSize,
                              gone ? ink.fg3 : ink.fg,
                              height: 1.3)),
                ),
                const SizedBox(width: 12),
                Text(portfolioLength(piece), style: portfolioMono(11, ink.fg4)),
              ],
            ),
          ),
      ],
    );
    return SizedBox(
      width: widget.width,
      child: DragTarget<PortfolioCarry>(
        onWillAcceptWithDetails: (d) => widget.accepting(),
        onMove: (d) => widget.onHover?.call(_after(d.offset)),
        onAcceptWithDetails: (d) => widget.onDrop(d.data, _after(d.offset)),
        builder: (context, _, __) => MouseRegion(
          onEnter: (_) => setState(() => _over = true),
          onExit: (_) => setState(() => _over = false),
          child: GestureDetector(
            key: ValueKey<String>('portfolio-tile-${widget.index}'),
            behavior: HitTestBehavior.opaque,
            onTap: widget.onPress,
            onDoubleTap: widget.onOpen,
            onSecondaryTapUp: widget.onMenu == null
                ? null
                : (d) => widget.onMenu!(d.globalPosition),
            child: body,
          ),
        ),
      ),
    );
  }

  Widget _chip(String key, String mark, String tip, VoidCallback onTap) =>
      LumitTooltip(
        message: tip,
        child: GestureDetector(
          key: ValueKey<String>(key),
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: Container(
            width: 34,
            height: 34,
            decoration: BoxDecoration(
              color: PortfolioInk.glass,
              shape: BoxShape.circle,
              border: Border.all(
                  color: PortfolioInk.glassInk.withValues(alpha: 0.12)),
            ),
            alignment: Alignment.center,
            child: AnimatedSwitcher(
              transitionBuilder: glyphSwap,
              reverseDuration: Duration.zero,
              duration: ThemeScope.of(context).motion.glyph.duration,
              child: glyph.LumitIcon(mark,
                  key: ValueKey<String>(mark),
                  size: 18,
                  colour: PortfolioInk.glassInk,
                  semanticLabel: tip),
            ),
          ),
        ),
      );
}

typedef PortfolioPlaced = ({int index, double aspect, bool phantom});

List<List<(PortfolioPlaced, double, double)>> portfolioRows(
    List<PortfolioPlaced> tiles, double width, double height, double gap) {
  final rows = <List<PortfolioPlaced>>[];
  var row = <PortfolioPlaced>[];
  var used = 0.0;
  for (final tile in tiles) {
    final basis = tile.aspect * height;
    if (row.isNotEmpty && used + gap + basis > width) {
      rows.add(row);
      row = [];
      used = 0;
    }
    used += (row.isEmpty ? 0 : gap) + basis;
    row.add(tile);
  }
  if (row.isNotEmpty) rows.add(row);
  return [
    for (final (n, r) in rows.indexed)
      () {
        final natural = r.fold(0.0, (s, x) => s + x.aspect * height);
        final room = width - gap * (r.length - 1);
        final last = n == rows.length - 1;
        var k = room / math.max(1, natural);
        if (last && natural / math.max(1, room) < 0.8) k = 1;
        k = math.min(k, room / math.max(1, natural));
        return [
          for (final x in r) (x, x.aspect * height * k, height * k),
        ];
      }(),
  ];
}

class PortfolioRule extends StatelessWidget {
  final PortfolioInk ink;
  final Widget title;
  final int count;
  const PortfolioRule(
      {super.key, required this.ink, required this.title, required this.count});

  @override
  Widget build(BuildContext context) => CustomPaint(
        painter: _RulePainter(ink),
        child: Padding(
          padding: const EdgeInsets.only(top: 18, bottom: 22),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.end,
            children: [
              Expanded(child: title),
              Text(count.toString().padLeft(2, '0'),
                  style: portfolioMono(11, ink.fg4)),
            ],
          ),
        ),
      );
}

class _RulePainter extends CustomPainter {
  final PortfolioInk ink;
  const _RulePainter(this.ink);

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Rect.fromLTWH(0, 0, size.width, 1), Paint()..color = ink.line);
    final fade = size.width * 0.7;
    for (var x = 0.0; x < fade; x += 60) {
      canvas.drawRect(
          Rect.fromLTWH(x, 0, 1, 5),
          Paint()
            ..color =
                ink.line2.withValues(alpha: ink.line2.a * (1 - x / fade)));
    }
    final marker = Path()
      ..moveTo(-5, -1)
      ..lineTo(5, -1)
      ..lineTo(0, 6)
      ..close();
    canvas.drawPath(marker, Paint()..color = ink.accent);
  }

  @override
  bool shouldRepaint(_RulePainter old) => old.ink != ink;
}

class PortfolioPill extends StatelessWidget {
  final PortfolioInk ink;
  final String label;
  final bool dot, ghost, solid;
  final double height, size;
  final Key? pressKey;
  final VoidCallback? onTap;

  const PortfolioPill({
    super.key,
    required this.ink,
    required this.label,
    this.dot = false,
    this.ghost = false,
    this.solid = false,
    this.height = 28,
    this.size = 13,
    this.pressKey,
    this.onTap,
  });

  @override
  Widget build(BuildContext context) {
    final pill = Container(
      height: height,
      padding: EdgeInsets.symmetric(horizontal: height > 30 ? 16 : 12),
      decoration: BoxDecoration(
        color: solid ? ink.fg : (ghost ? null : ink.ink2),
        borderRadius: BorderRadius.circular(999),
        border: ghost
            ? null
            : Border.all(color: solid ? ink.fg : ink.line),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (dot) ...[
            Container(
              width: 7,
              height: 7,
              decoration: BoxDecoration(
                color: ghost ? ink.fg4 : ink.accent,
                shape: BoxShape.circle,
              ),
            ),
            const SizedBox(width: 8),
          ],
          Text(label,
              style: portfolioSans(size,
                  solid ? ink.onSolid : (ghost ? ink.fg4 : ink.fg2),
                  height: 1)),
        ],
      ),
    );
    final shown = ghost
        ? CustomPaint(
            foregroundPainter: _Dashes(ink.fg4, height / 2), child: pill)
        : pill;
    if (onTap == null) return shown;
    return HoverMark(
        onPressed: onTap,
        ringRadius: height / 2,
        builder: (_, __) => GestureDetector(
            key: pressKey,
            behavior: HitTestBehavior.opaque,
            onTap: onTap,
            child: shown));
  }
}

class PortfolioGlide extends StatefulWidget {
  final GlobalKey ground;
  final bool rises, carrying;
  final Widget child;

  const PortfolioGlide({
    super.key,
    required this.ground,
    required this.rises,
    required this.carrying,
    required this.child,
  });

  @override
  State<PortfolioGlide> createState() => _PortfolioGlideState();
}

class _PortfolioGlideState extends State<PortfolioGlide>
    with SingleTickerProviderStateMixin {
  late final AnimationController _run = AnimationController(vsync: this);
  MotionSpec _spec = MotionSpec.still;

  void _go() {
    if (!mounted) return;
    _run
      ..duration = _spec.duration
      ..forward(from: 0);
  }

  @override
  void dispose() {
    _run.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    _spec = widget.carrying ? motion.makeWay : motion.makeRoom;
    return _Glide(
      state: this,
      child: Entrance(
        spec: widget.rises ? motion.reveal : MotionSpec.still,
        rise: motion.revealRise,
        child: widget.child,
      ),
    );
  }
}

class _Glide extends SingleChildRenderObjectWidget {
  final _PortfolioGlideState state;

  const _Glide({required this.state, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderGlide(state);

  @override
  void updateRenderObject(BuildContext context, _RenderGlide renderObject) =>
      renderObject.state = state;
}

class _RenderGlide extends RenderProxyBox {
  _PortfolioGlideState state;
  Offset? _at;
  double? _width;
  Offset _from = Offset.zero;
  Offset _shift = Offset.zero;
  bool _waiting = false;

  _RenderGlide(this.state);

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    state._run.addListener(markNeedsPaint);
  }

  @override
  void detach() {
    state._run.removeListener(markNeedsPaint);
    super.detach();
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    final ground = state.widget.ground.currentContext?.findRenderObject();
    if (ground is RenderBox && ground.attached && ground.hasSize) {
      final at = localToGlobal(Offset.zero, ancestor: ground);
      final width = ground.size.width;
      final was = _at;
      if (was != null &&
          (was - at).distance > 0.5 &&
          width == _width &&
          !state._spec.isStill) {
        _from = was + _shift - at;
        _waiting = true;
        SchedulerBinding.instance.addPostFrameCallback((_) {
          _waiting = false;
          state._go();
        });
      } else if (width != _width) {
        _from = Offset.zero;
      }
      _at = at;
      _width = width;
    }
    final run = state._run;
    _shift = _waiting
        ? _from
        : run.isAnimating
            ? _from * (1 - state._spec.curve.transform(run.value))
            : Offset.zero;
    super.paint(context, offset + _shift);
  }
}
