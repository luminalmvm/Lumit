import 'dart:async';

import 'package:flutter/widgets.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/app_state.dart' show LumitNotice, NoticeKind;
import 'controls.dart';

class NoticeStack extends StatefulWidget {
  final List<LumitNotice> notices;
  final void Function(LumitNotice notice) onDismiss;
  final VoidCallback? onOpen;

  const NoticeStack({
    super.key,
    required this.notices,
    required this.onDismiss,
    this.onOpen,
  });

  static const double width = 300;
  static const double cardHeight = 40;
  static const double peek = 8;
  static const double gap = 8;
  static const int depth = 3;
  static const Duration quiet = Duration(seconds: 4);

  @override
  State<NoticeStack> createState() => _NoticeStackState();
}

class _Shown {
  final Object key;
  LumitNotice notice;
  int depth = 0;
  bool leaving = false;
  bool swept = false;
  Timer? life;

  _Shown(this.notice) : key = notice.slot ?? notice;
}

class _NoticeStackState extends State<NoticeStack> {
  final List<_Shown> _shown = [];
  bool _hovered = false;
  bool _focused = false;

  bool get _open => _hovered || _focused;

  Iterable<_Shown> get _live => _shown.where((s) => !s.leaving);

  @override
  void initState() {
    super.initState();
    _sync(still: true);
  }

  @override
  void didUpdateWidget(NoticeStack old) {
    super.didUpdateWidget(old);
    _sync(still: ThemeScope.of(context).motion.toastExit.isStill);
  }

  @override
  void dispose() {
    for (final s in _shown) {
      s.life?.cancel();
    }
    super.dispose();
  }

  void _sync({required bool still}) {
    final now = widget.notices.take(NoticeStack.depth).toList();
    final keys = {for (final n in now) n.slot ?? n};
    for (final s in _shown) {
      if (s.leaving || keys.contains(s.key)) continue;
      s.leaving = true;
      s.life?.cancel();
    }
    _shown.removeWhere((s) => s.leaving && (still || keys.contains(s.key)));
    for (final (depth, notice) in now.indexed) {
      final key = notice.slot ?? notice;
      var s = _shown.where((s) => s.key == key).firstOrNull;
      if (s == null) {
        _shown.add(s = _Shown(notice));
      } else if (!identical(s.notice, notice)) {
        s.notice = notice;
        s.life?.cancel();
        s.life = null;
      }
      s.depth = depth;
    }
    _time();
  }

  void _time() {
    for (final s in _live) {
      if (_open || s.notice.lasting) {
        s.life?.cancel();
        s.life = null;
      } else {
        final notice = s.notice;
        s.life ??= Timer(NoticeStack.quiet, () => widget.onDismiss(notice));
      }
    }
  }

  void _opened({bool? hovered, bool? focused}) {
    if (!mounted) return;
    setState(() {
      _hovered = hovered ?? _hovered;
      _focused = focused ?? _focused;
    });
    _time();
  }

  void _sweep(_Shown s) {
    s.swept = true;
    widget.onDismiss(s.notice);
  }

  void _act(_Shown s) {
    final notice = s.notice;
    if (!notice.sticky) _sweep(s);
    notice.onTap?.call();
  }

