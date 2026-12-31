import 'dart:async';
import 'package:lumit_flutter/src/rust/api/routes.dart' show BridgeSidechainMonitor;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/cache.dart';
import 'package:lumit_flutter/src/rust/api/transcript.dart'
    show BridgeSpeechActivity, speechActivity, unloadSpeechModel;
import 'package:lumit_flutter/src/rust/api/shell.dart'
    show activeVideoDecoders, revealInFolder;
import 'package:lumit_flutter/state/settings.dart' show videoDecoderLabel;
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/engine_labels.dart' show engineLabel;
import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/share_marks.dart';
import 'package:lumit_flutter/src/rust/api/share.dart'
    show BridgeSharePerson;
import 'power_saving_mark.dart';
import 'package:lumit_flutter/src/rust/api/script.dart'
    show disconnectLiveProgram;

import 'activity.dart';
import 'cache_confirm_frb.dart';
import 'live_endpoint_frb.dart';
import 'menu_bar_frb.dart' show revertToSavedFrb, saveProjectFrb;
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import 'profile_chip.dart';
import 'project_history_window.dart';
import 'review_links_window.dart';
import 'settings_window_frb.dart' show SettingsPage, showSettingsWindowFrb;
import 'share_dialog_frb.dart';
import 'update_chip.dart';
import 'welcome_frb.dart' show projectDisplayName;

/// Bumped by whatever starts an export — the export dialogue, the console's
/// snapshot — so the strip knows to start polling. Without a start signal the
/// only way to notice an export is to ask the engine on a timer all session,
/// which cost the idle strip ~12 bridge calls a second for the answer "no".
final ValueNotifier<int> statusLineExportStarted = ValueNotifier<int>(0);

/// The same signal for **MAKE-PROXY**, which is background work of
/// exactly the same shape — start, poll, cancel — and so is surfaced in
/// exactly the same place rather than in a progress bar of the Project
/// panel's own.
///
/// Bumped twice per job, and by two different callers: by the Project panel
/// when it starts one, so the strip knows to begin polling, and by the strip
/// itself when the job stops running, so the panel re-reads the item that just
/// gained a proxy. One notifier rather than two, because "the proxy job moved"
/// is the only thing either side is asking about.
final ValueNotifier<int> proxyJobChanged = ValueNotifier<int>(0);

/// A bar in Pro's sweep for a job on another computer, whose readings come
/// at the room's pace, about one a second. The fill runs to each over that
/// second, so it moves on steadily rather than in steps. Where motion is
/// turned off it goes straight there.
Widget roomPacedBar(double fraction, {double height = 4}) => Builder(
      builder: (context) => TweenAnimationBuilder<double>(
        tween: Tween<double>(end: fraction.clamp(0.0, 1.0)),
        duration: ThemeScope.of(context).motion.mark.isStill
            ? Duration.zero
            : const Duration(seconds: 1),
        builder: (context, shown, _) => HouseProgressBar(
            fraction: shown, height: height, eased: false, pro: true),
      ),
    );

