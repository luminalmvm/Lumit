import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart';
import '../state/account.dart';
import '../state/external_links.dart';
import '../state/library.dart' show LibraryStatus;
import '../state/profiles.dart';
import '../theme/brand.dart';
import '../theme/style_sheet.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/pro_button.dart';
import 'library_parts.dart';
import 'library_window.dart' show showLibrary;
import 'portfolio_window.dart' show portfolioOffered, showPortfolio;
import 'pro_window.dart';
import 'settings_window_frb.dart';
import 'sign_in_window.dart';
import 'splash_pro_badge.dart' show paintProPlate;

const double profileCardWidth = 288;

String profileName(Profile profile) =>
    profile.name.trim().isEmpty ? l10n.profileUnnamed : profile.name.trim();

const LinearGradient proSweep = LinearGradient(
  begin: Alignment.topLeft,
  end: Alignment.bottomRight,
  colors: brandProSweep,
);

Widget proSwept(Widget child) => ShaderMask(
      blendMode: BlendMode.srcIn,
      shaderCallback: (bounds) => proSweep.createShader(bounds),
      child: child,
    );

Gradient _proRound(LumitTheme t, [double turn = 0]) {
  final dark = t.mode == ThemeMode2.dark;
  final jade = dark ? brandKeyJade : Color.lerp(brandKeyJade, brandKeyBlue, 0.15)!;
  final blue = dark ? brandKeyBlueLight : Color.lerp(brandKeyBlueLight, brandKeyBlue, 0.45)!;
  final dim = Color.lerp(t.hairlineStrong, brandKeyBlueLight, 0.35)!;
  return SweepGradient(
    transform: GradientRotation((turn + 0.3) * 2 * math.pi),
    colors: [jade, jade, dim, blue, blue, dim, jade],
    stops: const [0, 0.06, 0.26, 0.44, 0.56, 0.76, 1],
  );
}

class ProfileAvatar extends StatelessWidget {
  final Profile profile;
  final double size;
  final bool pro;

  final bool turning;

  const ProfileAvatar(this.profile,
      {super.key, required this.size, this.pro = false, this.turning = false});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final tint = t.personColour(profile.colour);
    final picture = profile.account?.avatar;
    final ring = pro ? math.max(1.5, size / 18) : 0.0;
    final inner = size - ring * 4;
    final called = profileName(profile);
    final initial = Container(
      width: inner,
      height: inner,
      alignment: Alignment.center,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: Color.alphaBlend(tint.withValues(alpha: 0.28), t.surface3),
        border: Border.all(color: tint.withValues(alpha: 0.6)),
      ),
      child: Text(
        String.fromCharCode(called.runes.first).toUpperCase(),
        style: t.bodyStrong.copyWith(
          color: t.textPrimary,
          fontSize: inner * 0.46,
          height: 1,
        ),
      ),
    );
    final face = picture == null
        ? initial
        : ClipOval(
            child: Image.network(
              picture,
              width: inner,
              height: inner,
              fit: BoxFit.cover,
              errorBuilder: (_, __, ___) => initial,
              frameBuilder: (_, child, frame, __) =>
                  frame == null ? initial : child,
            ),
          );
    final centred = SizedBox(width: size, height: size, child: Center(child: face));
    return pro ? _ProRing(width: ring, turning: turning, child: centred) : centred;
  }
}

class _ProRing extends StatefulWidget {
  final double width;
  final bool turning;
  final Widget child;
  const _ProRing(
      {required this.width, required this.turning, required this.child});

  @override
  State<_ProRing> createState() => _ProRingState();
}

class _ProRingState extends State<_ProRing>
    with SingleTickerProviderStateMixin {
  late final AnimationController _turn = AnimationController(
      vsync: this, duration: const Duration(milliseconds: 2600));

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _run();
  }

  @override
  void didUpdateWidget(_ProRing old) {
    super.didUpdateWidget(old);
    _run();
  }

  void _run() {
    if (!loops(context)) {
      _turn.value = 0;
    } else if (widget.turning) {
      if (!_turn.isAnimating) _turn.repeat();
    } else if (_turn.isAnimating) {
      _turn.animateTo(1);
    }
  }

  @override
  void dispose() {
    _turn.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => CustomPaint(
        painter:
            _ProRingPainter(ThemeScope.of(context).theme, widget.width, _turn),
        child: widget.child,
      );
}

