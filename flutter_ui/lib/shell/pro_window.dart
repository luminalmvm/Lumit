// The Lumit Pro window: what Pro is, what it costs, and the way to it.
//
// One window that reads the account and shows whichever of these is true.
// Nobody is signed in. Somebody is, without Pro. They have been sent to the
// shop and Lumit is waiting to hear. They have Pro.
//
// Buying happens in the browser, at the shop. Lumit never sees a card. It
// opens the shop's page for this account, then asks the server every few
// seconds whether Pro has arrived, and says thank you when it has.
//
// The window is Lumit's own surfaces and type. What sets it apart is the
// sweep, the brand's two keys run together, which is drawn nowhere else in
// the application but on things that are Pro.

import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:intl/intl.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart';
import '../state/account.dart';
import '../state/external_links.dart';
import '../theme/brand.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/wave.dart';
import 'backups_window.dart' show showBackups;
import 'dialog_frame.dart';
import 'pro_pictures.dart';
import 'profile_chip.dart';
import 'question_window.dart';
import 'sign_in_window.dart';
import 'wordmark.dart';

const double proWindowWidth = 460;
const double _width = 560;
const int proKeptDays = 90;

String get proEndedWords => l10n.proExpired(proKeptDays);

enum ProFeature {
  relay,
  online,
  previews,
  phone,
  remoteExport,
  backup,
  sync,
  portfolio;

  bool get keeps => this == backup || this == previews || this == portfolio;

  bool get pictured => switch (this) {
        relay || online || previews || phone => true,
        remoteExport || backup || sync || portfolio => false,
      };

  String get mark => switch (this) {
        relay => LumitIcons.autoWire,
        online => LumitIcons.link,
        previews => LumitIcons.comment,
        phone => LumitIcons.addToQueue,
        remoteExport => LumitIcons.export,
        backup => LumitIcons.undo,
        sync => LumitIcons.loop,
        portfolio => LumitIcons.grid,
      };

  String get title => switch (this) {
        relay => l10n.proFeatureRelayTitle,
        online => l10n.proFeatureOnlineTitle,
        previews => l10n.proFeatureReviewTitle,
        phone => l10n.proFeaturePhoneTitle,
        remoteExport => l10n.proFeatureRemoteTitle,
        backup => l10n.proFeatureBackupTitle,
        sync => l10n.proFeatureSyncTitle,
        portfolio => l10n.proFeaturePortfolioTitle,
      };

  String get body => switch (this) {
        relay => l10n.proFeatureRelayBody,
        online => l10n.proFeatureOnlineBody,
        previews => l10n.proFeatureReviewBody,
        phone => l10n.proFeaturePhoneBody,
        remoteExport => l10n.proFeatureRemoteBody,
        backup => l10n.proFeatureBackupBody,
        sync => l10n.proFeatureSyncBody,
        portfolio => l10n.proFeaturePortfolioBody,
      };
}

bool proGated(LumitUiState ui, ProFeature feature) =>
    !ui.account.pro &&
    !(feature.keeps && (ui.profiles.proLapsed || ui.account.signedIn));

Rect? boxRect(RenderObject? box) => box is RenderBox && box.hasSize
    ? Rect.fromPoints(box.localToGlobal(Offset.zero),
        box.localToGlobal(box.size.bottomRight(Offset.zero)))
    : null;

Future<String> Function(AccountState account, {required bool yearly})
    proCheckoutUrl =
    (account, {required yearly}) => account.checkoutUrl(yearly: yearly);

Future<void> showProWindow(BuildContext context, {ProFeature? focus}) {
  final ui = context.read<LumitUiState>();
  return showLumitModal<void>(
    context: context,
    id: 'lumit-pro',
    builder: (close) =>
        _ProWindow(ui: ui, focus: focus, close: () => close(null)),
  );
}

class ProGate extends StatelessWidget {
  final ProFeature feature;
  const ProGate(this.feature, {super.key});

