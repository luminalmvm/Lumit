import '../state/os_keys.dart';
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../panels/timeline_extras_frb.dart'
    show Segment, SegmentOption;
import '../state/account.dart';
import '../state/external_links.dart';
import '../state/portfolio.dart';
import '../state/reviews.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';
import 'dialog_frame.dart';
import 'portfolio_address.dart';
import 'portfolio_canvas.dart';
import 'portfolio_dialogs.dart';
import 'portfolio_look.dart';
import 'portfolio_page_tiles.dart';
import 'portfolio_page_view.dart';
import 'portfolio_popups.dart';
import 'portfolio_shelf.dart';
import 'portfolio_stats.dart';
import 'pro_window.dart';
import 'profile_chip.dart' show SyncRing;
import 'project_history_window.dart' show backupStrip, BackupTone;
import 'review_links_window.dart' show showReviewLinks;

part 'portfolio_frame.dart';

bool portfolioOffered(AccountState account) =>
    account.config?.portfolio ?? false;

Future<void> showPortfolio(BuildContext context,
    {String? review, bool card = false}) {
  final ui = context.read<LumitUiState>();
  if (proGated(ui, ProFeature.portfolio)) {
    return showProWindow(context, focus: ProFeature.portfolio);
  }
  final app = context.read<LumitState>();
  return showLumitModal<void>(
    context: context,
    id: 'portfolio',
    initialSize: const Size(1120, 720),
    minSize: const Size(840, 560),
    builder: (close) => PortfolioWindow(
        ui: ui, app: app, review: review, card: card, close: () => close(null)),
  );
}

enum _Tab { page, look, stats }

class PortfolioWindow extends StatefulWidget {
  final LumitUiState ui;
  final LumitState app;
  final String? review;
  final bool card;
  final VoidCallback close;

  const PortfolioWindow({
    super.key,
    required this.ui,
    required this.app,
    required this.review,
    required this.card,
    required this.close,
  });

  @override
  State<PortfolioWindow> createState() => _PortfolioWindowState();
}

class _PortfolioWindowState extends State<PortfolioWindow> {
  final _focus = FocusNode(debugLabel: 'portfolio');
  final _shelfFocus = FocusNode(debugLabel: 'portfolio shelf');
  final _pageFocus = FocusNode(debugLabel: 'portfolio page');
  final _lookFocus = FocusNode(debugLabel: 'portfolio look');
  final _scroll = ScrollController();
  final _shelfKey = GlobalKey<PortfolioShelfState>();
  final Map<int, GlobalKey> _keys = {};
  final Map<int, List<int>> _rows = {};
  final _whoKey = GlobalKey();
  final _addressKey = GlobalKey();
  _Tab _tab = _Tab.page;
  bool _phone = false;
  int? _chosen;
  String? _editing, _shelfAt;
  PortfolioEdit? _shown;
  bool _publishing = false, _published = false;
  late final VoidCallback _escape;
  String? _asked, _newHeading;
  bool _askCard = false;
  double _canvasAt = 0;

  PortfolioState get _p => widget.ui.portfolio;
  AccountState get _account => widget.ui.account;
  ReviewsState get _reviews => widget.ui.reviews;

  @override
  void initState() {
    super.initState();
    _asked = widget.review;
    _askCard = widget.card;
    _p.clearHistory();
    _p.addListener(_changed);
    _reviews.addListener(_changed);
    _account.addListener(_changed);
    unawaited(_p.refresh().then((_) => _openAsked()));
    unawaited(_reviews.refresh());
    _escape = EscapeLadder.register(EscapeRung.popup, () {
      if (!_focus.hasFocus) return false;
      if (_shelfKey.currentState?.cancelAsk() ?? false) return true;
      if (_editing != null) {
        _edit(null);
        _pageFocus.requestFocus();
        return true;
      }
      if (_chosen != null) {
        setState(() => _chosen = null);
        return true;
      }
      return false;
    });
  }