class _ProRingPainter extends CustomPainter {
  final LumitTheme t;
  final double width;
  final Animation<double> turn;
  _ProRingPainter(this.t, this.width, this.turn) : super(repaint: turn);

  @override
  void paint(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    final Gradient ink = size.width < 24 ? proSweep : _proRound(t, turn.value);
    final pen = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = width
      ..shader = ink.createShader(box);
    final ring = box.deflate(width / 2);
    if (size.width >= 24 && !StyleSheet.solid && t.mode == ThemeMode2.dark) {
      canvas.drawOval(
          ring,
          Paint()
            ..style = PaintingStyle.stroke
            ..strokeWidth = width
            ..shader = pen.shader
            ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 3));
    }
    canvas.drawOval(ring, pen);
  }

  @override
  bool shouldRepaint(_ProRingPainter old) =>
      old.t != t || old.width != width || old.turn != turn;
}

class ProBadge extends StatefulWidget {
  final bool preview, open, glint;
  const ProBadge(
      {super.key, this.preview = false, this.open = false, this.glint = false});

  @override
  State<ProBadge> createState() => _ProBadgeState();
}

class _ProBadgeState extends State<ProBadge>
    with SingleTickerProviderStateMixin {
  late final AnimationController _pass = AnimationController(
      vsync: this, duration: const Duration(milliseconds: 1350));
  bool _met = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!_met) _shine();
    _met = true;
  }

  @override
  void didUpdateWidget(ProBadge old) {
    super.didUpdateWidget(old);
    if (old.open && !widget.open) _shine();
  }

  void _shine() {
    if (widget.glint && !widget.open && loops(context)) _pass.forward(from: 0);
  }

  @override
  void dispose() {
    _pass.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return CustomPaint(
      painter: _BadgePainter(
        t,
        widget.open,
        t.tokens.rAction == 0 ? 0 : math.max(3, t.tokens.rSm),
        CurvedAnimation(
            parent: _pass,
            curve: const Interval(0.18, 1, curve: Curves.easeInOutCubic)),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        child: Text(
          (widget.preview ? l10n.proPreviewTag : l10n.proTag).toUpperCase(),
          style: t.kicker.copyWith(
              color: widget.open ? t.textSecondary : brandWordmarkInk,
              fontWeight: widget.open ? null : FontWeight.w600,
              height: 1.2),
        ),
      ),
    );
  }
}

class _BadgePainter extends CustomPainter {
  final LumitTheme t;
  final bool open;
  final double radius;
  final Animation<double> pass;
  _BadgePainter(this.t, this.open, this.radius, this.pass)
      : super(repaint: pass);

  @override
  void paint(Canvas canvas, Size size) {
    final box = Offset.zero & size;
    if (!open) {
      return paintProPlate(canvas, box, radius,
          pass: pass.value,
          glow: !StyleSheet.solid && t.mode == ThemeMode2.dark);
    }
    canvas.drawRRect(
        RRect.fromRectAndRadius(box.deflate(0.5), Radius.circular(radius)),
        Paint()
          ..style = PaintingStyle.stroke
          ..shader = _proRound(t).createShader(box));
  }

  @override
  bool shouldRepaint(_BadgePainter old) =>
      old.t != t || old.open != open || old.radius != radius;
}

class ProfileChip extends StatefulWidget {
  const ProfileChip({super.key});

  @override
  State<ProfileChip> createState() => _ProfileChipState();
}

class _ProfileChipState extends State<ProfileChip> {
  bool _open = false;

  Future<void> _show(LumitUiState ui) async {
    final box = context.findRenderObject()! as RenderBox;
    setState(() => _open = true);
    unawaited(ui.account.loadFriends());
    // Anchored at the button's own corner. The card is taller than the room
    // under that, so the popup's own placing lifts it clear of the window's
    // edge, and the gap it carries under itself stands it off the strip.
    await showLumitPopup<void>(
      context: context,
      position: lineAnchor(box),
      builder: (close) => Padding(
        padding: EdgeInsets.only(bottom: box.size.height + 10),
        child: _ProfileCard(ui: ui, close: () => close(null), host: context),
      ),
    );
    if (mounted) setState(() => _open = false);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = context.read<LumitUiState>();
    return ListenableBuilder(
      listenable: Listenable.merge([ui.profiles, ui.account]),
      builder: (context, _) {
        final profile = ui.profiles.current;
        final account = ui.account.account;
        // The name only once there is one: the stand-in for a profile with
        // none is for the card, where it has a line to sit under.
        final named = profile.name.trim().isNotEmpty;
        return LumitTooltip(
          message: l10n.profileButtonTip,
          child: HouseButton(
            key: const ValueKey('status-profile'),
            frameless: true,
            small: true,
            active: _open,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            onPressed: () => _show(ui),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                ProfileAvatar(profile, size: 14, pro: account?.pro ?? false),
                if (named) ...[
                  const SizedBox(width: 6),
                  ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 120),
                    child: Text(profile.name.trim(),
                        style: t.small.copyWith(color: t.textPrimary),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis),
                  ),
                ],
              ],
            ),
          ),
        );
      },
    );
  }
}