class LineBubble extends StatelessWidget {
  final Widget child;
  const LineBubble(this.child, {super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    if (!t.tokens.roomed) {
      return Padding(
          padding: const EdgeInsetsDirectional.only(end: 6), child: child);
    }
    return Container(
      height: 28,
      margin: const EdgeInsetsDirectional.only(end: 6),
      padding: const EdgeInsets.symmetric(horizontal: 8),
      decoration: BoxDecoration(
        color: t.m.panel,
        borderRadius: BorderRadius.circular(t.m.rAction),
        boxShadow: t.m.cardShadow,
      ),
      child: Center(widthFactor: 1, child: child),
    );
  }
}

enum LineMark {
  sidechain,
  power,
  live,
  share,
  extension,
  peak,
  profile,
  update,
  nightly,
  reviews,
  cache,
  activity,
}

const lineMarksKept = [
  LineMark.sidechain,
  LineMark.activity,
  LineMark.update,
  LineMark.power,
  LineMark.live,
  LineMark.share,
  LineMark.cache,
  LineMark.extension,
  LineMark.peak,
  LineMark.nightly,
  LineMark.reviews,
  LineMark.profile,
];

List<Widget> lineMarks(BuildContext context,
    {int cache = 2, bool account = true}) {
  final t = ThemeScope.of(context).theme;
  final state = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  return [
    LayoutId(id: LineMark.sidechain, child: const _SidechainMark()),
    LayoutId(
        id: LineMark.power,
        child: const PowerSavingMark(wrap: LineBubble.new)),
    LayoutId(
      id: LineMark.live,
      child: ValueListenableBuilder<String?>(
        valueListenable: liveProgram,
        builder: (context, name, _) => name == null
            ? const SizedBox.shrink()
            : LineBubble(_live(t, name)),
      ),
    ),
    LayoutId(
      id: LineMark.share,
      child: ListenableBuilder(
        listenable: Listenable.merge([state.share.roster, ui.following]),
        builder: (context, _) => !state.share.active
            ? const SizedBox.shrink()
            : const LineBubble(ShareRosterMark()),
      ),
    ),
    LayoutId(
      id: LineMark.extension,
      child: ValueListenableBuilder<Map<String, String>>(
        valueListenable: state.extensionStatus,
        builder: (context, lines, _) => lines.isEmpty
            ? const SizedBox.shrink()
            : LineBubble(ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 220),
                child: Text(
                  lines.values.join('  ·  '),
                  key: const ValueKey('status-extension'),
                  maxLines: 1,
                  softWrap: false,
                  overflow: TextOverflow.ellipsis,
                  style: t.small.copyWith(color: t.textMuted),
                ),
              )),
      ),
    ),
    LayoutId(
      id: LineMark.peak,
      child: ValueListenableBuilder<double?>(
        valueListenable: ShellJobs.of(context).peak,
        builder: (context, db, _) => db == null
            ? const SizedBox.shrink()
            : LineBubble(Text(
                l10n.statusOutputPeak(db.toStringAsFixed(1)),
                key: const ValueKey('status-output-peak'),
                style: t.small.copyWith(color: t.textMuted),
              )),
      ),
    ),
    if (account && !kIsWeb) ...[
      LayoutId(
        id: LineMark.profile,
        child: const LineBubble(Row(
          mainAxisSize: MainAxisSize.min,
          children: [ProfileChip(), UpdateChip()],
        )),
      ),
      LayoutId(id: LineMark.update, child: const LineBubble(UpdateChip())),
    ],
    if (account && ui.updates.runningNightly)
      LayoutId(id: LineMark.nightly, child: LineBubble(_nightly(t))),
    if (account)
      LayoutId(
        id: LineMark.reviews,
        child: ListenableBuilder(
          listenable: ui.reviews,
          builder: (context, _) => !ui.reviews.wantsAttention
              ? const SizedBox.shrink()
              : const LineBubble(ReviewChip()),
        ),
      ),
    if (cache > 0)
      LayoutId(
        id: LineMark.cache,
        child: LineBubble(
            RepaintBoundary(child: CacheMeterFrb(number: cache > 1))),
      ),
    LayoutId(id: LineMark.activity, child: const LineBubble(ActivityMark())),
  ];
}

