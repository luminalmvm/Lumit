import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../state/portfolio.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'portfolio_in_place.dart' show portfolioLinkLabel;
import 'pro_window.dart' show writtenDay;
import 'review_send.dart' show reviewErrorText;

String portfolioErrorText(String code) => switch (code) {
      'subdomain_needed' => l10n.portfolioErrorAddress,
      'bad_subdomain' => l10n.portfolioErrorAddressShape,
      'subdomain_taken' => l10n.portfolioErrorAddressTaken,
      'removed' => l10n.portfolioPageTakenDownNotice,
      'banned' => l10n.portfolioStripClosed,
      'appeal_open' => l10n.portfolioErrorAppealOpen,
      'bad_domain' => l10n.portfolioErrorBadDomain,
      'domain_taken' => l10n.portfolioErrorDomainTaken,
      'domains_off' || 'domains_unavailable' => l10n.portfolioErrorDomainsOff,
      'stale' => l10n.portfolioErrorStale,
      'full' => l10n.portfolioErrorFull(const PortfolioLimits().items),
      'on_page' => l10n.portfolioErrorOnPage,
      'bad_request' => l10n.portfolioErrorChange,
      'bad_type' || 'too_large' => l10n.portfolioErrorPicture,
      _ => reviewErrorText(code),
    };

Future<bool> portfolioCopy(String text) async {
  for (var i = 0; i < 8; i++) {
    try {
      await Clipboard.setData(ClipboardData(text: text));
      return true;
    } on PlatformException {
      await Future<void>.delayed(const Duration(milliseconds: 60));
    }
  }
  return false;
}

String portfolioReason(String reason) => switch (reason) {
      'copyright' => l10n.portfolioReasonCopyright,
      'illegal' => l10n.portfolioReasonIllegal,
      _ => l10n.portfolioReasonRules,
    };

String portfolioDate(int seconds) =>
    writtenDay(DateTime.fromMillisecondsSinceEpoch(seconds * 1000));

class PortfolioGrab extends StatefulWidget {
  final Widget Function(FocusNode node) builder;
  const PortfolioGrab(this.builder, {super.key});

  @override
  State<PortfolioGrab> createState() => PortfolioGrabState();
}

class PortfolioGrabState extends State<PortfolioGrab> {
  final _node = FocusNode();

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _node.requestFocus();
    });
  }

  @override
  void dispose() {
    _node.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.builder(_node);
}

Widget portfolioLabel(LumitTheme t, String words) => Padding(
      padding: const EdgeInsets.only(bottom: 5),
      child: Text(words, style: t.small.copyWith(color: t.textSecondary)),
    );

Widget portfolioWell(LumitTheme t, String id, TextEditingController c,
        {bool multiline = false,
        double height = dialogControlHeight,
        bool error = false,
        bool autofocus = false,
        bool obscure = false,
        String? hint,
        ValueChanged<String>? onSubmitted,
        VoidCallback? onTapOutside}) =>
    Container(
      foregroundDecoration:
          (error ? t.m.pickRing(error: true) : null) ?? const BoxDecoration(),
      height: height,
      child: autofocus
          ? PortfolioGrab((node) => _field(id, c, node, multiline, obscure, hint,
              onSubmitted, onTapOutside))
          : _field(id, c, null, multiline, obscure, hint, onSubmitted,
              onTapOutside),
    );

Widget _field(
        String id,
        TextEditingController c,
        FocusNode? focus,
        bool multiline,
        bool obscure,
        String? hint,
        ValueChanged<String>? onSubmitted,
        VoidCallback? onTapOutside) =>
    HouseTextField(
        key: ValueKey<String>(id),
        controller: c,
        focusNode: focus,
        width: double.infinity,
        multiline: multiline,
        topAlign: multiline,
        obscure: obscure,
        hint: hint,
        onSubmitted: onSubmitted,
        onTapOutside: onTapOutside,
        padding: EdgeInsets.symmetric(horizontal: 8, vertical: multiline ? 6 : 3),
      );