  @override
  void dispose() {
    _p.removeListener(_changed);
    _reviews.removeListener(_changed);
    _account.removeListener(_changed);
    _escape();
    for (final f in [_focus, _shelfFocus, _pageFocus, _lookFocus]) {
      f.dispose();
    }
    _scroll.dispose();
    super.dispose();
  }

  void _changed() {
    if (!mounted) return;
    final chosen = _chosen;
    if (chosen != null && chosen >= _p.items.length) _chosen = null;
    setState(() {});
  }

  void _openAsked() {
    final review = _asked;
    _asked = null;
    if (review == null || !mounted) return;
    final at = _indexOf(review);
    if (at < 0) return;
    setState(() => _chosen = at);
    if (_askCard) {
      unawaited(Future<void>.delayed(const Duration(milliseconds: 500), () {
        if (mounted) _openCard(at);
      }));
    }
  }

  int _indexOf(String review) =>
      _p.items.indexWhere((i) => i is PortfolioPiece && i.review == review);

  bool get _offline => _p.failure == 'offline' && _p.page != null;
  bool get _lapsed => !_account.pro;
  bool get _banned => _p.page?.banned ?? false;
  bool get _editable =>
      _p.page != null && !_offline && !_lapsed && !_banned;
  bool get _unticks => _p.page != null && !_offline;

  void _say(String words, {String? action, VoidCallback? onTap}) =>
      widget.app.postNotice(words, action: action, onTap: onTap);

  Future<void> _run(Future<String?> Function() call,
      {VoidCallback? again}) async {
    final why = await call();
    if (why != null && mounted) {
      _say(portfolioErrorText(why),
          action: again == null ? null : l10n.backupTryAgain, onTap: again);
    }
  }

  void _go(Future<String?> Function() call) => unawaited(_run(call));

  void _back(Future<void> popup) => unawaited(popup.whenComplete(() {
        if (mounted && !_focus.hasFocus) _pageFocus.requestFocus();
      }));

  void _copy() {
    final address = _p.page?.address;
    if (address != null && _p.page!.live) unawaited(_copyText(address));
  }

  Future<void> _copyText(String text) async {
    final ok = await portfolioCopy(text);
    if (mounted) _say(ok ? l10n.reviewCopied : l10n.portfolioCopyFailed);
  }

  Future<void> _open() async {
    if (_p.page?.live == false &&
        DateTime.now().difference(_p.read) > const Duration(minutes: 50)) {
      await _p.refresh();
    }
    final page = _p.page;
    if (page == null) return;
    final address = page.live && page.address != null
        ? '${page.address}#me'
        : page.previewUrl;
    if (address != null) unawaited(openExternalLink(address));
  }

  Offset _below(GlobalKey key) {
    final box = key.currentContext?.findRenderObject();
    if (box is! RenderBox) return Offset.zero;
    return box.localToGlobal(Offset(0, box.size.height + 4));
  }

  void _address({bool publish = false, String? password}) =>
      _back(showPortfolioAddress(
          context, _p, _below(_addressKey), (w) => _say(w), _sayPublished,
          publish: publish, password: password));

  void _sayPublished() =>
      _say(l10n.portfolioPublished, action: l10n.reviewCopyLink, onTap: _copy);

  Future<void> _publish() async {
    if (_p.page?.subdomain == null) return _address(publish: true);
    setState(() => _publishing = true);
    final why = await _p.publish(PortfolioVisible.public);
    if (!mounted) return;
    if (why != null) {
      setState(() => _publishing = false);
      if (why == 'subdomain_taken' || why == 'subdomain_needed') {
        return _address(publish: true);
      }
      return _say(portfolioErrorText(why));
    }
    setState(() => _published = true);
    _sayPublished();
    await Future<void>.delayed(const Duration(milliseconds: 900));
    if (mounted) {
      setState(() {
        _publishing = false;
        _published = false;
      });
    }
  }

