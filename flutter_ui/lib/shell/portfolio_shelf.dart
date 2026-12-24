import '../state/os_keys.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/portfolio.dart';
import '../state/reviews.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'portfolio_page_tiles.dart';
import 'portfolio_page_view.dart';
import 'review_link_parts.dart';

const double portfolioShelfWidth = 240;

String portfolioReviewLength(Review link) {
  final v = link.versions.last;
  if (v.fpsNum <= 0) return '';
  final seconds = (v.frames * v.fpsDen / v.fpsNum).round();
  return '${seconds ~/ 60}:${(seconds % 60).toString().padLeft(2, '0')}';
}

class PortfolioShelf extends StatefulWidget {
  final List<Review> links;
  final PortfolioState portfolio;
  final bool editable, unticksOnly;
  final String? at;
  final FocusNode focus;
  final ValueChanged<String?> onAt;
  final void Function(Review link, bool on) onTick;
  final ValueChanged<String> onGoTo;
  final VoidCallback onHeading, onSend, onPage;
  final void Function(Review link, Offset where) onMenu;

  const PortfolioShelf({
    super.key,
    required this.links,
    required this.portfolio,
    required this.editable,
    required this.unticksOnly,
    required this.at,
    required this.focus,
    required this.onAt,
    required this.onTick,
    required this.onGoTo,
    required this.onHeading,
    required this.onSend,
    required this.onPage,
    required this.onMenu,
  });

  @override
  State<PortfolioShelf> createState() => PortfolioShelfState();
}

class PortfolioShelfState extends State<PortfolioShelf> {
  final _scroll = ScrollController();
  final _find = TextEditingController();
  final _findFocus = FocusNode();
  bool _finding = false;
  String? _asking;
  VoidCallback? _yes;

  @override
  void dispose() {
    _scroll.dispose();
    _find.dispose();
    _findFocus.dispose();
    super.dispose();
  }

  List<Review> get _shown {
    final words = _find.text.trim().toLowerCase();
    final all = [...widget.links]..sort((a, b) =>
        b.versions.last.created.compareTo(a.versions.last.created));
    return words.isEmpty
        ? all
        : [
            for (final l in all)
              if (l.title.toLowerCase().contains(words)) l
          ];
  }

  bool get _full =>
      widget.portfolio.pieces.length >= widget.portfolio.limits.items;

  void find() {
    if (widget.links.length <= 12) return;
    setState(() => _finding = true);
    _findFocus.requestFocus();
  }

  void tick(Review link) => widget.onTick(link, !widget.portfolio.has(link.id));

  void ask(Review link, VoidCallback yes) {
    if (_asking == link.id) return;
    setState(() {
      _asking = link.id;
      _yes = yes;
    });
    widget.onAt(link.id);
    final i = _shown.indexWhere((l) => l.id == link.id);
    if (i >= 0 && _scroll.hasClients) {
      final p = _scroll.position;
      final row = i * reviewLinkRowHeight;
      if (row < p.pixels || row + reviewLinkRowHeight > p.pixels + p.viewportDimension) {
        _scroll.jumpTo(row.clamp(0.0, p.maxScrollExtent));
      }
    }
  }

  void _answer(bool yes) {
    final go = _yes;
    setState(() {
      _asking = null;
      _yes = null;
    });
    if (yes) go?.call();
  }

  bool cancelAsk() {
    if (_asking == null) return false;
    _answer(false);
    return true;
  }

  bool _canTick(Review link) {
    final on = widget.portfolio.has(link.id);
    return widget.editable ? (on || !_full) : (widget.unticksOnly && on);
  }