class ProjectMark extends StatelessWidget {
  final double maxWidth;
  const ProjectMark({super.key, this.maxWidth = 200});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final state = context.watch<LumitState>();
    final ui = context.read<LumitUiState>();
    final project = state.project;
    var dirty = false;
    String? path;
    try {
      dirty = project?.isDirty() ?? false;
      path = project?.path();
    } catch (_) {
    }
    if (project == null) {
      return LineBubble(Text(l10n.noProject,
          key: const ValueKey('status-saved'),
          style: t.small.copyWith(color: t.textMuted)));
    }
    final name = path == null ? l10n.projectUntitled : projectDisplayName(path);
    final words = dirty
        ? l10n.unsavedChanges
        : path == null
            ? l10n.notSavedYet
            : l10n.saved;
    final name0 = ConstrainedBox(
      constraints: BoxConstraints(maxWidth: maxWidth),
      child: Text(name,
          key: const ValueKey('status-saved'),
          style: dirty ? t.small : t.small.copyWith(color: t.textMuted),
          maxLines: 1,
          overflow: TextOverflow.ellipsis),
    );
    Widget menu(Widget child) => GestureDetector(
          onSecondaryTapDown: (d) => showMenuAt<void>(
            context: context,
            position: d.globalPosition,
            rows: (close) => [
              MenuRow(
                key: const ValueKey('status-project-save'),
                onPressed: () {
                  close(null);
                  saveProjectFrb(state, ui);
                },
                child: MenuLabel(l10n.menuSave, action: 'file.save'),
              ),
              MenuRow(
                key: const ValueKey('status-project-save-as'),
                onPressed: () {
                  close(null);
                  saveProjectFrb(state, ui, forcePicker: true);
                },
                child: MenuLabel(l10n.menuSaveAs, action: 'file.save.as'),
              ),
              commandRow(
                  l10n.menuRevertToSaved,
                  path != null && dirty
                      ? () => revertToSavedFrb(context, state, path!)
                      : null,
                  () => close(null),
                  id: 'status-project-revert'),
              if (path != null && !kIsWeb) ...[
                const MenuDivider(),
                commandRow(l10n.projectShowInFolder,
                    () => revealInFolder(path: path!), () => close(null),
                    id: 'status-project-reveal'),
              ],
            ],
          ),
          child: child,
        );
    final mark = !dirty && path != null
        ? menu(LumitTooltip(message: words, child: name0))
        : menu(LumitTooltip(
      message: words,
      action: 'file.save',
      child: HouseButton(
        key: const ValueKey('status-save'),
        frameless: true,
        small: true,
        padding: const EdgeInsets.symmetric(horizontal: 4),
        onPressed: () => saveProjectFrb(state, ui),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (dirty) ...[
              Container(
                key: const ValueKey('status-unsaved-dot'),
                width: 6,
                height: 6,
                decoration: BoxDecoration(
                    color: t.textPrimary, shape: BoxShape.circle),
              ),
              const SizedBox(width: 6),
            ],
            Flexible(child: name0),
          ],
        ),
      ),
    ));
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Flexible(child: LineBubble(mark)),
        BackupMark(unsaved: dirty),
      ],
    );
  }
}

Widget _nightly(LumitTheme t) => Container(
        key: const ValueKey('status-nightly'),
        padding: const EdgeInsets.symmetric(horizontal: 6),
        decoration: BoxDecoration(
          border: Border.all(color: t.warning),
          borderRadius: BorderRadius.circular(t.tokens.rAction),
        ),
        child: Text(
          l10n.statusNightly,
          style: t.small.copyWith(color: t.warning),
        ),
      );

class ShareRosterMark extends StatelessWidget {
  const ShareRosterMark({super.key});

  static const int _peopleMarks = 5;

  @override
  Widget build(BuildContext context) {
    final share = context.read<LumitState>().share;
    return ListenableBuilder(
      listenable: Listenable.merge([
        share.roster,
        share.activityRead,
        context.read<LumitUiState>().following,
      ]),
      builder: (context, _) => _mark(context),
    );
  }