  @override
  Widget build(BuildContext context) => HouseButton(
        small: true,
        frameless: true,
        padding: EdgeInsets.zero,
        onPressed: () =>
            unawaited(showProWindow(context, focus: feature)),
        child: ProBadge(
            preview:
                context.read<LumitUiState>().account.config?.preview ?? false),
      );
}

String writtenDate(DateTime date) {
  try {
    // The English here is British, which the bare tag does not say.
    final tag = l10n.localeName;
    return DateFormat.yMMMMd(tag == 'en' ? 'en_GB' : tag).format(date);
  } catch (_) {
    return DateFormat.yMMMMd().format(date);
  }
}

/// The same without the year when it is this one, for a day in a list: 4
/// October, and 4 October 2025 once that is last year.
String writtenDay(DateTime date) {
  if (date.year != DateTime.now().year) return writtenDate(date);
  try {
    final tag = l10n.localeName;
    return DateFormat.MMMMd(tag == 'en' ? 'en_GB' : tag).format(date);
  } catch (_) {
    return DateFormat.MMMMd().format(date);
  }
}

/// A size in bytes as it is written: 178 KB, 1.7 MB, 20 GB. In thousands,
/// which is how the server counts an account's room, and with one decimal
/// place only where it says something.
String writtenBytes(int bytes) {
  final (amount, unit) = bytes >= 1000000000
      ? (bytes / 1e9, l10n.unitGb)
      : bytes >= 1000000
          ? (bytes / 1e6, l10n.unitMb)
          : (bytes / 1e3, l10n.unitKb);
  final written = amount.toStringAsFixed(amount < 10 ? 1 : 0);
  final neat = written.endsWith('.0')
      ? written.substring(0, written.length - 2)
      : written;
  return '$neat $unit';
}

/// A price as the shop gave it, with its currency's own sign where there is
/// one.
String writtenPrice(CloudPrice price) {
  final amount = double.tryParse(price.amount);
  if (amount == null) return '${price.amount} ${price.currency}';
  try {
    return NumberFormat.simpleCurrency(name: price.currency).format(amount);
  } catch (_) {
    return '${price.amount} ${price.currency}';
  }
}

/// What a subscription has to say for itself, or null when it has nothing
/// that needs saying.
(String, bool)? subscriptionLine(CloudAccount account) {
  final plan = account.subscription;
  if (plan == null) return null;
  if (plan.status == 'past_due') return (l10n.proPastDue, true);
  if (plan.ends case final ends?) return (l10n.proEnds(writtenDate(ends)), false);
  if (plan.renews case final renews?) {
    return (l10n.proRenews(writtenDate(renews)), false);
  }
  return null;
}

class _ProWindow extends StatefulWidget {
  final LumitUiState ui;
  final ProFeature? focus;
  final VoidCallback close;
  const _ProWindow({required this.ui, this.focus, required this.close});

  @override
  State<_ProWindow> createState() => _ProWindowState();
}

