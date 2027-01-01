import '../state/dock.dart' show WorkspacePreset;
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/audio.dart'
    show audioMeters;
import 'package:lumit_flutter/src/rust/api/effect.dart' show pluginMessages;
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/files.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/plugin_questions.dart';
import 'package:lumit_flutter/src/rust/api/remote.dart';
import 'package:lumit_flutter/src/rust/api/shell.dart' show revealInFolder;
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../panels/audio_meters_feed.dart' show amplitudeDb;
import '../state/remote_exports_frb.dart' show remoteEnded, remoteSizeOf;
import '../state/reviews.dart' show isReviewExport;
import '../state/settings.dart' show ScriptEvent;
import '../widgets/controls.dart';
import '../widgets/notice_stack.dart';
import 'export_queue_frb.dart' show exportTimeLeft;
import 'portfolio_window.dart' show showPortfolio;
import 'question_window.dart';
import 'share_dialog_frb.dart';
import 'speech_install_dialog_frb.dart'
    show transcriptionStep, transcriptionTimeLeft;
import 'status_line_frb.dart'
    show proxyJobChanged, roomPacedBar, statusLineExportStarted;

class ShellJob {
  final String id;
  final String label;
  final String? left;
  final double fraction;
  final ({int frame, int total})? count;
  final bool paced;
  final VoidCallback cancel;

  const ShellJob(this.id, this.label, this.fraction, this.cancel,
      {this.left, this.count, this.paced = false});
}

class ShellJobs {
  final ValueNotifier<List<ShellJob>> running = ValueNotifier(const []);
  final ValueNotifier<double?> peak = ValueNotifier(null);
  VoidCallback? show;

  static final ShellJobs _idle = ShellJobs();

  static ShellJobs of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_ActivityScope>()?.jobs ?? _idle;
}

class _ActivityScope extends InheritedWidget {
  final ShellJobs jobs;
  const _ActivityScope({required this.jobs, required super.child});

  @override
  bool updateShouldNotify(_ActivityScope old) => false;
}

class ActivityHost extends StatefulWidget {
  final BridgeExportState Function()? poll;
  final BridgeProxyState Function()? proxyPollFn;
  final Widget child;

  const ActivityHost(
      {super.key,
      this.poll,
      this.proxyPollFn,
      required this.child});

  @override
  State<ActivityHost> createState() => _ActivityHostState();
}

class _ActivityHostState extends State<ActivityHost> {
  final ShellJobs _jobs = ShellJobs();
  final ValueNotifier<double> _exported = ValueNotifier(0);
  final ValueNotifier<double> _proxied = ValueNotifier(0);
  BridgeExportState _export = const BridgeExportState.idle();

  Set<int>? _landed;
  BridgeProxyState _proxy = const BridgeProxyState.idle();
  Timer? _timer;

  List<BridgeRemoteJob> _sent = const [];

  StreamSubscription<BridgePluginAsk>? _questions;
  final Map<int, void Function(bool?)> _asking = {};
  final Set<int> _withdrawn = {};
  Future<void> _asked = Future.value();

  late final LumitUiState _ui;
  late final LumitState _app;

  @override
  void initState() {
    super.initState();
    _ui = context.read<LumitUiState>();
    _app = context.read<LumitState>();
    _app.share
      ..showActivity = _showActivity
      ..showWindow = _showWindow
      ..showConflicts = _showConflicts
      ..showForward = _askForward
      ..showUpdate = _offerUpdate;
    _ui.portfolio
      ..show = _showPortfolio
      ..tell = _tellPortfolio;
    _export = (widget.poll ?? exportPoll)();
    _exportsLanded();
    _proxy = (widget.proxyPollFn ?? proxyPoll)();
    _app.transcription.addListener(_heard);
    _sent = _sentUnderWay();
    statusLineExportStarted.addListener(_starting);
    proxyJobChanged.addListener(_tick);
    _ui.playing.addListener(_tick);
    _ui.multicam.working.addListener(_list);
    _questions = pluginQuestions().listen(_pluginAsks, onError: (_) {});
    _list();
    _syncTimer();
  }

  void _starting() {
    if (widget.poll == null) _ui.exportSession.refresh();
    _tick();
  }

  void _tick() {
    final exportWas = _export;
    _export = (widget.poll ?? exportPoll)();
    if (_export != exportWas) {
      _exportsLanded();
      _exportSaid(exportWas);
    }
    _turnQueue();
    final proxyWas = _proxy;
    _proxy = (widget.proxyPollFn ?? proxyPoll)();
    if (_proxy != proxyWas) _proxySaid(proxyWas);
    _sent = _sentUnderWay();
    _jobs.peak.value = _readOutputPeak();
    _sayWhatThePluginsSaid();
    _syncTimer();
    _list();
    if (proxyWas is BridgeProxyState_Running &&
        _proxy is! BridgeProxyState_Running) {
      proxyJobChanged.value++;
    }
  }