  Widget _mark(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final state = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    final share = state.share;
    final online = share.online != null;
    final trouble = shareTrouble(share);
    final tint = (trouble?.wrong ?? false) ? t.warning : t.textMuted;
    void open() => share.held > 0
        ? showShareConflictsFrb(context, state)
        : showShareFrb(context, state);
    final stale = share.outOfStep;
    final looking = trouble == null && (share.online?.look ?? false);
    final others = share.others.toList();
    final drawn = peopleDrawn(others.length, _peopleMarks);
    String? where(BridgeSharePerson person) {
      final open = person.comp?.internalid;
      for (final (comp, name) in state.comps()) {
        if (comp.internalid == open) return name;
      }
      return null;
    }

    Widget part(String id, List<Widget> children) => HouseButton(
          key: ValueKey<String>(id),
          frameless: true,
          small: true,
          padding: const EdgeInsets.symmetric(horizontal: 4),
          onPressed: open,
          child: Row(mainAxisSize: MainAxisSize.min, children: children),
        );
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        LumitTooltip(
          message: trouble?.said ??
              (others.isEmpty ? l10n.shareNobodyElse : l10n.shareTitle),
          child: part('status-share', [
            if (trouble != null)
              lumitIcon(LumitIcon.link, size: iconSize, color: tint)
            else if (online)
              proSwept(lumitIcon(LumitIcon.link,
                  size: iconSize, color: t.textPrimary))
            else
              lumitIcon(LumitIcon.link, size: iconSize, color: t.textMuted),
            const SizedBox(width: 5),
            Text(online ? l10n.shareStatusOnline : l10n.shareStatus,
                style: t.small),
          ]),
        ),
        for (final person in others.take(drawn))
          Padding(
            padding: const EdgeInsetsDirectional.only(start: 4),
            child: LumitTooltip(
              message: [
                person.name,
                if (person.look) l10n.shareLookTag,
                if (!stale) where(person),
              ].nonNulls.join(' · '),
              child: MouseRegion(
                cursor: stale
                    ? MouseCursor.defer
                    : SystemMouseCursors.click,
                child: GestureDetector(
                  key: ValueKey<String>('status-person-${person.id}'),
                  behavior: HitTestBehavior.opaque,
                  onTap: stale
                      ? null
                      : () => ui.follow(ui.following.value == person.id
                          ? null
                          : person.id),
                  child: PersonDisc(
                    colour: person.colour,
                    name: person.name,
                    letters: share.lettersOf(person.name),
                    stale: stale,
                    ringed: ui.following.value == person.id,
                  ),
                ),
              ),
            ),
          ),
        if (drawn < others.length)
          Padding(
            padding: const EdgeInsetsDirectional.only(start: 4),
            child: LumitTooltip(
              message: others.skip(drawn).map((p) => p.name).join(', '),
              child: MouseRegion(
                cursor: SystemMouseCursors.click,
                child: GestureDetector(
                  key: const ValueKey('status-people-more'),
                  behavior: HitTestBehavior.opaque,
                  onTap: open,
                  child: MorePeople(count: others.length - drawn),
                ),
              ),
            ),
          ),
        if (trouble != null || share.held > 0 || looking)
          part('status-share-state', [
            if (trouble != null)
              Text(trouble.words,
                  key: const ValueKey('status-share-trouble'),
                  style: t.small.copyWith(color: tint))
            else if (looking)
              // The standing fact about this window, so it is a mark of
              // its own and not two more quiet words on the line.
              Container(
                key: const ValueKey('status-share-look'),
                height: personDiscSize + 2,
                alignment: Alignment.center,
                padding: const EdgeInsets.symmetric(horizontal: 7),
                decoration: BoxDecoration(
                  color: t.textPrimary,
                  borderRadius:
                      BorderRadius.circular((personDiscSize + 2) / 2),
                ),
                child: Text(l10n.shareLookOnly,
                    style: t.small.copyWith(
                        height: 1,
                        fontWeight: FontWeight.w600,
                        color: t.surface0)),
              ),
            if (trouble != null && share.held > 0) const SizedBox(width: 6),
            if (share.held > 0)
              Text(l10n.shareConflictsWaiting(share.held), style: t.small),
          ]),
      ],
    );
  }
}