  Future<void> _who() async {
    final box = _whoKey.currentContext?.findRenderObject();
    if (box is! RenderBox) return;
    final at = box.localToGlobal(Offset(box.size.width - 190, -150));
    final menu = showPortfolioWho(context, _p, at,
        editable: _editable && _p.page?.removed == null,
        run: _go,
        onPublic: () => _p.page?.subdomain == null
            ? _address(publish: true)
            : _go(() => _p.publish(PortfolioVisible.public)),
        onPassword: () async {
          final password = await askPortfolioPassword(context, at);
          if (mounted) _pageFocus.requestFocus();
          if (password == null || !mounted) return;
          if (_p.page?.subdomain == null) {
            return _address(publish: true, password: password);
          }
          await _run(
              () => _p.publish(PortfolioVisible.password, password: password));
        });
    _back(menu);
  }

  void _choose(int? at) {
    setState(() {
      _chosen = at;
      _editing = null;
    });
    _pageFocus.requestFocus();
  }

  void _tick(Review link, bool on) {
    if (on) return _add(link);
    final at = _indexOf(link.id);
    if (at >= 0) _remove(at, choose: false);
  }

  void _add(Review link, {int? at, bool lead = false}) {
    if (_p.has(link.id)) return;
    if (_p.pieces.length >= _p.limits.items) {
      return _say(l10n.portfolioErrorFull(_p.limits.items));
    }
    void now() {
      if (at != null) {
        _go(() => _p.arrange([..._p.items]
          ..insert(at.clamp(0, _p.items.length),
              PortfolioPiece(review: link.id))));
      } else {
        _go(() => _p.add(link.id));
      }
      if (lead) _go(() => _p.feature(link.id, true));
      setState(() => _chosen = _indexOf(link.id));
    }

    if (link.password || link.expires != null) {
      _shelfKey.currentState?.ask(link, now);
    } else {
      now();
    }
  }

  void _remove(int at, {bool choose = true}) {
    final item = _p.items.elementAtOrNull(at);
    if (item == null) return;
    final words = switch (item) {
      PortfolioPiece() => item.shownTitle,
      PortfolioHeading(:final text) => text.isEmpty ? l10n.portfolioHeading : text,
    };
    _go(() => _p.removeAt(at));
    _say(l10n.portfolioRemoved(words),
        action: _editable ? l10n.menuUndo : null,
        onTap: () => _go(() => _p.restore(item, at)));
    if (choose) {
      final next = math.min(at, _p.items.length - 1);
      setState(() => _chosen = next < 0 ? null : next);
    }
  }

  void _feature(int at) {
    final item = _p.items.elementAtOrNull(at);
    if (item is! PortfolioPiece || item.removed != null) return;
    _go(() => _p.feature(item.review, !item.featured));
  }

  void _heading() {
    final most = _p.limits.headings;
    if (_p.items.whereType<PortfolioHeading>().length >= most) {
      _say(l10n.portfolioErrorHeadings(most));
      return;
    }
    final chosen = _chosen;
    final at = chosen == null ? _p.items.length : chosen + 1;
    _go(() => _p.addHeading('', at: at));
    setState(() {
      _tab = _Tab.page;
      _chosen = at;
      _editing = _newHeading = 'heading:$at';
    });
  }

  void _edit(String? field) {
    final fresh = _newHeading;
    if (field == null && fresh != null && _editing == fresh) {
      final at = int.parse(fresh.substring(8));
      if (_p.items.elementAtOrNull(at) case PortfolioHeading(text: '')) {
        _go(() => _p.removeAt(at));
        _chosen = null;
      }
    }
    setState(() {
      _editing = field;
      _newHeading = null;
    });
  }

  void _keep(String field, String text) {
    if (_editing == field) {
      setState(() => _editing = _newHeading = null);
      _pageFocus.requestFocus();
    }
    if (field == 'name') {
      final own = _account.account?.name ?? '';
      _go(() =>
          _p.change((x) => x.copyWith(name: text == own ? '' : text)));
    } else if (field == 'headline') {
      _go(() => _p.change((x) => x.copyWith(headline: text)));
    } else if (field == 'about') {
      _go(() => _p.change((x) => x.copyWith(about: text)));
    } else if (field.startsWith('heading:')) {
      final at = int.parse(field.substring(8));
      _go(() => _p.setHeading(at, text));
    } else if (field.startsWith('title:')) {
      final at = int.parse(field.substring(6));
      if (_p.items.elementAtOrNull(at) case final PortfolioPiece piece) {
        final title = text == piece.preview.title ? '' : text;
        _go(() => _p.edit(piece.review, {'title': title}));
      }
    }
  }