  bool _queued = false, _paused = false;

  void _turnQueue() {
    if (_export is BridgeExportState_Idle && !_queued) return;
    try {
      final items = exportQueueList();
      _paused = items.any((item) => switch (item.state) {
            BridgeExportQueueState_Running(:final paused) => paused,
            _ => false,
          });
      _queued = items.any((item) => switch (item.state) {
                BridgeExportQueueState_Waiting() ||
                BridgeExportQueueState_Running() =>
                  true,
                _ => false,
              }) &&
          exportQueueGoesOn();
    } catch (_) {
      _queued = false;
    }
  }

  void _exportSaid(BridgeExportState was) {
    const slot = 'job-export';
    if (widget.poll == null && _ui.workspace.activePreset == WorkspacePreset.export &&
        (_ui.exportSession.delivery.active != null || _ui.exportSession.delivery.finished.isNotEmpty) &&
        (_export is BridgeExportState_Running || _export is BridgeExportState_Done)) {
      for (final said in [..._app.noticeStack.value]) {
        if (said.slot == slot && (said.error || _export is BridgeExportState_Done)) {
          _app.dismissNotice(said);
        }
      }
      return;
    }
    switch (_export) {
      case BridgeExportState_Running():
        if (was is! BridgeExportState_Running) {
          _app.postNotice(l10n.exportingNotice,
              slot: slot,
              progress: _exported,
              action: l10n.cancel,
              onTap: exportCancel);
        }
      case BridgeExportState_Done(:final path):
        if (isReviewExport(path)) return;
        _app.postNotice(l10n.exportedTo(path),
            slot: slot,
            done: true,
            action: kIsWeb ? null : l10n.projectShowInFolder,
            onTap: kIsWeb ? null : () => revealInFolder(path: path));
      case BridgeExportState_Failed(:final error):
        error == 'cancelled'
            ? _app.postNotice(l10n.exportCancelled, slot: slot)
            : _saidFailed(slot, error);
      case BridgeExportState_Idle():
    }
  }

  void _saidFailed(String slot, String error) {
    final state = BridgeExportQueueState.failed(error: error);
    BridgeExportQueueItem? item;
    try {
      final ended = [
        for (final item in exportQueueList())
          if (item.state == state) item,
      ]..sort((a, b) => a.facts.ended.compareTo(b.facts.ended));
      item = ended.lastOrNull;
    } catch (_) {}
    final part = item?.partly;
    final words = switch (part?.failed) {
      null => l10n.reviewErrorExportFailed,
      [final file] => l10n.notifyFailed(file.split(RegExp(r'[/\\]')).last),
      final several => l10n.exportQueueRunFailed(several.length),
    };
    _app.postNotice(words,
        slot: slot,
        error: true,
        action: part == null || kIsWeb ? null : l10n.projectShowInFolder,
        onTap: part == null || kIsWeb
            ? null
            : () => revealInFolder(path: part.finished.last));
  }

  void _proxySaid(BridgeProxyState was) {
    const slot = 'job-proxy';
    switch (_proxy) {
      case BridgeProxyState_Running():
        if (was is! BridgeProxyState_Running) {
          _app.postNotice(l10n.makingProxyNotice,
              slot: slot,
              progress: _proxied,
              action: l10n.cancel,
              onTap: proxyCancel);
        }
      case BridgeProxyState_Done(:final path):
        _app.postNotice(l10n.proxyMade(path), slot: slot, done: true);
      case BridgeProxyState_Failed(:final error):
        error == 'cancelled'
            ? _app.postNotice(l10n.proxyCancelled, slot: slot)
            : _app.postNotice(l10n.proxyFailed(error), slot: slot, error: true);
      case BridgeProxyState_Idle():
    }
  }