Future<String?> askPortfolioPassword(BuildContext context, Offset at) {
  final typed = TextEditingController();
  var shown = false;
  return showLumitPopup<String>(
    context: context,
    position: at,
    builder: (close) => FloatSurface(
      width: 260,
      child: ListenableBuilder(
        listenable: typed,
        builder: (context, _) => StatefulBuilder(builder: (context, again) {
        final t = ThemeScope.of(context).theme;
        final good = typed.text.length >= 4 &&
            typed.text.length <= 100 &&
            !RegExp(r'\p{Cc}', unicode: true).hasMatch(typed.text);
        return Padding(
          padding: const EdgeInsets.all(12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              portfolioLabel(t, l10n.portfolioPassword),
              Row(
                children: [
                  Expanded(
                    child: SizedBox(
                      height: dialogControlHeight,
                      child: PortfolioGrab((node) => HouseTextField(
                        key: const ValueKey('portfolio-password-field'),
                        controller: typed,
                        focusNode: node,
                        width: double.infinity,
                        obscure: !shown,
                        padding: const EdgeInsets.symmetric(horizontal: 8),
                        onSubmitted: (_) {
                          if (good) close(typed.text);
                        },
                      )),
                    ),
                  ),
                  const SizedBox(width: 4),
                  HouseButton(
                    key: const ValueKey('portfolio-password-show'),
                    small: true,
                    frameless: true,
                    active: shown,
                    onPressed: () => again(() => shown = !shown),
                    child: glyph.LumitIcon(LumitIcons.visible,
                        size: 13, semanticLabel: l10n.portfolioPasswordShow),
                  ),
                  const SizedBox(width: 4),
                  HouseButton(
                    key: const ValueKey('portfolio-password-set'),
                    small: true,
                    primary: true,
                    onPressed: good ? () => close(typed.text) : null,
                    child: Text(l10n.reviewPasswordSet, style: t.small),
                  ),
                ],
              ),
            ],
          ),
        );
      }),
      ),
    ),
  ).whenComplete(typed.dispose);
}

Future<void> showPortfolioWho(BuildContext context, PortfolioState p,
    Offset at,
    {required bool editable,
    required VoidCallback onPublic,
    required VoidCallback onPassword,
    required void Function(Future<String?> Function() call) run}) {
  final page = p.page;
  if (page == null) return Future.value();
  return showMenuAt<void>(
    context: context,
    position: at,
    width: 190,
    rows: (close) {
      MenuRow row(String id, String words, bool? ticked, VoidCallback? go) =>
          MenuRow(
            key: ValueKey<String>('portfolio-who-$id'),
            enabled: go != null,
            onPressed: () {
              close(null);
              go?.call();
            },
            child: MenuLabel(words, ticked: ticked, enabled: go != null),
          );
      return [
        row('public', l10n.portfolioPublic,
            page.visible == PortfolioVisible.public, editable ? onPublic : null),
        row('password', l10n.portfolioPasswordMenu,
            page.visible == PortfolioVisible.password,
            editable ? onPassword : null),
        row('hidden', l10n.portfolioHidden,
            page.visible == PortfolioVisible.draft,
            () => run(() => p.publish(PortfolioVisible.draft))),
        const MenuDivider(),
        row(
            'search',
            l10n.portfolioSearch,
            page.search,
            editable
                ? () => run(() => p.change((x) => x.copyWith(search: !x.search)))
                : null),
        row(
            'embeds',
            l10n.portfolioEmbeds,
            page.embeds,
            editable
                ? () => run(() => p.change((x) => x.copyWith(embeds: !x.embeds)))
                : null),
      ];
    },
  );
}

Future<void> showPortfolioLink(BuildContext context, PortfolioState p,
    int? index, Offset at,
    {required void Function(Future<String?> Function() call) run}) {
  final page = p.page;
  if (page == null) return Future.value();
  final typed = TextEditingController(
      text: index == null ? '' : page.links[index]);
  String? refused;
  return showLumitPopup<String>(
    context: context,
    position: at,
    builder: (close) => FloatSurface(
      width: 280,
      child: ListenableBuilder(
        listenable: typed,
        builder: (context, _) => StatefulBuilder(builder: (context, again) {
        final t = ThemeScope.of(context).theme;
        void keep() {
          final link = portfolioLinkFrom(typed.text);
          if (link == null) return again(() => refused = typed.text);
          final now = [...p.page!.links];
          if (index == null) {
            now.add(link);
          } else {
            now[index] = link;
          }
          run(() => p.change((x) => x.copyWith(links: now)));
          close(null);
        }

        return Padding(
          padding: const EdgeInsets.all(12),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              portfolioLabel(
                  t,
                  index == null
                      ? l10n.portfolioLink
                      : portfolioLinkLabel(page.links[index])),
              portfolioWell(t, 'portfolio-link-field', typed,
                  autofocus: true,
                  error: refused == typed.text,
                  onSubmitted: (_) => keep()),
              const SizedBox(height: 8),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  if (index != null)
                    HouseButton(
                      key: const ValueKey('portfolio-link-remove'),
                      small: true,
                      frameless: true,
                      onPressed: () {
                        final now = [...p.page!.links]..removeAt(index);
                        run(() => p.change((x) => x.copyWith(links: now)));
                        close(null);
                      },
                      child: Text(l10n.portfolioRemove, style: t.small),
                    ),
                  const SizedBox(width: 6),
                  HouseButton(
                    key: const ValueKey('portfolio-link-keep'),
                    small: true,
                    primary: true,
                    onPressed: keep,
                    child: Text(l10n.portfolioKeep, style: t.small),
                  ),
                ],
              ),
            ],
          ),
        );
      }),
      ),
    ),
  ).whenComplete(typed.dispose);
}