  void _drop(PortfolioCarry carry, int at) {
    final next = [..._p.items];
    if (carry.from case final from?) {
      final item = next.removeAt(from);
      final to = (from < at ? at - 1 : at).clamp(0, next.length);
      next.insert(to,
          item is PortfolioPiece && item.featured
              ? item.copyWith(featured: false)
              : item);
      _go(() => _p.arrange(next));
      setState(() => _chosen = to);
    } else if (carry.review case final review?) {
      if (_link(review) case final link?) _add(link, at: at);
    } else {
      next.insert(at, const PortfolioHeading(''));
      _go(() => _p.arrange(next));
      setState(() {
        _chosen = at;
        _editing = _newHeading = 'heading:$at';
      });
    }
  }

  Review? _link(String review) =>
      _reviews.links.where((l) => l.id == review).firstOrNull;

  void _dropLead(PortfolioCarry carry) {
    if (carry.from case final from?) {
      _feature(from);
    } else if (carry.review case final review?) {
      if (_link(review) case final link?) _add(link, lead: true);
    }
  }

  void _openCard(int at) {
    final context = _keys[at]?.currentContext;
    if (context == null) return;
    final tile = portfolioBoxOf(context);
    final item = _p.items.elementAtOrNull(at);
    if (tile == null || item is! PortfolioPiece) return;
    if (!_editable && item.removed == null) return;
    setState(() => _chosen = at);
    _back(showPortfolioCard(this.context, _p, item.review, tile,
        run: _go,
        openPreviews: () =>
            unawaited(showReviewLinks(this.context, link: item.review)),
        remove: () => _remove(_indexOf(item.review)),
        appeal: (r) => unawaited(_appeal(r, item.shownTitle))));
  }

  Future<void> _appeal(PortfolioRemoval removal, String subject) =>
      askPortfolioAppeal(context, removal, subject, send: (answer) async {
        final why = await _p.appeal(removal.report, answer.text,
            counter: answer.counter);
        if (why == null && mounted) _say(l10n.portfolioAppealSent);
        return why == null ? null : portfolioErrorText(why);
      });

  void _picture(BuildContext anchor) {
    final box = portfolioBoxOf(anchor);
    if (box == null) return;
    _back(showPortfolioPictureMenu(context, box.bottomLeft + const Offset(0, 6),
        has: _p.page?.avatar != null, refused: () {
      if (mounted) _say(l10n.portfolioErrorPicture);
    }, picked: (png) async {
      final was = png == null ? await _p.avatarBytes() : null;
      await _run(() => _p.setAvatar(png));
      if (was != null && mounted && _p.page?.avatar == null) {
        _say(l10n.portfolioPictureRemoved,
            action: l10n.menuUndo, onTap: () => _go(() => _p.setAvatar(was)));
      }
    }));
  }

  void _pageMenu(int at, Offset where) {
    final item = _p.items.elementAtOrNull(at);
    if (item == null || !_editable) return;
    final lead = at == portfolioLead(_p.items);
    _choose(at);
    _back(showPortfolioPageMenu(context, item, where,
        open: () => _openCard(at),
        rename: () => _rename(at),
        feature: () => _feature(at),
        earlier: at > 0 && !lead ? () => _move(at, -1) : null,
        later: at < _p.items.length - 1 && !lead ? () => _move(at, 1) : null,
        remove: () => _remove(at)));
  }