  void _exportsLanded() {
    final script = _ui.workspace.eventScripts[ScriptEvent.export] != null;
    if (!script && !_ui.usage.active) {
      _landed = null;
      return;
    }
    final Map<int, BridgeExportQueueItem> ended;
    try {
      ended = {
        for (final item in exportQueueList())
          if (!item.facts.earlier &&
              (item.state is BridgeExportQueueState_Done ||
                  item.state is BridgeExportQueueState_Failed))
            item.id: item,
      };
    } catch (_) {
      return;
    }
    final seen = _landed;
    _landed = ended.keys.toSet();
    if (seen == null) return;
    for (final item in ended.values) {
      if (seen.contains(item.id)) continue;
      final failed = item.state;
      _ui.usage.exported(
          path: item.path,
          codec: item.codec,
          height: item.height,
          fps: item.fps,
          failure: failed is BridgeExportQueueState_Failed
              ? exportFailureCause(error: failed.error)
              : null);
      if (script &&
          item.state is BridgeExportQueueState_Done &&
          !item.byScript &&
          !isReviewExport(item.path)) {
        _app.runEventScript?.call(ScriptEvent.export, item.path);
      }
    }
  }

  void _sayWhatThePluginsSaid() {
    for (final message in pluginMessages()) {
      _app.postNotice(message);
    }
  }

  void _pluginAsks(BridgePluginAsk ask) {
    switch (ask) {
      case BridgePluginAsk_Question(:final id, :final plugin, :final text):
        _asked = _asked
            .then((_) => _askForPlugin(id, plugin, text))
            .catchError((Object _) {});
      case BridgePluginAsk_Withdrawn(:final id):
        final close = _asking.remove(id);
        if (close == null) {
          _withdrawn.add(id);
        } else {
          close(null);
        }
    }
  }

  Future<void> _askForPlugin(int id, String plugin, String text) async {
    if (_withdrawn.remove(id)) return;
    final yes = !mounted
        ? null
        : await showLumitModal<bool>(
            context: context,
            builder: (close) {
              _asking[id] = close;
              return QuestionWindow(
                title: plugin.isEmpty ? text : plugin,
                body: plugin.isEmpty ? null : text,
                keyPrefix: 'plugin-question',
                onClose: () => close(null),
                actions: [
                  questionPlain('plugin-question-no', l10n.pluginQuestionNo,
                      () => close(false)),
                  questionFilled('plugin-question-yes', l10n.pluginQuestionYes,
                      () => close(true)),
                ],
              );
            },
          );
    _asking.remove(id);
    answerPluginQuestion(id: id, yes: yes);
  }

  void _syncTimer() {
    if (_export is BridgeExportState_Running ||
        _proxy is BridgeProxyState_Running ||
        _queued ||
        _sent.isNotEmpty ||
        _ui.playing.value) {
      _timer ??=
          Timer.periodic(const Duration(milliseconds: 500), (_) => _tick());
    } else {
      _timer?.cancel();
      _timer = null;
    }
  }

  double? _readOutputPeak() {
    if (!_ui.playing.value) return null;
    for (final meter in audioMeters()) {
      if (meter.layer.isEmpty) {
        return amplitudeDb(math.max(meter.peakLeft, meter.peakRight));
      }
    }
    return null;
  }

  void _heard() => _list();

  static List<BridgeRemoteJob> _sentUnderWay() {
    try {
      return [
        for (final job in remoteJobs())
          if (job.sent && !remoteEnded(job.stage)) job,
      ];
    } catch (_) {
      return const [];
    }
  }

  ShellJob? _sentJob() {
    if (_export is BridgeExportState_Running) return null;
    final job = _sent
        .where((j) =>
            j.stage == BridgeRemoteStage.sending ||
            j.stage == BridgeRemoteStage.exporting ||
            j.stage == BridgeRemoteStage.returning)
        .firstOrNull;
    if (job == null) return null;
    final exporting = job.stage == BridgeRemoteStage.exporting;
    final (label, done, all) = switch (job.stage) {
      BridgeRemoteStage.exporting => (
          job.frame > 0
              ? '${l10n.remoteStatusExporting(job.compName, job.otherName)}'
                  ' · ${job.frame}/${job.total}'
              : l10n.remoteStatusExporting(job.compName, job.otherName),
          job.frame,
          job.total
        ),
      BridgeRemoteStage.sending => (
          '${l10n.remoteStatusSending(job.compName, job.otherName)}'
              ' · ${remoteSizeOf(job.bytes, job.size)}',
          job.bytes,
          job.size
        ),
      _ => (
          '${l10n.remoteStatusBringing(job.compName, job.otherName)}'
              ' · ${remoteSizeOf(job.bytes, job.size)}',
          job.bytes,
          job.size
        ),
    };
    return ShellJob(
      'remote',
      label,
      all <= 0 ? 0.0 : done / all,
      () => remoteCancel(job: job.job),
      count: exporting ? (frame: done.toInt(), total: all.toInt()) : null,
      paced: true,
    );
  }