Widget _live(LumitTheme t, String name) => Row(
        key: const ValueKey('status-live'),
        mainAxisSize: MainAxisSize.min,
        children: [
          // The program names itself, so a long name is cut short here.
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 260),
            child: Text(
              name.isEmpty
                  ? l10n.liveDrivenByProgram
                  : l10n.liveDrivenBy(name),
              style: t.small,
              maxLines: 1,
              softWrap: false,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          const SizedBox(width: 6),
          HouseButton(
            key: const ValueKey('status-live-disconnect'),
            small: true,
            frameless: true,
            onPressed: disconnectLiveProgram,
            child: Text(l10n.liveDisconnect, style: t.small),
          ),
        ],
      );

/// How full each tier of the frame cache is: one small bar per tier and the
/// megabytes they hold between them. The tiers' own numbers are on hover, and
/// a click opens them with a Clear for each (the disk one asks first: it
/// deletes files rather than costing a re-render).
///
/// **Why one bar each.** The three tiers hold different things and fill at
/// different rates: the card's cache fills first and fastest, memory takes what
/// the card evicts, and disk takes what memory does — so a merged number cannot
/// answer "what is cached" for any of them, and does not try to.
///
/// Lives on the top line rather than under the Timeline: it measures the
/// whole store, not one comp's frames. Redrawn on its own half-second
/// tick rather than per paint — the lock `cacheStats` takes is the one a
/// render holds.
class CacheMeterFrb extends StatefulWidget {
  final bool number;
  const CacheMeterFrb({super.key, this.number = true});

  @override
  State<CacheMeterFrb> createState() => _CacheMeterFrbState();
}

class _CacheMeterFrbState extends State<CacheMeterFrb> {
  /// The tiers as last read, on the meter's own tick rather than on every
  /// rebuild of the line around it: each read takes the engine's lock.
  late List<_Tier> _tiers = _read();
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _timer = Timer.periodic(const Duration(milliseconds: 500), (_) => _tick());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _tick() {
    if (!mounted) return;
    final now = _read();
    for (var i = 0; i < now.length; i++) {
      if (now[i].used != _tiers[i].used || now[i].budget != _tiers[i].budget) {
        setState(() => _tiers = now);
        return;
      }
    }
  }

  List<_Tier> _read() {
    final ram = cacheStats();
    final vram = vramCacheStats();
    final disk = diskCacheStats();
    return [
      _Tier('ram', l10n.ramTier, ram.usedBytes.toInt(), ram.budgetBytes.toInt(),
          clearCache),
      _Tier('vram', l10n.vramTier, vram.usedBytes.toInt(),
          vram.budgetBytes.toInt(), clearVramCache),
      // The one tier whose clear destroys files rather than costing a
      // re-render, so it asks first (docs/07 §15).
      _Tier('disk', l10n.diskTier, disk.usedBytes.toInt(),
          disk.budgetBytes.toInt(), () => confirmClearDiskCache(context)),
    ];
  }

  void _open() {
    final box = context.findRenderObject();
    if (box is! RenderBox) return;
    final model = speechActivity();
    showLumitPopup<void>(
      context: context,
      position: lineAnchor(box),
      builder: (close) => _CacheDetail(tiers: _read, model: model),
    );
  }

  void _menu(Offset at) => showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) => [
          commandRow(
              l10n.cacheClearAll,
              _tiers.any((tier) => tier.used > 0)
                  ? () async {
                      for (final tier in _read()) {
                        if (tier.used > 0) await tier.clear();
                      }
                      _tick();
                    }
                  : null,
              () => close(null),
              id: 'cache-menu-clear-all'),
          const MenuDivider(),
          commandRow(
              l10n.cacheSettingsEllipsis,
              () => showSettingsWindowFrb(context,
                  initialPage: SettingsPage.previewAndCache),
              () => close(null),
              id: 'cache-menu-settings'),
        ],
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final tiers = _tiers;
    final used = tiers.fold<int>(0, (sum, tier) => sum + tier.used);
    return GestureDetector(
      onSecondaryTapDown: (d) => _menu(d.globalPosition),
      child: LumitTooltip(
      message: [for (final tier in tiers) '${tier.label} ${tier.words}']
          .join(' · '),
      child: HouseButton(
        key: const ValueKey('cache-meter'),
        frameless: true,
        small: true,
        padding: const EdgeInsets.symmetric(horizontal: 4),
        onPressed: _open,
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(l10n.cache, style: t.small.copyWith(color: t.textMuted)),
            const SizedBox(width: 6),
            for (final tier in tiers) ...[
              SizedBox(
                  width: 18,
                  child: HouseProgressBar(sheen: false, fraction: tier.fraction, height: 3)),
              const SizedBox(width: 3),
            ],
            if (used > 0 && widget.number) ...[
              const SizedBox(width: 3),
              Text(l10n.cacheMegabytes(_mibText(used)),
                  textDirection: TextDirection.ltr,
                  style: t.small.copyWith(color: t.textMuted)),
            ],
          ],
        ),
      ),
    ));
  }
}

