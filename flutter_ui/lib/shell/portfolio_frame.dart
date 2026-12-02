part of 'portfolio_window.dart';

extension _Frame on _PortfolioWindowState {
  Widget? _subject(LumitTheme t, PortfolioPage? page) {
    if (page == null) {
      return _p.loaded || _p.failure != null
          ? null
          : const SizedBox(width: 12, height: 12, child: SyncRing());
    }
    final address = page.address ??
        (page.subdomain == null ? null : 'https://${page.subdomain}.lumitlab.com');
    final words = address?.replaceFirst(RegExp(r'^https?://'), '') ??
        l10n.portfolioNoAddress;
    Widget mark(String id, String g, String tip, VoidCallback? onTap) =>
        LumitTooltip(
          message: tip,
          child: HoverMark(
            onPressed: onTap,
            builder: (context, lit) => GestureDetector(
              key: ValueKey<String>('portfolio-$id'),
              behavior: HitTestBehavior.opaque,
              onTap: onTap,
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 5),
                child: glyph.LumitIcon(g,
                    size: 12,
                    colour: onTap == null
                        ? t.textDisabled
                        : Color.lerp(t.textMuted, t.textPrimary, lit)),
              ),
            ),
          ),
        );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        HoverMark(
          onPressed: _editable ? () => _address() : null,
          builder: (context, lit) => GestureDetector(
            key: _addressKey,
            behavior: HitTestBehavior.opaque,
            onTap: _editable ? () => _address() : null,
            child: Container(
              height: 20,
              padding: const EdgeInsets.symmetric(horizontal: 6),
              alignment: Alignment.center,
              decoration: BoxDecoration(
                  color: t.m.wash.withValues(alpha: t.m.wash.a * lit),
                  borderRadius: BorderRadius.circular(t.m.rAction)),
              child: Text(words,
                  key: const ValueKey('portfolio-address'),
                  style: t.mono.copyWith(
                      fontSize: 10,
                      color: Color.lerp(t.textSecondary, t.textPrimary, lit))),
            ),
          ),
        ),
        if (page.domain?.failed ?? false) ...[
          const SizedBox(width: 6),
          glyph.LumitIcon(LumitIcons.missing, size: 11, colour: t.error),
        ] else if (page.domain != null && !page.domain!.active || _p.saving) ...[
          const SizedBox(width: 6),
          const SizedBox(width: 11, height: 11, child: SyncRing()),
        ],
        const SizedBox(width: 4),
        if (page.address != null)
          mark('copy', LumitIcons.copy,
              page.live ? l10n.reviewCopyLink : l10n.portfolioHidden,
              page.live ? _copy : null),
        mark('open', LumitIcons.openInBrowser, l10n.reviewOpenInBrowser,
            page.address != null || page.previewUrl != null
                ? () => unawaited(_open())
                : null),
      ],
    );
  }

  Widget? _strip(LumitTheme t, PortfolioPage? page) {
    Widget strip(String id, String words, String? action, VoidCallback? run,
            {bool error = false, Widget? extra, String more = ''}) =>
        KeyedSubtree(
          key: ValueKey<String>('portfolio-strip-$id'),
          child: backupStrip(
            t,
            preview: false,
            badge: false,
            mark: glyph.LumitIcon(LumitIcons.missing,
                size: 12, colour: error ? t.error : t.warning),
            words: words,
            more: more,
            tone: BackupTone.told,
            trailing: [
              if (extra != null) ...[extra, const SizedBox(width: 8)],
              if (action != null)
                SizedBox(
                  height: dialogControlHeight,
                  child: HouseButton(
                    key: ValueKey<String>('portfolio-strip-$id-act'),
                    small: true,
                    padding: const EdgeInsets.symmetric(horizontal: 10),
                    onPressed: run,
                    child: Text(action,
                        style: t.small.copyWith(color: t.textPrimary)),
                  ),
                ),
            ],
          ),
        );
    if (page == null) return null;
    if (_offline) {
      return strip('offline', l10n.portfolioStripOffline,
          l10n.backupTryAgain, () => unawaited(_p.refresh()),
          more: l10n.portfolioStripOfflineMore);
    }
    if (page.banned) {
      return strip('closed', l10n.portfolioStripClosed,
          l10n.portfolioContactSupport,
          () => unawaited(openExternalLink(lumitSupportMail)));
    }
    if (page.removed case final removed?) {
      final when = portfolioDate(removed.at);
      return strip(
        'removed',
        l10n.portfolioStripRemoved(when, portfolioReason(removed.reason)),
        more: removed.appeal == 'declined'
            ? l10n.portfolioStripDeclined
            : removed.report,
        removed.appeal == 'open'
            ? null
            : removed.appeal == 'declined'
                ? l10n.portfolioAppealAgain
                : removed.copyright
                    ? l10n.portfolioCounterNotice
                    : l10n.portfolioAppealButton,
        () => unawaited(_appeal(removed, l10n.portfolioTitle)),
        error: true,
        extra: removed.appeal == 'open'
            ? HouseBadge(
                key: const ValueKey('portfolio-strip-appeal-sent'),
                label: l10n.portfolioAppealSent)
            : null,
      );
    }
    final offline = page.offline;
    if (_lapsed || offline != null) {
      final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
      final gone = offline != null && offline <= now;
      return strip(
          gone ? 'gone' : 'ended',
          gone ? l10n.portfolioStripGone : l10n.settingsOnlineEnded,
          more: gone
              ? l10n.portfolioStripGoneMore
              : offline == null
                  ? l10n.portfolioStripEndedSoon
                  : l10n.portfolioStripEndedOn(portfolioDate(offline)),
          l10n.proRenew,
          () => unawaited(showProWindow(context, focus: ProFeature.portfolio)));
    }
    return null;
  }

  Widget _footer(LumitTheme t, PortfolioPage? page) {
    final s = _p.stats;
    final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    final gone = page?.offline != null && page!.offline! <= now;
    final down = page?.removed != null;
    final views = page == null || gone || down || _tab == _Tab.stats ||
            _p.items.isEmpty || (s.views == 0 && s.plays == 0)
        ? null
        : GestureDetector(
            key: const ValueKey('portfolio-views'),
            behavior: HitTestBehavior.opaque,
            onTap: () => _pick(_Tab.stats),
            child: MouseRegion(
              cursor: SystemMouseCursors.click,
              child: Text.rich(
                TextSpan(children: [
                  ..._counted(t, l10n.portfolioDayViews(s.views), s.views),
                  const TextSpan(text: '  ·  '),
                  ..._counted(t, l10n.portfolioPlaysCount(s.plays), s.plays),
                  TextSpan(text: '  ·  ${l10n.portfolioDays(_p.days)}'),
                ]),
                style: dialogMono(t).copyWith(fontSize: 11),
              ),
            ),
          );
    final visible = page?.visible ?? PortfolioVisible.draft;
    final face = gone
        ? (null, l10n.portfolioOffline)
        : down
            ? (null, l10n.portfolioTakenDown)
            : switch (visible) {
                PortfolioVisible.public => (t.success, l10n.portfolioPublic),
                PortfolioVisible.password => (null, l10n.portfolioPassword),
                PortfolioVisible.draft => (t.textMuted, l10n.portfolioHidden),
              };
    final greyed = gone || down || page == null || _offline;
    final who = HouseButton(
      key: _whoKey,
      dropdown: true,
      padding: const EdgeInsets.symmetric(horizontal: 10),
      onPressed: !_unticks ? null : () => unawaited(_who()),
      child: dropdownFace(t, face.$2, plain: greyed, face: Row(
        key: const ValueKey('portfolio-who'),
        mainAxisSize: MainAxisSize.min,
        children: [
          if (visible == PortfolioVisible.password && !greyed)
            glyph.LumitIcon(LumitIcons.lock, size: 11, colour: t.textPrimary)
          else if (face.$1 case final dot?)
            Container(
              width: 7,
              height: 7,
              decoration: visible == PortfolioVisible.draft
                  ? BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: dot, width: 1.2))
                  : BoxDecoration(color: dot, shape: BoxShape.circle),
            ),
          const SizedBox(width: 6),
          Text(face.$2),
        ],
      )),
    );
    final hidden = page != null && !page.live && !greyed;
    return dialogFooter(
      t,
      keyPrefix: 'portfolio',
      leading: views,
      actions: [
        who,
        if (hidden || _publishing)
          HouseButton(
            key: const ValueKey('portfolio-publish'),
            primary: true,
            padding: const EdgeInsets.symmetric(horizontal: 16),
            onPressed: _editable && !_publishing ? () => unawaited(_publish()) : null,
            child: _publishing
                ? SizedBox(
                    width: 48,
                    child: Center(
                      child: _published
                          ? const DoneMark(arrives: true, size: 13)
                          : const SizedBox(
                              width: 12, height: 12, child: SyncRing()),
                    ),
                  )
                : Text(l10n.portfolioPublish),
          ),
      ],
    );
  }

  List<TextSpan> _counted(LumitTheme t, String words, int n) {
    final at = words.indexOf('$n');
    if (at < 0) return [TextSpan(text: words)];
    return [
      TextSpan(text: words.substring(0, at)),
      TextSpan(text: portfolioCount(n), style: TextStyle(color: t.textPrimary)),
      TextSpan(text: words.substring(at + '$n'.length)),
    ];
  }
}