class PortfolioCard extends StatefulWidget {
  final PortfolioState portfolio;
  final String review;
  final VoidCallback close, openPreviews, remove;
  final ValueChanged<PortfolioRemoval> appeal;
  final void Function(Future<String?> Function() call) run;
  const PortfolioCard({
    super.key,
    required this.portfolio,
    required this.review,
    required this.close,
    required this.openPreviews,
    required this.remove,
    required this.appeal,
    required this.run,
  });

  @override
  State<PortfolioCard> createState() => _PortfolioCardState();
}

class _PortfolioCardState extends State<PortfolioCard> {
  late final PortfolioPiece _start = _piece!;
  late final _title = TextEditingController(text: _start.title);
  late final _about = TextEditingController(text: _start.about);
  late final _credits = TextEditingController(text: _start.credits);
  bool _put = false;

  bool _esc(KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape &&
        !composingInField) {
      _put = true;
    }
    return false;
  }

  PortfolioPiece? get _piece => widget.portfolio.pieces
      .where((x) => x.review == widget.review)
      .firstOrNull;

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_esc);
    for (final (c, most, lines) in [
      (_title, portfolioPieceTitle, false),
      (_about, portfolioPieceAbout, true),
      (_credits, portfolioCredits, true),
    ]) {
      c.addListener(() {
        var fixed = portfolioText(c.text, most, newlines: lines);
        if (c == _credits) fixed = fixed.split('\n').take(6).join('\n');
        if (fixed != c.text) {
          c.value = TextEditingValue(
              text: fixed,
              selection: TextSelection.collapsed(offset: fixed.length));
        }
      });
    }
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_esc);
    final piece = _piece;
    final change = piece == null || _put
        ? const <String, Object?>{}
        : _changes(piece);
    if (piece != null && change.isNotEmpty) {
      final portfolio = widget.portfolio;
      final run = widget.run;
      Future.microtask(() => run(() => portfolio.edit(piece.review, change)));
    }
    _title.dispose();
    _about.dispose();
    _credits.dispose();
    super.dispose();
  }

  Map<String, Object?> _changes(PortfolioPiece piece) => {
        if (_title.text.trim() != piece.title) 'title': _title.text.trim(),
        if (_about.text.trim() != piece.about) 'about': _about.text.trim(),
        if (_credits.text.trim() != piece.credits)
          'credits': _credits.text.trim(),
      };

  void _keep() {
    final piece = _piece;
    if (piece == null) return;
    final change = _changes(piece);
    if (change.isNotEmpty) {
      widget.run(() => widget.portfolio.edit(piece.review, change));
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final piece = _piece;
    if (piece == null) return const SizedBox.shrink();
    final removed = piece.removed;
    if (removed != null) return _gone(t, piece, removed);
    final versions = piece.preview.versions;
    return Column(
      key: const ValueKey('portfolio-card'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 12, 12, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              portfolioLabel(t, l10n.reviewLinkTitle),
              portfolioWell(t, 'portfolio-card-title', _title,
                  hint: piece.preview.title,
                  onSubmitted: (_) => _keep(),
                  onTapOutside: _keep),
              const SizedBox(height: 10),
              portfolioLabel(t, l10n.portfolioAbout),
              portfolioWell(t, 'portfolio-card-about', _about,
                  multiline: true, height: 62, onTapOutside: _keep),
              const SizedBox(height: 10),
              portfolioLabel(t, l10n.portfolioCredits),
              portfolioWell(t, 'portfolio-card-credits', _credits,
                  multiline: true, height: 48, onTapOutside: _keep),
              if (versions.length > 1) ...[
                const SizedBox(height: 10),
                Row(
                  children: [
                    Expanded(child: portfolioLabel(t, l10n.portfolioVersion)),
                    SizedBox(
                      width: 110,
                      height: dialogControlHeight,
                      child: BareDropdown<int?>(
                        key: const ValueKey('portfolio-card-version'),
                        value: piece.version,
                        options: [null, for (final v in versions.reversed) v.n],
                        label: (n) => n == null
                            ? l10n.portfolioNewest
                            : l10n.portfolioVersionN(n),
                        onChanged: (n) => widget.run(() => widget.portfolio
                            .edit(piece.review, {'version': n})),
                      ),
                    ),
                  ],
                ),
              ],
            ],
          ),
        ),
        Container(height: 1, color: t.hairline),
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 8, 8, 8),
          child: Row(
            children: [
              Expanded(
                child: Text(l10n.portfolioPlaysCount(piece.plays),
                    style: dialogMono(t)),
              ),
              HouseButton(
                key: const ValueKey('portfolio-card-previews'),
                small: true,
                frameless: true,
                onPressed: widget.openPreviews,
                child: Text(l10n.portfolioOpenInPreviews, style: t.small),
              ),
              HouseButton(
                key: const ValueKey('portfolio-card-remove'),
                small: true,
                frameless: true,
                onPressed: widget.remove,
                child: Text(l10n.portfolioRemove, style: t.small),
              ),
            ],
          ),
        ),
      ],
    );
  }

  Widget _gone(LumitTheme t, PortfolioPiece piece, PortfolioRemoval removed) {
    final title = piece.shownTitle;
    final sentence = l10n.portfolioGone(title, portfolioReason(removed.reason));
    return Padding(
      key: const ValueKey('portfolio-card-gone'),
      padding: const EdgeInsets.all(12),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              HouseBadge(label: l10n.portfolioTakenDown, hue: t.error),
              const Spacer(),
              Text(portfolioDate(removed.at), style: dialogMono(t)),
              const SizedBox(width: 12),
              Text(removed.report, style: dialogMono(t)),
            ],
          ),
          const SizedBox(height: 10),
          Text(sentence, style: t.body.copyWith(color: t.textPrimary, height: 1.45)),
          if (removed.note.isNotEmpty) ...[
            const SizedBox(height: 8),
            Text('“${removed.note}”',
                style: t.body.copyWith(color: t.textSecondary, height: 1.45)),
          ],
          const SizedBox(height: 12),
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              HouseButton(
                key: const ValueKey('portfolio-card-remove'),
                small: true,
                frameless: true,
                onPressed: widget.remove,
                child: Text(l10n.portfolioRemoveFromPage, style: t.small),
              ),
              const SizedBox(width: 6),
              if (removed.appeal == 'open')
                HouseBadge(
                    key: const ValueKey('portfolio-appeal-sent'),
                    label: l10n.portfolioAppealSent)
              else
                HouseButton(
                  key: const ValueKey('portfolio-appeal'),
                  small: true,
                  onPressed: () => widget.appeal(removed),
                  child: Text(
                      removed.appeal == 'declined'
                          ? l10n.portfolioAppealAgain
                          : removed.copyright
                              ? l10n.portfolioCounterNotice
                              : l10n.portfolioAppealButton,
                      style: t.small),
                ),
            ],
          ),
        ],
      ),
    );
  }
}

Future<void> showPortfolioCard(BuildContext context, PortfolioState p,
        String review, Rect tile,
        {required VoidCallback openPreviews,
        required VoidCallback remove,
        required ValueChanged<PortfolioRemoval> appeal,
        required void Function(Future<String?> Function() call) run}) {
  final room = MediaQuery.sizeOf(context);
  final right = tile.right + 8 + 300 < room.width;
  return showLumitPopup<void>(
    context: context,
    position: right
        ? Offset(tile.right + 8, tile.top)
        : Offset(math.max(8, tile.left - 308), tile.top),
    builder: (close) => FloatSurface(
      width: 300,
      child: ListenableBuilder(
        listenable: p,
        builder: (context, _) => PortfolioCard(
          portfolio: p,
          review: review,
          run: run,
          close: () => close(null),
          openPreviews: () {
            close(null);
            openPreviews();
          },
          remove: () {
            close(null);
            remove();
          },
          appeal: (r) {
            close(null);
            appeal(r);
          },
        ),
      ),
    ),
  );
}