  void _list() {
    final heard = _app.transcription.progress.value;
    final synced = _ui.multicam.shown ? null : _ui.multicam.working.value;
    final proxy = _proxy;
    final export = _export;
    final sent = _sentJob();
    final jobs = [
      if (heard != null)
        ShellJob(
          'transcribe',
          transcriptionStep(heard, _app.transcription.file,
              _app.transcription.model, _app.transcription.cancelling),
          heard.fraction,
          _app.transcription.cancel,
          left: transcriptionTimeLeft(heard),
        ),
      if (synced != null)
        ShellJob('multicam', l10n.multicamSyncing, synced, _ui.multicam.cancel),
      if (proxy is BridgeProxyState_Running)
        ShellJob(
          'proxy',
          l10n.makingProxyFrame('${proxy.frame}', '${proxy.total}'),
          _proxied.value = proxy.total == 0
              ? 0.0
              : proxy.frame.toDouble() / proxy.total.toDouble(),
          proxyCancel,
        ),
      if (export is BridgeExportState_Running)
        ShellJob(
          'export',
          l10n.exportingFrame(
              '${export.frame}', '${export.total}', export.encoder),
          _exported.value = export.total == 0
              ? 0.0
              : export.frame.toDouble() / export.total.toDouble(),
          exportCancel,
          count: _paused
              ? null
              : (frame: export.frame.toInt(), total: export.total.toInt()),
        )
      else if (sent != null)
        sent,
    ];
    _jobs.running.value = jobs.isEmpty ? const [] : jobs;
  }

  void _showActivity() {
    if (mounted) unawaited(showShareFrb(context, _app, activity: true));
  }

  void _showWindow() {
    if (mounted) unawaited(showShareFrb(context, _app));
  }

  void _showConflicts() {
    if (mounted) unawaited(showShareConflictsFrb(context, _app));
  }

  Future<void> _askForward() async {
    final version = _app.share.versionsOf;
    if (!mounted || version == null) return;
    if (await askForward(context, version)) unawaited(_app.moveForward());
  }

  void _offerUpdate() {
    if (mounted) unawaited(offerLumitUpdate(context, _app, _ui));
  }

  void _showPortfolio({String? review, bool card = false}) {
    if (mounted) {
      unawaited(showPortfolio(context, review: review, card: card));
    }
  }

  void _tellPortfolio(String title, String review, VoidCallback see) =>
      _app.postNotice(
          title.isEmpty
              ? l10n.portfolioPageTakenDownNotice
              : l10n.portfolioTakenDownNotice(title),
          error: true,
          sticky: true,
          action: l10n.portfolioSeeWhy,
          onTap: see);

  @override
  void dispose() {
    if (_app.share.showActivity == _showActivity) {
      _app.share
        ..showActivity = null
        ..showWindow = null
        ..showConflicts = null
        ..showForward = null
        ..showUpdate = null;
    }
    if (_ui.portfolio.show == _showPortfolio) {
      _ui.portfolio
        ..show = null
        ..tell = null;
    }
    statusLineExportStarted.removeListener(_starting);
    proxyJobChanged.removeListener(_tick);
    _app.transcription.removeListener(_heard);
    _ui.playing.removeListener(_tick);
    _ui.multicam.working.removeListener(_list);
    _timer?.cancel();
    unawaited(_questions?.cancel());
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      _ActivityScope(jobs: _jobs, child: widget.child);
}

class ActivityMark extends StatefulWidget {
  const ActivityMark({super.key});

  @override
  State<ActivityMark> createState() => _ActivityMarkState();
}

class _ActivityMarkState extends State<ActivityMark> {
  late final ShellJobs _jobs = ShellJobs.of(context);
  late final LumitState _app = context.read<LumitState>();
  bool _open = false;

  @override
  void initState() {
    super.initState();
    _jobs.show = _show;
  }

  @override
  void dispose() {
    if (_jobs.show == _show) _jobs.show = null;
    super.dispose();
  }