  @override
  Widget build(BuildContext context) {
    final motion = ThemeScope.of(context).motion;
    final open = _open;
    final live = _live.length;
    final height = live == 0
        ? 0.0
        : open
            ? live * NoticeStack.cardHeight + (live - 1) * NoticeStack.gap
            : NoticeStack.cardHeight + (live - 1) * NoticeStack.peek;
    final drawn = [..._shown]..sort((a, b) => a.leaving == b.leaving
        ? b.depth.compareTo(a.depth)
        : (a.leaving ? 1 : -1));
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onFocusChange: (has) => _opened(focused: has),
      child: MouseRegion(
        onEnter: (_) => _opened(hovered: true),
        onExit: (_) => _opened(hovered: false),
        child: SizedBox(
          key: const ValueKey('notice-stack'),
          width: NoticeStack.width,
          height: height,
          child: Stack(
            clipBehavior: Clip.none,
            children: [
              for (final s in drawn)
                AnimatedPositioned(
                  key: ObjectKey(s.key),
                  duration: motion.toast.duration,
                  curve: motion.toast.curve,
                  left: 0,
                  right: 0,
                  height: NoticeStack.cardHeight,
                  bottom: s.depth *
                      (open
                          ? NoticeStack.cardHeight + NoticeStack.gap
                          : NoticeStack.peek),
                  child: _Toast(
                    notice: s.notice,
                    scale: open ? 1 : 1 - 0.05 * s.depth,
                    read: open || s.depth == 0,
                    leaving: s.leaving,
                    swept: s.swept,
                    onGone: () => setState(() => _shown.remove(s)),
                    onDismiss: () => _sweep(s),
                    onAct: () => _act(s),
                    onOpen: s.notice.onTap != null && s.notice.action == null
                        ? () => _act(s)
                        : widget.onOpen,
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _Toast extends StatelessWidget {
  final LumitNotice notice;
  final double scale;
  final bool read;
  final bool leaving;
  final bool swept;
  final VoidCallback onGone;
  final VoidCallback onDismiss;
  final VoidCallback onAct;
  final VoidCallback? onOpen;

  const _Toast({
    required this.notice,
    required this.scale,
    required this.read,
    required this.leaving,
    required this.swept,
    required this.onGone,
    required this.onDismiss,
    required this.onAct,
    required this.onOpen,
  });

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final m = t.m;
    final motion = scope.motion;
    final working = notice.kind == NoticeKind.working;
    final card = Container(
      decoration: m.overlayBox(context),
      foregroundDecoration:
          m.part(context, 'menu').edge(BorderRadius.circular(m.rLg)),
      padding: const EdgeInsetsDirectional.only(start: 12, end: 6),
      child: MotionVisibility(
        visible: read,
        duration: motion.toast.duration,
        child: IgnorePointer(
          ignoring: !read || leaving,
          child: ExcludeFocus(
            excluding: !read || leaving,
            child: Row(
              children: [
                NoticeMark(notice.kind),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    notice.message,
                    key: const ValueKey('notice-message'),
                    style: t.bodyPrimary,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                if (notice.action case final action?) ...[
                  const SizedBox(width: 8),
                  HouseButton(
                    key: const ValueKey('notice-action'),
                    small: true,
                    primary: !working,
                    onPressed: onAct,
                    child: Text(action),
                  ),
                ],
                const SizedBox(width: 2),
                LumitTooltip(
                  message: l10n.close,
                  child: HouseButton(
                    key: const ValueKey('notice-close'),
                    small: true,
                    frameless: true,
                    padding: const EdgeInsets.symmetric(horizontal: 5),
                    onPressed: onDismiss,
                    child: LumitIcon(LumitIcons.close,
                        size: 12, colour: t.textMuted),
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
    final face = Semantics(
      container: true,
      liveRegion: true,
      label: notice.message,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: leaving ? null : onOpen,
        child: AnimatedScale(
          scale: scale,
          alignment: Alignment.topCenter,
          duration: motion.toast.duration,
          curve: motion.toast.curve,
          child: card,
        ),
      ),
    );
    if (!leaving) {
      return Entrance(
          spec: motion.toast, rise: motion.toastRise, child: face);
    }
    return TweenAnimationBuilder<double>(
      tween: Tween<double>(begin: 0, end: 1),
      duration: motion.toastExit.duration,
      curve: motion.toastExit.curve,
      onEnd: onGone,
      builder: (context, gone, child) => Transform.translate(
        offset: swept
            ? Offset(motion.toastSweep * gone, 0)
            : Offset(0, motion.toastRise / 3 * gone),
        child: EdgeReveal(progress: 1 - gone, edge: swept ? Alignment.centerLeft : Alignment.topCenter, child: child!),
      ),
      child: IgnorePointer(child: face),
    );
  }
}

class NoticeMark extends StatelessWidget {
  final NoticeKind kind;
  const NoticeMark(this.kind, {super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return SizedBox.square(
      dimension: 12,
      child: switch (kind) {
        NoticeKind.working => const DoneMark(done: false),
        NoticeKind.success => const DoneMark(arrives: true),
        _ => Center(
            child: Container(
              width: 6,
              height: 6,
              decoration: BoxDecoration(
                shape: BoxShape.circle,
                color: switch (kind) {
                  NoticeKind.error => t.error,
                  NoticeKind.warning => t.warning,
                  _ => t.textMuted,
                },
              ),
            ),
          ),
      },
    );
  }
}