  void _shelfMenu(Review link, Offset where) {
    final on = _p.has(link.id);
    _back(showPortfolioShelfMenu(context, where,
        on: on,
        toggle: (on ? _unticks : _editable) ? () => _tick(link, !on) : null,
        previews: () => unawaited(showReviewLinks(context, link: link.id)),
        copy: () => unawaited(_copyText(link.url))));
  }

  void _rename(int at) {
    final item = _p.items.elementAtOrNull(at);
    if (item == null) return;
    if (item is PortfolioPiece &&
        !item.featured &&
        _p.page?.captions == false) {
      return _openCard(at);
    }
    setState(() {
      _chosen = at;
      _editing = item is PortfolioHeading ? 'heading:$at' : 'title:$at';
    });
  }

  void _move(int at, int by) {
    var to = at + by;
    if (to == portfolioLead(_p.items)) to += by.sign;
    if (to == at || to < 0 || to >= _p.items.length) return;
    _go(() => _p.move(at, to));
    setState(() => _chosen = to);
  }

  bool get _typing =>
      FocusManager.instance.primaryFocus?.context
          ?.findAncestorWidgetOfExactType<EditableText>() !=
      null;

  KeyEventResult _key(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final keys = HardwareKeyboard.instance;
    final ctrl = keys.isControlPressed || keys.isMetaPressed;
    final k = event.logicalKey;
    if (ctrl) {
      final tab = switch (k) {
        LogicalKeyboardKey.digit1 => _Tab.page,
        LogicalKeyboardKey.digit2 => _Tab.look,
        LogicalKeyboardKey.digit3 => _Tab.stats,
        LogicalKeyboardKey.tab => _Tab.values[
            (_tab.index + (keys.isShiftPressed ? 2 : 1)) % 3],
        _ => null,
      };
      if (tab != null) {
        _pick(tab);
        return KeyEventResult.handled;
      }
      if (k == LogicalKeyboardKey.keyL) {
        _copy();
        return KeyEventResult.handled;
      }
      if (k == LogicalKeyboardKey.enter && !_typing) {
        unawaited(_open());
        return KeyEventResult.handled;
      }
      if (k == LogicalKeyboardKey.keyZ && !_typing) {
        if (_editable) _go(keys.isShiftPressed ? _p.redo : _p.undo);
        return KeyEventResult.handled;
      }
      return KeyEventResult.ignored;
    }
    return KeyEventResult.ignored;
  }

  KeyEventResult _pageKey(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    if (_typing || !_editable) return KeyEventResult.ignored;
    final keys = HardwareKeyboard.instance;
    if (ctrlHeld()) return KeyEventResult.ignored;
    final k = event.logicalKey;
    final items = _p.items;
    final order = _readingOrder();
    final chosen = _chosen;
    final back =
        k == LogicalKeyboardKey.arrowLeft || k == LogicalKeyboardKey.arrowUp;
    final on =
        k == LogicalKeyboardKey.arrowRight || k == LogicalKeyboardKey.arrowDown;
    if (event is KeyRepeatEvent && !back && !on) return KeyEventResult.ignored;
    if ((back || on) && keys.isAltPressed && chosen != null) {
      if (chosen == portfolioLead(items)) return KeyEventResult.handled;
      final row = _rows[chosen];
      final rows = k == LogicalKeyboardKey.arrowUp ||
          k == LogicalKeyboardKey.arrowDown;
      if (!rows || row == null) {
        _move(chosen, on ? 1 : -1);
        return KeyEventResult.handled;
      }
      final col = row.indexOf(chosen);
      List<int>? next;
      for (var j = on ? row.last + 1 : row.first - 1;
          j >= 0 && j < items.length && next == null;
          j += on ? 1 : -1) {
        next = _rows[j];
      }
      final to = next == null ? null : next[math.min(col, next.length - 1)];
      _move(chosen, to == null ? (on ? 1 : -1) : to - chosen);
      return KeyEventResult.handled;
    }
    if (back || on) {
      final at = chosen == null ? -1 : order.indexOf(chosen);
      if (back && at <= 0) {
        setState(() => _chosen = null);
        _shelfFocus.requestFocus();
        return KeyEventResult.handled;
      }
      final next = (at + (on ? 1 : -1)).clamp(0, order.length - 1);
      if (order.isNotEmpty) setState(() => _chosen = order[next]);
      return KeyEventResult.handled;
    }
    if (chosen == null || chosen >= items.length) {
      return KeyEventResult.ignored;
    }
    switch (k) {
      case LogicalKeyboardKey.keyH:
        _heading();
      case LogicalKeyboardKey.enter:
        items[chosen] is PortfolioHeading ? _rename(chosen) : _openCard(chosen);
      case LogicalKeyboardKey.f2:
        _rename(chosen);
      case LogicalKeyboardKey.keyF:
        _feature(chosen);
      case LogicalKeyboardKey.delete || LogicalKeyboardKey.backspace:
        _remove(chosen);
      case LogicalKeyboardKey.f10 when keys.isShiftPressed:
        final box = _keys[chosen]?.currentContext;
        final rect = box == null ? null : portfolioBoxOf(box);
        if (rect != null) _pageMenu(chosen, rect.center);
      case LogicalKeyboardKey.contextMenu:
        final box = _keys[chosen]?.currentContext;
        final rect = box == null ? null : portfolioBoxOf(box);
        if (rect != null) _pageMenu(chosen, rect.center);
      default:
        return KeyEventResult.ignored;
    }
    return KeyEventResult.handled;
  }