class _ProfileCard extends StatelessWidget {
  final LumitUiState ui;
  final VoidCallback close;

  /// A context that outlives the card, for the windows its rows open once
  /// the card itself has gone.
  final BuildContext host;

  const _ProfileCard(
      {required this.ui, required this.close, required this.host});

  void _leave(void Function(BuildContext context) then) {
    close();
    if (host.mounted) then(host);
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    return ListenableBuilder(
      listenable: Listenable.merge([ui.profiles, ui.account]),
      builder: (context, _) {
        final profiles = ui.profiles;
        final account = ui.account.account;
        final rule = Container(
          height: 1,
          margin: const EdgeInsets.symmetric(vertical: 4),
          color: t.hairline,
        );
        return FloatSurface(
          width: profileCardWidth,
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: 4),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                _who(t, profiles.current, account),
                Padding(
                  padding: const EdgeInsets.fromLTRB(10, 2, 10, 6),
                  child: account?.pro ?? false
                      ? _SyncLine(
                          ui: ui,
                          onOpen: (conflicts) => _leave((context) =>
                              showLibrary(context, conflicts: conflicts)))
                      : _ProInvite(onSee: () => _leave(showProWindow)),
                ),
                rule,
                Padding(
                  padding: const EdgeInsets.fromLTRB(10, 4, 10, 2),
                  child: Text(l10n.profileProfiles, style: t.kicker),
                ),
                for (final profile in profiles.all)
                  MenuRow(
                    key: ValueKey<String>('profile-row-${profile.id}'),
                    onPressed: () {
                      close();
                      unawaited(profiles.switchTo(profile));
                    },
                    child: Row(
                      children: [
                        ProfileAvatar(profile,
                            size: 16, pro: profile.account?.pro ?? false),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Text(profileName(profile),
                              maxLines: 1, overflow: TextOverflow.ellipsis),
                        ),
                        MenuTick(profile == profiles.current),
                      ],
                    ),
                  ),
                MenuRow(
                  key: const ValueKey('profile-add'),
                  onPressed: () => _leave((context) async {
                    final name = await askProfileName(context,
                        title: l10n.profileAddTitle,
                        confirm: l10n.profileAddConfirm);
                    if (name == null) return;
                    await profiles.switchTo(profiles.add(name));
                  }),
                  child: Text(l10n.profileAdd,
                      style: t.bodyPrimary.copyWith(color: t.textSecondary)),
                ),
                rule,
                // Friends are on the Account page, and how many are waiting
                // for an answer is said here, where it is seen.
                if (account != null)
                  MenuRow(
                    key: const ValueKey('profile-friends'),
                    onPressed: () => _leave((context) => showSettingsWindowFrb(
                        context,
                        initialPage: SettingsPage.account)),
                    child: Row(
                      children: [
                        Expanded(child: Text(l10n.settingsFriends)),
                        if (ui.account.friends.asked.isNotEmpty)
                          Text('${ui.account.friends.asked.length}',
                              key: const ValueKey('profile-friends-asked'),
                              style: t.small.copyWith(
                                  color: t.textPrimary,
                                  fontWeight: FontWeight.w500)),
                      ],
                    ),
                  ),
                if (account != null && portfolioOffered(ui.account))
                  MenuRow(
                    key: const ValueKey('profile-portfolio'),
                    onPressed: () => _leave(showPortfolio),
                    child: Row(
                      children: [
                        Expanded(child: Text(l10n.portfolioTitle)),
                        if (account.portfolio
                            case (visible: 'public', address: final String a, removedAt: _, offline: _))
                          Flexible(
                            child: Text(a.replaceFirst(RegExp(r'^https?://'), ''),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: t.mono
                                    .copyWith(fontSize: 10, color: t.textMuted)),
                          ),
                      ],
                    ),
                  ),
                MenuRow(
                  key: const ValueKey('profile-settings'),
                  onPressed: () => _leave((context) => showSettingsWindowFrb(
                      context,
                      initialPage: SettingsPage.account)),
                  child: Text(l10n.profileAccountSettings),
                ),
                if (account == null)
                  MenuRow(
                    key: const ValueKey('profile-sign-in'),
                    onPressed: () => _leave(showSignIn),
                    child: Text(l10n.profileSignIn),
                  )
                else ...[
                  if (account.subscription != null && !account.onIphone)
                    MenuRow(
                      key: const ValueKey('profile-manage'),
                      onPressed: () {
                        final app = context.read<LumitState>();
                        close();
                        unawaited(openSubscriptionPage(app, ui.account));
                      },
                      child: Text(l10n.proManage),
                    ),
                  MenuRow(
                    key: const ValueKey('profile-sign-out'),
                    onPressed: () {
                      close();
                      unawaited(ui.account.signOut());
                    },
                    child: Text(l10n.profileSignOut),
                  ),
                ],
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _who(LumitTheme t, Profile profile, CloudAccount? account) => Padding(
        padding: const EdgeInsets.fromLTRB(10, 8, 10, 8),
        child: Row(
          children: [
            ProfileAvatar(profile,
                size: 36,
                pro: account?.pro ?? false,
                turning: ui.profiles.status == SyncStatus.syncing),
            const SizedBox(width: 10),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    children: [
                      Flexible(
                        child: Text(profileName(profile),
                            style: t.bodyStrong.copyWith(
                                color: t.textPrimary, fontSize: 13),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis),
                      ),
                      if (account?.pro ?? false) ...[
                        const SizedBox(width: 6),
                        ProBadge(preview: account!.preview, glint: true),
                      ],
                    ],
                  ),
                  const SizedBox(height: 2),
                  Text(account?.email ?? l10n.profileLocal,
                      style: t.small.copyWith(color: t.textMuted),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis),
                ],
              ),
            ),
          ],
        ),
      );
}