class _ProWindowState extends State<_ProWindow>
    with TickerProviderStateMixin, WidgetsBindingObserver {
  bool _yearly = true;
  bool _busy = false, _waiting = false;
  String? _error;

  /// Whether the account had Pro when the window opened. If it did not and
  /// now does, that happened here, and the window says thank you for it.
  late final bool _hadPro;

  late final AnimationController _arrive = AnimationController(
      vsync: this, duration: const Duration(milliseconds: 900));

  late final AnimationController _time = AnimationController(
      vsync: this,
      value: 2.2,
      upperBound: 3600,
      duration: const Duration(hours: 1));
  late final AnimationController _appear = AnimationController(
      vsync: this, value: 1, duration: const Duration(milliseconds: 1400));
  bool _moving = false;
  final _buyBox = GlobalKey();
  final _wave = GlobalKey<WaveHostState>();

  AccountState get _account => widget.ui.account;

  @override
  void initState() {
    super.initState();
    _hadPro = _account.pro;
    WidgetsBinding.instance.addObserver(this);
    _account.addListener(_changed);
    unawaited(_account.loadConfig());
    if (_account.signedIn) unawaited(_account.refreshAccount());
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _account.removeListener(_changed);
    _arrive.dispose();
    _time.dispose();
    _appear.dispose();
    super.dispose();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _move();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) => _move();

  void _move() {
    final front = switch (WidgetsBinding.instance.lifecycleState) {
      null || AppLifecycleState.resumed => true,
      _ => false,
    };
    final moving = loops(context) && front;
    if (moving == _moving) return;
    _moving = moving;
    if (!moving) return _time.stop();
    if (_time.value == 2.2) {
      _time.value = 0;
      _appear.forward(from: 0);
    }
    _time.forward();
  }

  void _changed() {
    if (!mounted) return;
    if (_account.pro && !_hadPro && _arrive.status == AnimationStatus.dismissed) {
      final still =
          ThemeScope.of(context).animationLevel == AnimationLevel.none;
      still ? _arrive.value = 1 : _arrive.forward();
      _waiting = false;
    }
    setState(() {});
  }

  Future<void> _buy() async {
    if (!_account.signedIn) {
      if (!await showSignIn(context) || !mounted) return;
      // Signing in may have been all it took: an account that already has
      // Pro, or Pro being free for now.
      if (_account.pro) return;
    }
    await WidgetsBinding.instance.endOfFrame;
    if (!mounted) return;
    final from = boxRect(_buyBox.currentContext?.findRenderObject());
    final held =
        (from == null ? null : _wave.currentState?.start(from)) ??
            Duration.zero;
    setState(() {
      _busy = _waiting = true;
      _error = null;
    });
    final shown = Future<void>.delayed(held);
    try {
      final String url;
      try {
        url = await proCheckoutUrl(_account, yearly: _yearly);
      } finally {
        await shown;
      }
      if (!mounted || !_waiting) return;
      if (!await openExternalLink(url)) {
        throw const CloudError('no_browser');
      }
      unawaited(_account.awaitPro().then((_) {
        if (mounted) setState(() => _waiting = false);
      }));
    } on CloudError catch (e) {
      if (mounted) {
        setState(() {
          _waiting = false;
          _error = cloudErrorText(e);
        });
      }
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final account = _account.account;
    final config = _account.config;
    final pro = account?.pro ?? false;
    final focus = widget.focus;
    final features = [
      if (focus != null) focus,
      for (final feature in ProFeature.values)
        if (feature != focus &&
            (feature != ProFeature.portfolio ||
                (widget.ui.account.config?.portfolio ?? false)))
          feature,
    ];
    final lead = pro || focus == null || !focus.pictured ? null : focus;
    final pictured = [
      for (final feature in features)
        if (feature.pictured && feature != lead) feature,
    ];
    final plain = [
      for (final feature in features)
        if (!feature.pictured && (pro || feature != focus)) feature,
    ];
    Widget cell(ProFeature feature) => Expanded(
          child: _Rise(
            index: features.indexOf(feature),
            child: _Cell(
              feature: feature,
              time: _time,
              appear: _appear,
              on: pro,
              slim: lead != null,
            ),
          ),
        );
    return DialogFrame(
      width: _width,
      wave: _wave,
      children: [
        dialogTitleBar(
          t,
          title: l10n.proTitle,
          onClose: widget.close,
          keyPrefix: 'pro',
        ),
        Flexible(
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                ProHero(
                  key: focus == null
                      ? null
                      : ValueKey<String>('pro-focus-${focus.name}'),
                  arrive: _arrive,
                  time: _time,
                  headline: pro && !_hadPro
                      ? l10n.proThanksHeadline
                      : focus?.title ?? l10n.proHeadline,
                  lead: pro && account!.preview
                      ? l10n.proPreviewNote
                      : pro
                          ? null
                          : focus?.body,
                  pro: pro,
                  preview: pro ? account!.preview : (config?.preview ?? false),
                ),
                Padding(
                  padding: EdgeInsets.fromLTRB(18, 14, 18, pro ? 10 : 18),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (!pro && widget.ui.profiles.proLapsed) ...[
                        Container(
                          key: const ValueKey('pro-ended'),
                          padding: const EdgeInsets.fromLTRB(12, 9, 9, 9),
                          decoration: BoxDecoration(
                            color: t.m.wash,
                            borderRadius: BorderRadius.circular(t.m.rMd),
                            border:
                                Border.all(color: t.m.line, width: t.m.edge),
                          ),
                          child: Row(
                            children: [
                              glyph.LumitIcon(LumitIcons.missing,
                                  size: 12, colour: t.warning),
                              const SizedBox(width: 8),
                              Expanded(
                                child: Text(proEndedWords,
                                    style: t.small.copyWith(
                                        color: t.textPrimary, height: 1.4)),
                              ),
                              const SizedBox(width: 10),
                              HouseButton(
                                key: const ValueKey('pro-ended-files'),
                                small: true,
                                padding:
                                    const EdgeInsets.symmetric(horizontal: 10),
                                onPressed: () =>
                                    unawaited(showBackups(context)),
                                child: Text(l10n.backupMenuOpen,
                                    style:
                                        t.small.copyWith(color: t.textPrimary)),
                              ),
                            ],
                          ),
                        ),
                        const SizedBox(height: 14),
                      ],
                      if (lead != null) ...[
                        _Rise(
                          index: 0,
                          child: _Well(
                            height: 132,
                            lit: true,
                            child:
                                ProPicture(lead, loop: _time, arrive: _appear),
                          ),
                        ),
                        const SizedBox(height: 14),
                      ],
                      for (var i = 0;
                          i < pictured.length;
                          i += lead == null ? 2 : 3) ...[
                        if (i > 0) const SizedBox(height: 14),
                        Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            for (final (n, feature) in pictured
                                .skip(i)
                                .take(lead == null ? 2 : 3)
                                .indexed) ...[
                              if (n > 0) const SizedBox(width: 12),
                              cell(feature),
                            ],
                          ],
                        ),
                      ],
                      const SizedBox(height: 8),
                      for (final feature in plain)
                        _Rise(
                          index: features.indexOf(feature),
                          child: _Feature(
                            mark: feature.mark,
                            title: feature.title,
                            body: feature.body,
                            on: pro,
                            ruled: feature != plain.first,
                          ),
                        ),
                      if (!pro) ...[
                        const SizedBox(height: 12),
                        if (_waiting)
                          Stack(
                            alignment: Alignment.center,
                            fit: StackFit.passthrough,
                            children: [
                              Visibility.maintain(
                                visible: false,
                                child: Column(
                                  mainAxisSize: MainAxisSize.min,
                                  crossAxisAlignment:
                                      CrossAxisAlignment.stretch,
                                  children: _foot(t, account, config),
                                ),
                              ),
                              Row(
                                mainAxisAlignment: MainAxisAlignment.center,
                                children: [
                                  const SizedBox(
                                      width: 20, height: 20, child: SyncRing()),
                                  const SizedBox(width: 10),
                                  Flexible(
                                    child: Text(l10n.proWaiting,
                                        style: t.small.copyWith(
                                            color: t.textSecondary,
                                            height: 1.4)),
                                  ),
                                ],
                              ),
                            ],
                          )
                        else
                          ..._foot(t, account, config),
                      ],
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),
        if (pro) _proFooter(t, account!),
      ],
    );
  }

  Widget _proFooter(LumitTheme t, CloudAccount account) {
    final line = subscriptionLine(account);
    return dialogFooter(
      t,
      keyPrefix: 'pro',
      summary: account.onIphone ? l10n.proManagedOnIphone : line?.$1 ?? '',
      actions: [
        if (!account.onIphone && account.subscription != null)
          questionPlain('pro-manage', l10n.proManage,
              () => unawaited(openSubscriptionPage(
                  context.read<LumitState>(), _account))),
        questionFilled('pro-done', l10n.proClose, widget.close),
      ],
    );
  }

  List<Widget> _foot(LumitTheme t, CloudAccount? account, CloudConfig? config) {
    Widget note(String words, {bool warning = false}) => Text(
          words,
          textAlign: TextAlign.center,
          style: t.small.copyWith(
              color: warning ? t.warning : t.textSecondary, height: 1.4),
        );
    Widget action(String id, String label, VoidCallback? onPressed,
            {bool primary = true}) =>
        SizedBox(
          key: id == 'buy' ? _buyBox : null,
          height: 30,
          child: HouseButton(
            key: ValueKey<String>('pro-$id'),
            primary: primary,
            onPressed: onPressed,
            child: Text(label),
          ),
        );

    final preview = config?.preview ?? false;
    final onSale = config?.billing ?? false;
    return [
      if (onSale && config?.monthly != null && config?.yearly != null) ...[
        Row(
          children: [
            Expanded(
              child: _Plan(
                id: 'monthly',
                name: l10n.proMonthly,
                price: writtenPrice(config!.monthly!),
                per: l10n.proPerMonth,
                chosen: !_yearly,
                onPick: () => setState(() => _yearly = false),
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _Plan(
                id: 'yearly',
                name: l10n.proYearly,
                price: writtenPrice(config.yearly!),
                per: l10n.proPerYear,
                saving: _saving(config.monthly!, config.yearly!),
                chosen: _yearly,
                onPick: () => setState(() => _yearly = true),
              ),
            ),
          ],
        ),
        const SizedBox(height: 14),
      ],
      if (preview)
        action(
            'buy',
            l10n.proSignInPreview,
            () => unawaited(showSignIn(context)))
      else if (onSale)
        action(
            'buy',
            account == null ? l10n.proSignInFirst : l10n.proBuy,
            _busy ? null : () => unawaited(_buy()))
      else
        note(config == null ? l10n.signInErrorOffline : l10n.proNotOnSale,
            warning: config == null),
      if (!preview &&
          onSale &&
          config?.monthly != null &&
          config?.yearly != null) ...[
        const SizedBox(height: 8),
        Text(
            _yearly
                ? l10n.proRenewsYearly(writtenPrice(config!.yearly!))
                : l10n.proRenewsMonthly(writtenPrice(config!.monthly!)),
            key: const ValueKey('pro-renews'),
            textAlign: TextAlign.center,
            style: t.caption.copyWith(color: t.textMuted, height: 1.4)),
      ],
      if (_error case final error?) ...[
        const SizedBox(height: 10),
        note(error, warning: true),
      ],
      if (preview) ...[
        const SizedBox(height: 12),
        Text(l10n.proPreviewNote,
            textAlign: TextAlign.center,
            style: t.caption.copyWith(color: t.textMuted, height: 1.4)),
      ],
    ];
  }

  /// How much less a year costs than twelve months, as a whole percentage,
  /// or null when it does not.
  int? _saving(CloudPrice monthly, CloudPrice yearly) {
    final month = double.tryParse(monthly.amount);
    final year = double.tryParse(yearly.amount);
    if (month == null || year == null || month <= 0) return null;
    final saved = (1 - year / (month * 12)) * 100;
    return saved >= 1 ? saved.round() : null;
  }
}

class ProHero extends StatelessWidget {
  final Animation<double> arrive;
  final Animation<double> time;
  final String headline;

  final String? lead;
  final bool pro, preview;

  const ProHero({
    super.key,
    this.arrive = kAlwaysDismissedAnimation,
    this.time = kAlwaysDismissedAnimation,
    required this.headline,
    this.lead,
    this.pro = false,
    this.preview = false,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DecoratedBox(
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: t.m.line, width: t.m.edge)),
      ),
      child: ClipRect(
        child: Stack(
          children: [
            Positioned.fill(
              child: AnimatedBuilder(
                animation: arrive,
                builder: (context, _) {
                  final lift = math.sin(arrive.value * math.pi);
                  return Wave.ready
                      ? ProBand(
                          run: time,
                          strength: 0.62 + 0.38 * lift + (pro ? 0.1 : 0))
                      : CustomPaint(
                          painter: ProWashPainter(t.m.overlay,
                              0.16 + 0.20 * lift + (pro ? 0.06 : 0)),
                        );
                },
              ),
            ),
            Padding(
              padding: const EdgeInsets.fromLTRB(22, 40, 22, 18),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Row(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      LumitWordmark(height: 20, ground: t.m.overlay),
                      const SizedBox(width: 8),
                      ProBadge(preview: preview),
                    ],
                  ),
                  const SizedBox(height: 14),
                  AnimatedSwitcher(
                    duration: ThemeScope.of(context).motion.swap.duration,
                    reverseDuration: Duration.zero,
                    child: Text(
                      headline,
                      key: ValueKey<String>(headline),
                      textAlign: TextAlign.center,
                      style: t.heading.copyWith(fontSize: 20, height: 1.2),
                    ),
                  ),
                  if (lead case final lead?) ...[
                    const SizedBox(height: 6),
                    Text(
                      lead,
                      key: const ValueKey('pro-lead'),
                      textAlign: TextAlign.center,
                      style:
                          t.body.copyWith(color: t.textSecondary, height: 1.45),
                    ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class ProWashPainter extends CustomPainter {
  final Color ground;
  final double strength;
  const ProWashPainter(this.ground, this.strength);

  @override
  void paint(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    canvas.drawRect(box, Paint()..color = ground);
    void light(Alignment at, Color colour) {
      canvas.drawRect(
        box,
        Paint()
          ..shader = RadialGradient(
            center: at,
            radius: 0.9,
            colors: [
              colour.withValues(alpha: strength.clamp(0.0, 1.0)),
              colour.withValues(alpha: 0),
            ],
          ).createShader(box),
      );
    }

    light(const Alignment(-0.9, -1.4), brandProSweep.first);
    light(const Alignment(0.9, -1.4), brandProSweep.last);
  }

  @override
  bool shouldRepaint(ProWashPainter old) =>
      old.strength != strength || old.ground != ground;
}

class _Well extends StatelessWidget {
  final double height;
  final bool lit;
  final Widget child;
  const _Well({required this.height, this.lit = false, required this.child});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final radius = BorderRadius.circular(t.m.rMd);
    return Container(
      height: height,
      padding: const EdgeInsets.all(1),
      decoration: BoxDecoration(
        borderRadius: radius,
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: lit ? brandProSweep : [t.m.wellLine, t.m.wellLine],
        ),
      ),
      child: Container(
        clipBehavior: Clip.antiAlias,
        decoration: BoxDecoration(color: t.m.sunk, borderRadius: radius),
        child: child,
      ),
    );
  }
}

class _Cell extends StatelessWidget {
  final ProFeature feature;
  final Animation<double> time, appear;
  final bool on, slim;

  const _Cell({
    required this.feature,
    required this.time,
    required this.appear,
    required this.on,
    required this.slim,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Well(
          height: slim ? 78 : 96,
          child: ProPicture(feature, loop: time, arrive: appear),
        ),
        const SizedBox(height: 8),
        Row(
          children: [
            Expanded(
              child: Text(feature.title,
                  style: t.bodyStrong.copyWith(color: t.textPrimary)),
            ),
            if (on)
              glyph.LumitIcon(LumitIcons.tick, size: 14, colour: t.textPrimary),
          ],
        ),
        const SizedBox(height: 2),
        Text(feature.body,
            style: t.small.copyWith(color: t.textSecondary, height: 1.4)),
      ],
    );
  }
}

class _Rise extends StatelessWidget {
  final int index;
  final Widget child;
  const _Rise({required this.index, required this.child});

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    if (!motion.carries || motion.revealRise == 0) return child;
    final wait = index * 45;
    return TweenAnimationBuilder<double>(
      tween: Tween(begin: 0, end: 1),
      duration: Duration(milliseconds: 260 + wait),
      curve: Interval(wait / (260 + wait), 1, curve: motion.reveal.curve),
      builder: (context, shown, child) => Opacity(
        opacity: shown,
        child: Transform.translate(
            offset: Offset(0, (1 - shown) * motion.revealRise), child: child),
      ),
      child: child,
    );
  }
}

class _Feature extends StatelessWidget {
  final String mark, title, body;

  final bool on, ruled;

  const _Feature({
    required this.mark,
    required this.title,
    required this.body,
    required this.on,
    required this.ruled,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Container(
      padding: const EdgeInsets.symmetric(vertical: 8),
      decoration: ruled
          ? BoxDecoration(
              border: Border(top: BorderSide(color: t.m.line, width: t.m.edge)))
          : null,
      child: Row(
        children: [
          Container(
            width: 28,
            height: 28,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(t.m.rSm),
              color: t.m.fill,
            ),
            child: ShaderMask(
              blendMode: BlendMode.srcIn,
              shaderCallback: (bounds) => proSweep.createShader(bounds),
              child: glyph.LumitIcon(mark, size: 18, colour: t.textPrimary),
            ),
          ),
          const SizedBox(width: 12),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: t.bodyStrong.copyWith(color: t.textPrimary)),
                const SizedBox(height: 2),
                Text(body,
                    style:
                        t.small.copyWith(color: t.textSecondary, height: 1.4)),
              ],
            ),
          ),
          if (on) ...[
            const SizedBox(width: 10),
            glyph.LumitIcon(LumitIcons.tick, size: 14, colour: t.textPrimary),
          ],
        ],
      ),
    );
  }
}