class _Tier {
  final String id;
  final String label;
  final int used;
  final int budget;

  final FutureOr<void> Function() clear;
  const _Tier(this.id, this.label, this.used, this.budget, this.clear);

  double get fraction => budget <= 0 ? 0.0 : (used / budget).clamp(0.0, 1.0);

  String get words => l10n.cacheUsedOfBudget(_mibText(used), _mibText(budget));
}

class _CacheDetail extends StatefulWidget {
  final List<_Tier> Function() tiers;
  final BridgeSpeechActivity? model;
  const _CacheDetail({required this.tiers, required this.model});

  @override
  State<_CacheDetail> createState() => _CacheDetailState();
}

class _CacheDetailState extends State<_CacheDetail> {
  /// Read as the detail opens and again after a clear, never per build:
  /// each read takes the engine's lock.
  late List<_Tier> _tiers = widget.tiers();
  late BridgeSpeechActivity? _model = widget.model;
  late String _decoders;

  String _activeDecoders() =>
      kIsWeb ? '' : activeVideoDecoders().map(videoDecoderLabel).join(', ');
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _decoders = _activeDecoders();
    _timer = Timer.periodic(const Duration(milliseconds: 300), (_) {
      final current = speechActivity();
      final decoders = _activeDecoders();
      if (current != _model || decoders != _decoders) {
        setState(() {
          _model = current;
          _decoders = decoders;
        });
      }
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  Widget _speech(LumitTheme t) {
    final m = _model;
    final muted = t.small.copyWith(color: t.textMuted);
    final tier = m?.provider == 'CPU' ? l10n.ramTier : l10n.vramTier;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(children: [
            Expanded(
              child: Text(m?.name ?? l10n.speechMemoryTitle,
                  maxLines: 1, overflow: TextOverflow.ellipsis, style: t.small),
            ),
            const SizedBox(width: 8),
            Text(m?.provider ?? l10n.speechMemoryIdle, style: muted),
          ]),
          if (m != null)
            Row(children: [
              Expanded(
                child: Text(
                  m.idle
                      ? l10n.speechModelReady
                      : m.loading
                          ? l10n.transcriptStageLoading
                          : m.alignment
                              ? l10n.speechAligning
                              : l10n.speechMemoryTitle,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: muted,
                ),
              ),
              Flexible(
                flex: 2,
                child: Text(l10n.speechReserved(tier, _mibText(m.bytes)),
                    style: muted, maxLines: 1, overflow: TextOverflow.ellipsis),
              ),
              if (m.idle) ...[
                const SizedBox(width: 8),
                HouseButton(
                  key: const ValueKey('speech-unload'),
                  small: true,
                  frameless: true,
                  onPressed: unloadSpeechModel,
                  child: Text(l10n.speechUnload, style: t.small),
                ),
              ],
            ]),
        ],
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return FloatSurface(
      width: 300,
      child: Column(
        key: const ValueKey('cache-detail'),
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final tier in _tiers)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
              child: Row(
                children: [
                  SizedBox(
                    width: 40,
                    child: Text(tier.label,
                        style: t.small.copyWith(color: t.textMuted)),
                  ),
                  Expanded(child: HouseProgressBar(sheen: false, fraction: tier.fraction)),
                  const SizedBox(width: 10),
                  SizedBox(
                    width: 120,
                    child: Text(tier.words,
                        textDirection: TextDirection.ltr,
                        textAlign: TextAlign.end,
                        style: t.small),
                  ),
                  const SizedBox(width: 10),
                  HouseButton(
                    key: ValueKey<String>('cache-clear-${tier.id}'),
                    small: true,
                    frameless: true,
                    onPressed: tier.used == 0
                        ? null
                        : () async {
                            await tier.clear();
                            if (mounted) {
                              setState(() => _tiers = widget.tiers());
                            }
                          },
                    child: Text(l10n.clear, style: t.small),
                  ),
                ],
              ),
            ),
          const MenuDivider(),
          if (!kIsWeb)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
              child: Row(children: [
                Text(l10n.settingsVideoDecoder, style: t.small),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    _decoders.isEmpty ? l10n.videoDecoderIdle : _decoders,
                    textAlign: TextAlign.end,
                    style: t.small.copyWith(color: t.textMuted),
                  ),
                ),
              ]),
            ),
          _speech(t),
        ],
      ),
    );
  }
}