Future<void> openSubscriptionPage(LumitState app, AccountState account) async {
  try {
    if (await openExternalLink(await account.portalUrl())) return;
    app.postNotice(l10n.signInErrorBrowser, error: true);
  } on CloudError catch (e) {
    app.postNotice(cloudErrorText(e), error: true);
  }
}

class _ProInvite extends StatelessWidget {
  final VoidCallback onSee;
  const _ProInvite({required this.onSee});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return ProButton(
      key: const ValueKey('profile-pro'),
      onPressed: onSee,
      radius: t.m.rMd,
      face: Color.lerp(t.m.panel, t.m.raised, 0.45),
      padding: const EdgeInsets.fromLTRB(11, 9, 11, 10),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              Text(l10n.proCardTitle),
              const Spacer(),
              Text(l10n.proCardAction,
                  style: t.small.copyWith(color: t.textSecondary)),
            ],
          ),
          const SizedBox(height: 3),
          Text(l10n.proCardLine,
              style: t.small.copyWith(color: t.textSecondary)),
        ],
      ),
    );
  }
}

/// What a person with Pro sees in its place: whether their settings and
/// their library are in step, and a ring that turns while they are being
/// brought there. The library speaks first when it needs the person or is
/// waiting offline, since that is the news. A press opens the Library.
class _SyncLine extends StatelessWidget {
  final LumitUiState ui;