class _Plan extends StatefulWidget {
  final String id, name, price, per;
  final int? saving;
  final bool chosen;
  final VoidCallback onPick;

  const _Plan({
    required this.id,
    required this.name,
    required this.price,
    required this.per,
    this.saving,
    required this.chosen,
    required this.onPick,
  });

  @override
  State<_Plan> createState() => _PlanState();
}

class _PlanState extends State<_Plan> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final radius = BorderRadius.circular(t.m.rMd);
    final edge = widget.chosen
        ? brandProSweep
        : [
            for (final _ in brandProSweep)
              _hover ? t.hairlineStrong : t.hairline,
          ];
    final step = _hover ? scope.motion.hoverIn : scope.motion.hoverOut;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        key: ValueKey<String>('pro-plan-${widget.id}'),
        behavior: HitTestBehavior.opaque,
        onTap: widget.onPick,
        child: AnimatedContainer(
          duration: step.duration,
          curve: step.curve,
          padding: const EdgeInsets.all(1),
          decoration: BoxDecoration(
            borderRadius: radius,
            gradient: LinearGradient(
              begin: Alignment.topLeft,
              end: Alignment.bottomRight,
              colors: edge,
            ),
          ),
          child: Container(
            padding: const EdgeInsets.fromLTRB(12, 10, 12, 11),
            decoration: BoxDecoration(
              borderRadius: radius,
              color: widget.chosen ? t.m.over(t.m.panel, 0.05) : t.m.panel,
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Text(widget.name,
                        style: widget.chosen ? t.kickerOn : t.kicker),
                    const Spacer(),
                    if (widget.saving case final saving?)
                      Text(l10n.proSaving(saving),
                          style: t.caption.copyWith(color: t.textSecondary)),
                  ],
                ),
                const SizedBox(height: 8),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.baseline,
                  textBaseline: TextBaseline.alphabetic,
                  children: [
                    Text(widget.price,
                        style: t.heading.copyWith(fontSize: 18, height: 1)),
                    const SizedBox(width: 5),
                    Flexible(
                      child: Text(widget.per,
                          style: t.small.copyWith(color: t.textMuted),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis),
                    ),
                  ],
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