  List<int> _readingOrder() {
    final lead = portfolioLead(_p.items);
    return [
      if (lead != null) lead,
      for (final (i, _) in _p.items.indexed)
        if (i != lead) i,
    ];
  }

  void _pick(_Tab tab) {
    final back = _tab == _Tab.stats && tab != _Tab.stats;
    if (_tab != _Tab.stats && tab == _Tab.stats && _scroll.hasClients) {
      _canvasAt = _scroll.offset;
    }
    setState(() {
      _tab = tab;
      _shown = null;
      _editing = _newHeading = null;
    });
    if (tab == _Tab.look) _lookFocus.requestFocus();
    if (back) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_scroll.hasClients) {
          _scroll.jumpTo(_canvasAt.clamp(0, _scroll.position.maxScrollExtent));
        }
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final page = _p.page;
    final shown = _shown;
    final drawn = page == null || shown == null ? page : shown(page);
    final light = drawn?.ground == PortfolioGround.light ||
        (drawn?.ground == PortfolioGround.auto && t.mode == ThemeMode2.light);
    final name = _account.account?.name ?? '';
    final hooks = PortfolioPageHooks(
      choose: _choose,
      open: (at, _) => _openCard(at),
      edit: _edit,
      keep: _keep,
      link: (i, anchor) {
        final box = portfolioBoxOf(anchor);
        if (box != null) {
          _back(showPortfolioLink(
              context, _p, i, box.bottomLeft + const Offset(0, 6),
              run: _go));
        }
      },
      picture: _picture,
      available: () =>
          _go(() => _p.change((x) => x.copyWith(available: !x.available))),
      feature: _feature,
      remove: _remove,
      drop: _drop,
      dropLead: _dropLead,
      menu: _pageMenu,
      accepting: () => _editable,
    );
    final canvas = Focus(
      focusNode: _pageFocus,
      onKeyEvent: _pageKey,
      child: PortfolioCanvas(
        page: drawn,
        items: _p.items,
        name: name,
        phone: _phone,
        light: light,
        editable: _editable && _tab == _Tab.page,
        failed: _p.failure != null && page == null,
        chosen: _tab == _Tab.page ? _chosen : null,
        editing: _editing,
        hooks: hooks,
        scroll: _scroll,
        keys: _keys,
        rows: _rows,
        onRetry: () => unawaited(_p.refresh()),
      ),
    );
    final left = switch (_tab) {
      _Tab.look when page != null => PortfolioLookTab(
          key: const ValueKey('portfolio-look'),
          page: page,
          editable: _editable,
          focus: _lookFocus,
          onShow: (edit) => setState(() => _shown = edit),
          onSet: (edit) {
            setState(() => _shown = null);
            _go(() => _p.change(edit));
          },
        ),
      _ when page == null => portfolioShelfLoading(t),
      _ => PortfolioShelf(
          key: _shelfKey,
          links: [
            for (final l in _reviews.links)
              if (l.versions.isNotEmpty) l
          ],
          portfolio: _p,
          editable: _editable,
          unticksOnly: _unticks,
          at: _shelfAt,
          focus: _shelfFocus,
          onAt: (id) => setState(() => _shelfAt = id),
          onTick: _tick,
          onGoTo: (review) {
            final at = _indexOf(review);
            if (at >= 0) _choose(at);
          },
          onHeading: _heading,
          onSend: () => unawaited(
              showReviewLinks(context, send: widget.ui.selectedComp)),
          onPage: () => _pageFocus.requestFocus(),
          onMenu: _shelfMenu,
        ),
    };
    final body = _tab == _Tab.stats
        ? PortfolioStatsTab(portfolio: _p, light: light)
        : Row(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              SizedBox(
                width: portfolioShelfWidth,
                child: AnimatedSwitcher(
                  transitionBuilder: revealSwap,
                  reverseDuration: Duration.zero,
                  duration: scope.motion.swap.duration,
                  layoutBuilder: (current, previous) => Stack(
                    fit: StackFit.expand,
                    children: [...previous, if (current != null) current],
                  ),
                  child: KeyedSubtree(
                      key: ValueKey<_Tab>(_tab), child: left),
                ),
              ),
              Container(width: 1, color: t.hairline),
              Expanded(child: canvas),
            ],
          );
    return Focus(
      focusNode: _focus,
      autofocus: true,
      onKeyEvent: _key,
      child: DialogFrame(
        children: [
          dialogTitleBar(t,
              title: l10n.portfolioTitle,
              subjectWidget: _subject(t, page),
              onClose: widget.close,
              keyPrefix: 'portfolio'),
          dialogTabs<_Tab>(
            t,
            tabs: [
              (_Tab.page, l10n.portfolioTabPage),
              (_Tab.look, l10n.portfolioTabLook),
              (_Tab.stats, l10n.portfolioTabStats),
            ],
            current: _tab,
            onPick: _pick,
            keyPrefix: 'portfolio',
            focusable: true,
            trailing: _trailing(t),
          ),
          if (_strip(t, page) case final strip?) strip,
          Expanded(child: body),
          _footer(t, page),
        ],
      ),
    );
  }

  Widget? _trailing(LumitTheme t) {
    if (_tab == _Tab.stats) {
      return Segment(
        children: [
          for (final n in const [7, 30, 90])
            SegmentOption(
              key: ValueKey<String>('portfolio-days-$n'),
              active: _p.days == n,
              focusable: true,
              onTap: () => unawaited(_p.countDays(n)),
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8),
                child: Text(l10n.portfolioDays(n),
                    style: t.small.copyWith(
                        color: _p.days == n ? t.textPrimary : t.textSecondary)),
              ),
            ),
        ],
      );
    }
    return Segment(
      children: [
        for (final (phone, ink) in [
          (false, _phone ? t.textSecondary : t.textPrimary),
          (true, _phone ? t.textPrimary : t.textSecondary),
        ])
          SegmentOption(
            key: ValueKey<String>('portfolio-${phone ? 'phone' : 'desktop'}'),
            active: _phone == phone,
            focusable: true,
            onTap: () {
              setState(() => _phone = phone);
              if (_scroll.hasClients) _scroll.jumpTo(0);
            },
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8),
              child: Row(mainAxisSize: MainAxisSize.min, children: [
                glyph.LumitIcon(phone ? LumitIcons.phone : LumitIcons.desktop,
                    size: 12, colour: ink),
                const SizedBox(width: 5),
                Text(phone ? l10n.portfolioPhone : l10n.portfolioDesktop,
                    style: t.small.copyWith(color: ink)),
              ]),
            ),
          ),
      ],
    );
  }
}