  Future<void> _show() async {
    final box = context.findRenderObject();
    if (box is! RenderBox || _open) return;
    _app.unreadError.value = false;
    setState(() => _open = true);
    await showLumitPopup<void>(
      context: context,
      position: lineAnchor(box),
      builder: (close) => FloatSurface(
        width: 380,
        child: _ActivityList(jobs: _jobs, app: _app),
      ),
    );
    if (mounted) setState(() => _open = false);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: l10n.activityTip,
      child: HouseButton(
        key: const ValueKey('activity-mark'),
        frameless: true,
        small: true,
        active: _open,
        padding: const EdgeInsets.symmetric(horizontal: 5),
        onPressed: _show,
        child: ListenableBuilder(
          listenable: Listenable.merge([_jobs.running, _app.unreadError]),
          builder: (context, _) => SizedBox.square(
            dimension: 12,
            child: Stack(
              alignment: Alignment.center,
              children: [
                if (_jobs.running.value.isNotEmpty)
                  const DoneMark(key: ValueKey('activity-ring'), done: false)
                else
                  Container(
                    decoration: BoxDecoration(
                      shape: BoxShape.circle,
                      border: Border.all(color: t.textMuted, width: 1.5),
                    ),
                  ),
                if (_app.unreadError.value)
                  Container(
                    key: const ValueKey('activity-unread'),
                    width: 5,
                    height: 5,
                    decoration: BoxDecoration(
                        shape: BoxShape.circle, color: t.error),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _ActivityList extends StatelessWidget {
  final ShellJobs jobs;
  final LumitState app;
  const _ActivityList({required this.jobs, required this.app});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final past = app.recentNotices;
    return ValueListenableBuilder<List<ShellJob>>(
      valueListenable: jobs.running,
      builder: (context, running, _) => Column(
        key: const ValueKey('activity-list'),
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final job in running) _JobRow(job),
          if (running.isNotEmpty && past.isNotEmpty) const MenuDivider(),
          for (final notice in past)
            if (notice.progress == null)
              Padding(
                padding:
                    const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Padding(
                      padding: const EdgeInsets.only(top: 1),
                      child: NoticeMark(notice.kind),
                    ),
                    const SizedBox(width: 8),
                    Expanded(
                        child: Text(notice.message, style: t.bodyPrimary)),
                  ],
                ),
              ),
          if (running.isEmpty && !past.any((n) => n.progress == null))
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
              child: Text(l10n.activityNone, style: t.body),
            ),
        ],
      ),
    );
  }
}

class _JobRow extends StatelessWidget {
  final ShellJob job;
  const _JobRow(this.job);

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      child: Row(
        children: [
          Expanded(
            child: KeyedSubtree(
              key: ValueKey<String>('activity-${job.id}-progress'),
              child: switch (job.count) {
                final count? => _ExportProgress(
                    label: job.label, frame: count.frame, total: count.total),
                null => Text(job.label,
                    style: t.bodyPrimary, overflow: TextOverflow.ellipsis),
              },
            ),
          ),
          if (job.left case final left?) ...[
            const SizedBox(width: 8),
            Text(left, style: t.body),
          ],
          const SizedBox(width: 10),
          SizedBox(
            width: 90,
            child: job.paced
                ? roomPacedBar(job.fraction)
                : HouseProgressBar(fraction: job.fraction),
          ),
          const SizedBox(width: 8),
          HouseButton(
            key: ValueKey<String>('activity-${job.id}-cancel'),
            small: true,
            frameless: true,
            onPressed: job.cancel,
            child: Text(l10n.cancel, style: t.small),
          ),
        ],
      ),
    );
  }
}

class _ExportProgress extends StatefulWidget {
  final String label;
  final int frame;
  final int total;
  const _ExportProgress(
      {required this.label, required this.frame, required this.total});

  @override
  State<_ExportProgress> createState() => _ExportProgressState();
}

class _ExportProgressState extends State<_ExportProgress> {
  late int _from = widget.frame;
  final Stopwatch _since = Stopwatch()..start();

  @override
  void didUpdateWidget(_ExportProgress old) {
    super.didUpdateWidget(old);
    if (widget.total != old.total || widget.frame < old.frame) {
      _from = widget.frame;
      _since
        ..reset()
        ..start();
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final left = exportTimeLeft(
      done: widget.frame - _from,
      left: widget.total - widget.frame,
      taken: _since.elapsed,
    );
    return Text.rich(
      TextSpan(text: widget.label, children: [
        if (left != null)
          TextSpan(text: ' · $left', style: TextStyle(color: t.textMuted)),
      ]),
      style: t.bodyPrimary,
      overflow: TextOverflow.ellipsis,
    );
  }
}

class NoticeCorner extends StatelessWidget {
  const NoticeCorner({super.key});

  @override
  Widget build(BuildContext context) {
    final app = context.read<LumitState>();
    final jobs = ShellJobs.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        ValueListenableBuilder<List<LumitNotice>>(
          valueListenable: app.noticeStack,
          builder: (context, notices, _) => NoticeStack(
            notices: notices,
            onDismiss: app.dismissNotice,
            onOpen: () => jobs.show?.call(),
          ),
        ),
      ],
    );
  }
}