String _mibText(int bytes) => (bytes / (1 << 20)).toStringAsFixed(0);
class _SidechainMark extends StatefulWidget {
  const _SidechainMark();

  @override
  State<_SidechainMark> createState() => _SidechainMarkState();
}

class _SidechainMarkState extends State<_SidechainMark> {
  late final LumitUiState _ui;

  @override
  void initState() {
    super.initState();
    _ui = context.read<LumitUiState>();
    _ui.sidechainMonitorChanged.addListener(_monitorChanged);
    _ui.model.addListener(_monitorModelChanged);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _monitorChanged();
    });
  }

  @override
  void dispose() {
    _ui.sidechainMonitorChanged.removeListener(_monitorChanged);
    _ui.model.removeListener(_monitorModelChanged);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final monitor = _sidechainMonitor;
    if (monitor == null) return const SizedBox.shrink();
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 320),
      child: _sidechainMark(ThemeScope.of(context).theme, monitor),
    );
  }

  BridgeSidechainMonitor? _sidechainMonitor;

  BridgeSidechainMonitor? _readSidechainMonitor() {
    try {
      return _ui.selectedComp?.audioSidechainMonitor();
    } catch (_) {
      return null;
    }
  }

  void _monitorChanged() {
    final monitor = _readSidechainMonitor();
    if (monitor == _sidechainMonitor) return;
    setState(() => _sidechainMonitor = monitor);
  }

  void _monitorModelChanged() {
    if (_sidechainMonitor == null) return;
    scheduleMicrotask(() {
      if (mounted && _sidechainMonitor != null) _monitorChanged();
    });
  }

  Widget _sidechainMark(LumitTheme t, BridgeSidechainMonitor monitor) =>
      LumitTooltip(
        message: l10n.statusSidechainRoute(
          monitor.source,
          monitor.customName ?? engineLabel(monitor.effectLabel),
          monitor.layer,
        ),
        maxWidth: 360,
        child: DecoratedBox(
          decoration: t.m.badgeBox(context, hue: t.warning),
          child: Padding(
            padding: const EdgeInsetsDirectional.only(start: 7),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Flexible(
                  child: Text(
                    l10n.statusSidechainListening(monitor.source),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(color: t.textPrimary),
                  ),
                ),
                const SizedBox(width: 6),
                HouseButton(
                  small: true,
                  padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                  onPressed: () {
                    _ui.selectedComp?.audioStopSidechainMonitor();
                    _monitorChanged();
                  },
                  child: Text(l10n.statusReturnToMix,
                      style: TextStyle(fontSize: t.small.fontSize)),
                ),
              ],
            ),
          ),
        ),
      );
}