  /// Opens the Library, on Needs you when that is what the line says.
  final void Function(bool conflicts) onOpen;
  const _SyncLine({required this.ui, required this.onOpen});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return ListenableBuilder(
      listenable: ui.library,
      builder: (context, _) {
        final status = ui.profiles.status;
        final library = ui.library;
        final (libraryWords, tone) = libraryStatusWords(library);
        final libraryLeads = library.syncing &&
            (tone == LibraryTone.warn ||
                library.status == LibraryStatus.offline);
        final (words, colour) = libraryLeads
            ? (libraryWords, libraryToneColour(t, tone))
            : switch (status) {
                SyncStatus.syncing => (l10n.syncStatusSyncing, t.textSecondary),
                SyncStatus.failed => (l10n.libraryStatusFailed, t.warning),
                SyncStatus.off => (l10n.syncStatusOff, t.textMuted),
                SyncStatus.idle => (l10n.syncStatusSynced, t.textSecondary),
              };
        final busy = status == SyncStatus.syncing ||
            library.status == LibraryStatus.syncing;
        final well = !libraryLeads && status == SyncStatus.idle;
        return HoverFill(
          cursor: SystemMouseCursors.click,
          radius: BorderRadius.circular(t.tokens.rSm),
          child: GestureDetector(
            key: const ValueKey('profile-sync-open'),
            behavior: HitTestBehavior.opaque,
            onTap: () => onOpen(libraryLeads && library.conflicts.isNotEmpty),
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 3),
              child: Row(
                children: [
                  SizedBox(
                    width: 14,
                    height: 14,
                    child: busy || well
                        ? DoneMark(done: well, plain: true, size: 14)
                        : glyph.LumitIcon(LumitIcons.loop,
                            size: 14, colour: colour),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(words,
                        key: const ValueKey('profile-sync'),
                        style: t.small.copyWith(color: colour)),
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

/// A ring that turns while something is under way. Still, and whole, when
/// animation is switched off.
class SyncRing extends StatefulWidget {
  const SyncRing({super.key});

  @override
  State<SyncRing> createState() => _SyncRingState();
}

class _SyncRingState extends State<SyncRing>
    with SingleTickerProviderStateMixin {
  AnimationController? _turn;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // An endless turn is Full's alone, as the other busy loops are.
    if (loops(context)) {
      final turn = _turn ??= AnimationController(
        vsync: this,
        duration: const Duration(milliseconds: 900),
      );
      if (!turn.isAnimating) turn.repeat();
    } else {
      _turn?.stop();
    }
  }

  @override
  void dispose() {
    _turn?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final turn = _turn?.isAnimating == true ? _turn : null;
    final ring = CustomPaint(
      painter:
          _RingPainter(t.hairlineStrong, turn == null ? null : t.textPrimary),
    );
    return turn == null ? ring : RotationTransition(turns: turn, child: ring);
  }
}

class _RingPainter extends CustomPainter {
  static const double stroke = 1.5;

  final Color track;
  final Color? arc;

  const _RingPainter(this.track, this.arc);

  @override
  void paint(Canvas canvas, Size size) {
    final box = (Offset.zero & size).deflate(stroke / 2);
    final pen = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = stroke
      ..strokeCap = StrokeCap.round
      ..color = track;
    canvas.drawOval(box, pen);
    final arc = this.arc;
    if (arc != null) {
      canvas.drawArc(box, -math.pi / 2, math.pi * 0.6, false, pen..color = arc);
    }
  }

  @override
  bool shouldRepaint(_RingPainter old) =>
      old.track != track || old.arc != arc;
}

/// Ask what a profile is called, in a small window headed [title]. Null when
/// it was dismissed or left empty. [hint] stands in the empty field.
Future<String?> askProfileName(
  BuildContext context, {
  required String title,
  String suggested = '',
  required String confirm,
  String? hint,
}) async {
  final controller = TextEditingController(text: suggested);
  final name = await showLumitModal<String>(
    context: context,
    builder: (close) => FloatSurface(
      width: 320,
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Builder(builder: (context) {
          final t = ThemeScope.of(context).theme;
          return Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(title, style: t.bodyPrimary),
              const SizedBox(height: 10),
              HouseTextField(
                key: const ValueKey('profile-name-field'),
                controller: controller,
                width: double.infinity,
                autofocus: true,
                hint: hint ?? l10n.signInName,
                onSubmitted: close,
              ),
              const SizedBox(height: 12),
              Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  HouseButton(
                    small: true,
                    frameless: true,
                    onPressed: () => close(null),
                    child: Text(l10n.cancel),
                  ),
                  const SizedBox(width: 6),
                  HouseButton(
                    key: const ValueKey('profile-name-ok'),
                    small: true,
                    primary: true,
                    onPressed: () => close(controller.text),
                    child: Text(confirm),
                  ),
                ],
              ),
            ],
          );
        }),
      ),
    ),
  );
  controller.dispose();
  final trimmed = name?.trim();
  return (trimmed == null || trimmed.isEmpty) ? null : trimmed;
}