  KeyEventResult key(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final shown = _shown;
    if (shown.isEmpty) return KeyEventResult.ignored;
    final k = event.logicalKey;
    if (_findFocus.hasFocus &&
        k != LogicalKeyboardKey.arrowDown &&
        k != LogicalKeyboardKey.arrowUp) {
      return KeyEventResult.ignored;
    }
    final keys = HardwareKeyboard.instance;
    var at = shown.indexWhere((l) => l.id == widget.at);
    void go(int n) {
      final i = n.clamp(0, shown.length - 1);
      widget.onAt(shown[i].id);
      final row = i * reviewLinkRowHeight;
      if (_scroll.hasClients) {
        final p = _scroll.position;
        if (row < p.pixels) {
          _scroll.jumpTo(row);
        } else if (row + reviewLinkRowHeight > p.pixels + p.viewportDimension) {
          _scroll.jumpTo((row + reviewLinkRowHeight - p.viewportDimension)
              .clamp(0.0, p.maxScrollExtent));
        }
      }
    }

    if (ctrlHeld() && k == LogicalKeyboardKey.keyF) {
      find();
      return KeyEventResult.handled;
    }
    if (ctrlHeld() || keys.isAltPressed) {
      return KeyEventResult.ignored;
    }
    switch (k) {
      case LogicalKeyboardKey.arrowDown:
        go(at < 0 ? 0 : at + 1);
      case LogicalKeyboardKey.arrowUp:
        go(at < 0 ? 0 : at - 1);
      case LogicalKeyboardKey.home:
        go(0);
      case LogicalKeyboardKey.end:
        go(shown.length - 1);
      case LogicalKeyboardKey.space:
        if (at >= 0 && _canTick(shown[at])) tick(shown[at]);
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.arrowRight:
        if (at >= 0 && widget.portfolio.has(shown[at].id)) {
          widget.onGoTo(shown[at].id);
        } else {
          widget.onPage();
        }
      case LogicalKeyboardKey.keyH:
        if (widget.editable) widget.onHeading();
      case LogicalKeyboardKey.f10 || LogicalKeyboardKey.contextMenu
          when keys.isShiftPressed || k == LogicalKeyboardKey.contextMenu:
        if (at >= 0) {
          final box = context.findRenderObject() as RenderBox?;
          widget.onMenu(
              shown[at],
              box?.localToGlobal(
                      Offset(40, 52 + at * reviewLinkRowHeight - (_scroll.hasClients ? _scroll.offset : 0))) ??
                  Offset.zero);
        }
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final p = widget.portfolio;
    final shown = _shown;
    final headings = p.items.whereType<PortfolioHeading>().length;
    final canHeading = widget.editable && headings < p.limits.headings;
    final heading = Row(
      children: [
        glyph.LumitIcon(LumitIcons.addEffect,
            size: 12, colour: canHeading ? t.textSecondary : t.textDisabled),
        const SizedBox(width: 8),
        Expanded(
          child: Text(l10n.portfolioHeading,
              style: canHeading
                  ? t.bodyPrimary
                  : t.body.copyWith(color: t.textDisabled)),
        ),
        glyph.LumitIcon(LumitIcons.grip, size: 12, colour: t.textMuted),
      ],
    );
    return Focus(
      focusNode: widget.focus,
      onKeyEvent: key,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          SizedBox(
            height: 34,
            child: HoverFill(
              child: GestureDetector(
                key: const ValueKey('portfolio-add-heading'),
                behavior: HitTestBehavior.opaque,
                onTap: canHeading ? widget.onHeading : null,
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 14),
                  child: canHeading
                      ? LiftDraggable<PortfolioCarry>(
                          data: (from: null, review: null, aspect: 4),
                          onDragUpdate: (d) =>
                              portfolioCarried.value = d.globalPosition,
                          onDragEnd: () => portfolioCarried.value = null,
                          feedback: _chip(t, l10n.portfolioHeading),
                          child: heading)
                      : heading,
                ),
              ),
            ),
          ),
          Container(height: 1, color: t.hairline),
          if (_finding)
            Padding(
              padding: const EdgeInsets.fromLTRB(10, 8, 10, 4),
              child: SizedBox(
                height: dialogControlHeight,
                child: HouseTextField(
                  key: const ValueKey('portfolio-find'),
                  controller: _find,
                  focusNode: _findFocus,
                  width: double.infinity,
                  hint: l10n.portfolioFind,
                  leading: glyph.LumitIcon(LumitIcons.search,
                      size: 11, colour: t.textMuted),
                  onCancelled: () {
                    _find.clear();
                    setState(() => _finding = false);
                    widget.focus.requestFocus();
                  },
                  onSubmitted: (_) => widget.focus.requestFocus(),
                ),
              ),
            ),
          Expanded(
            child: widget.links.isEmpty
                ? Center(
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Text(l10n.portfolioNoPreviews,
                            key: const ValueKey('portfolio-no-previews'),
                            style: t.body.copyWith(color: t.textSecondary)),
                        const SizedBox(height: 12),
                        HouseButton(
                          key: const ValueKey('portfolio-send-preview'),
                          onPressed: widget.onSend,
                          child: Text(l10n.portfolioSendPreview),
                        ),
                      ],
                    ),
                  )
                : ListenableBuilder(
                    listenable: _find,
                    builder: (context, _) => ReviewScroll(
                      controller: _scroll,
                      ground: t.surface1,
                      child: Padding(
                        padding: const EdgeInsets.only(top: 4),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            for (final link in shown)
                              SizedBox(
                                  height: reviewLinkRowHeight,
                                  child: _row(t, link)),
                          ],
                        ),
                      ),
                    ),
                  ),
          ),
        ],
      ),
    );
  }

  Widget _chip(LumitTheme t, String words) => Container(
        padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
        decoration: t.m.overlayBox(context),
        child: Text(words, style: t.bodyPrimary),
      );

  Widget _row(LumitTheme t, Review link) {
    final p = widget.portfolio;
    final on = p.has(link.id);
    final piece = p.pieces.where((x) => x.review == link.id).firstOrNull;
    final gone = piece?.removed != null;
    if (_asking == link.id) return _ask(t, link);
    final canTick = _canTick(link);
    final created = link.versions.last.created;
    final facts = Row(
      children: [
        if (gone)
          HouseBadge(label: l10n.portfolioTakenDown, hue: t.error)
        else ...[
          Text(portfolioReviewLength(link),
              style: t.small.copyWith(color: t.textSecondary)),
          const SizedBox(width: 8),
          Expanded(
            child: Text(reviewWhen(created),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.small.copyWith(color: t.textSecondary)),
          ),
        ],
      ],
    );
    final row = Opacity(
      opacity: gone ? 0.6 : 1,
      child: ReviewLinkRow(
        key: ValueKey<String>('portfolio-row-${link.id}'),
        link: link,
        chosen: widget.at == link.id,
        unseen: false,
        moved: false,
        facts: facts,
        onPick: () {
          widget.focus.requestFocus();
          widget.onAt(link.id);
          if (on) widget.onGoTo(link.id);
        },
        onMenu: (o) => widget.onMenu(link, o),
        trailing: HouseCheckbox(
          key: ValueKey<String>('portfolio-tick-${link.id}'),
          value: on,
          onChanged: canTick ? (_) => tick(link) : null,
        ),
      ),
    );
    if (!widget.editable || on) return row;
    final newest = link.versions.last;
    return LiftDraggable<PortfolioCarry>(
      data: (
        from: null,
        review: link.id,
        aspect: newest.height > 0 ? newest.width / newest.height : 16 / 9
      ),
      onDragUpdate: (d) => portfolioCarried.value = d.globalPosition,
      onDragEnd: () => portfolioCarried.value = null,
      feedback: ClipRRect(
        borderRadius: BorderRadius.circular(t.m.rMd),
        child: SizedBox(
            width: 160, height: 90, child: ReviewPoster(link, newest)),
      ),
      child: row,
    );
  }

  Widget _ask(LumitTheme t, Review link) => Container(
        key: ValueKey<String>('portfolio-ask-${link.id}'),
        height: reviewLinkRowHeight,
        padding: const EdgeInsets.symmetric(horizontal: 12),
        color: t.m.fill,
        child: Row(
          children: [
            ClipRRect(
              borderRadius: BorderRadius.circular(t.tokens.rSm),
              child: SizedBox(
                  width: 64,
                  height: 36,
                  child: ReviewPoster(link, link.versions.last)),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                      link.password
                          ? l10n.portfolioHasPassword
                          : l10n.portfolioHasEnd,
                      style: t.bodyPrimary),
                  const SizedBox(height: 4),
                  Row(
                    children: [
                      HouseButton(
                        key: ValueKey<String>('portfolio-ask-yes-${link.id}'),
                        small: true,
                        onPressed: () => _answer(true),
                        child: Text(l10n.portfolioShowAnyway, style: t.small),
                      ),
                      const SizedBox(width: 6),
                      HouseButton(
                        key: ValueKey<String>('portfolio-ask-no-${link.id}'),
                        small: true,
                        frameless: true,
                        onPressed: () => _answer(false),
                        child: Text(l10n.cancel, style: t.small),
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
