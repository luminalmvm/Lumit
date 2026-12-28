import 'dart:async';
import 'dart:ui' as pixels;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../src/rust/api/export/preview.dart';
import '../src/rust/api/export/strip.dart';
import '../src/rust/api/state.dart';
import '../l10n/strings.dart';
import 'app_state.dart';
import 'export_delivery.dart';
import 'dock.dart';
import 'ui_state.dart';

typedef ExportTarget = ({
  CompositionReference comp,
  int? queued,
  String? on,
  bool cut,
  ({int start, int end})? timeRange,
});

Future<void> openExportPage({
  required BuildContext context,
  CompositionReference? comp,
  int? queued,
  String? on,
  ({int start, int end})? timeRange,
}) async {
  final ui = context.read<LumitUiState>();
  final panels = panelsIn(ui.split);
  final nle = panels.contains(Panel.cutTimeline) ||
      panels.contains(Panel.audioTimeline);
  final cut = ui.workspace.activePreset == WorkspacePreset.cut ||
      ui.workspace.activePreset == WorkspacePreset.audio ||
      nle && (!panels.contains(Panel.timeline) || ui.isCutEditing);
  if (ui.playing.value) ui.stopPlayback(restorePlayhead: false);
  if (cut && ui.workspace.activePreset != WorkspacePreset.export) {
    ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
  }
  if (comp != null) {
    final session = ui.exportSession;
    final over = session.looked?.state;
    if (queued != null ||
        timeRange != null ||
        over is BridgeExportQueueState_Done ||
        over is BridgeExportQueueState_Failed) {
      session.pickSettings();
    }
    session._front(comp);
    ui.exportSession.target.value = (
      comp: comp,
      queued: queued,
      on: on,
      cut: cut,
      timeRange: timeRange,
    );
  }
  if (comp == null || ui.workspace.activePreset == WorkspacePreset.export) {
    revealExportPanel(ui, Panel.exportQueue);
  }
  if (comp != null) revealExportPanel(ui, Panel.exportSettings);
}

/// Bring an export panel to the front. Outside the Export workspace one that
/// isn't open yet joins the Timeline's tabs, so exporting from a compositing
/// workspace leaves the rest of it where it was.
void revealExportPanel(LumitUiState ui, Panel panel) {
  final dock = ui.split;
  final panes = panesIn(dock);
  final timeline = panes.where((p) => p.panel == Panel.timeline).firstOrNull;
  final existing = panes.where((p) => p.panel == panel).firstOrNull;
  final pane = existing ?? panel.pane();
  if (timeline != null &&
      ui.workspace.activePreset != WorkspacePreset.export &&
      groupOf(dock, timeline)?.children.any((p) => p.id == pane) != true) {
    movePanel(dock, pane, timeline, DropPosition.stack, added: existing == null);
    ui.workspace.touch();
  }
  ui.revealPanel(panel);
  if (!shownMaximised(dock, ui.maximisedPane.value, pane)) {
    ui.maximisedPane.value = null;
  }
}

Future<pixels.Image> decodeExportFrame(BridgeRenderedFrame frame) {
  final image = Completer<pixels.Image>();
  pixels.decodeImageFromPixels(frame.rgba, frame.width, frame.height,
      pixels.PixelFormat.rgba8888, image.complete);
  return image.future;
}

class ExportSession extends ChangeNotifier {
  ExportSession(this._ui, this._app) {
    _ui.playheadFrame.addListener(_moved);
  }

  final LumitUiState _ui;
  final LumitState _app;
  final delivery = ExportDelivery();
  final rows = ValueNotifier<List<BridgeExportQueueItem>>(const []);
  Timer? _queueTimer;
  bool _closed = false;
  int _watchers = 0;

  void watchQueue() {
    _watchers++;
    _scheduleQueue();
  }

  void releaseQueue() {
    _watchers--;
    _scheduleQueue();
  }

  void _scheduleQueue() {
    if (_closed || kIsWeb) return;
    if (_watchers == 0 && !_active && delivery.active == null) {
      _queueTimer?.cancel();
      _queueTimer = null;
      return;
    }
    _queueTimer ??=
        Timer.periodic(const Duration(milliseconds: 250), (_) => refresh());
  }

  void refresh() {
    if (_closed || kIsWeb) return;
    final items = exportQueueList();
    observeQueue(items);
    rows.value = items;
    _scheduleQueue();
  }

  CompositionReference? get source => _compOf(delivery.active);

  CompositionReference? _compOf(BridgeExportQueueItem? item) => item == null
      ? null
      : _app
          .comps()
          .where((p) => p.$1.internalid == item.comp)
          .firstOrNull
          ?.$1;

  final look = ValueNotifier<int?>(null);
  int? _ran;
  bool _following = false;
  bool _driving = false;

  bool get following => _following;

  BridgeExportQueueItem? get looked => rows.value
      .where((r) =>
          r.id == look.value &&
          r.job.isEmpty &&
          r.comp == _ui.selectedComp?.internalid)
      .firstOrNull;

  (int, int) rangeOf(BridgeExportQueueItem item) {
    final start = item.activity?.first ?? item.rangeStartFrame;
    final end = item.activity?.end ?? item.rangeEndFrame;
    if (start >= 0 && end > start) return (start, end);
    final area = _ui.model.heldWorkArea;
    return (area.start, area.end);
  }

  void pick(BridgeExportQueueItem item) {
    final comp = _compOf(item);
    if (comp == null || item.job.isNotEmpty) return;
    look.value = item.id;
    _following = item.state is BridgeExportQueueState_Running;
    _drive(() {
      _front(comp);
      final (start, end) = rangeOf(item);
      final at = _ui.playheadFrame.value;
      if (!_following && (at < start || at >= end)) _ui.scrubTo(start);
    });
    notifyListeners();
    _ui.requestFrame();
  }

  void pickSettings() {
    if (look.value == null) return;
    look.value = null;
    _stopFollowing();
  }

  void _stopFollowing() {
    if (!_following) return;
    _following = false;
    notifyListeners();
    _ui.requestFrame();
  }

  void _moved() {
    if (!_driving) _stopFollowing();
  }

  void _drive(VoidCallback move) {
    _driving = true;
    try {
      move();
    } finally {
      _driving = false;
    }
  }

  void trim(BridgeExportQueueItem item, int start, int end) {
    final spec = exportQueueSpec(id: item.id);
    if (spec == null) return;
    try {
      exportQueueUpdate(
          id: item.id,
          spec: exportSpecOver(spec: spec, first: start, end: end),
          path: item.path);
    } catch (_) {
      _app.postNotice(l10n.exportQueueNotWaiting, error: true);
    }
    refresh();
  }

  ExportSource? get shown {
    final item = looked;
    if (item == null) return _ui.exportSource.value;
    final comp = _compOf(item);
    if (comp == null) return null;
    return ExportSource(comp, (at, playback) {
      final (first, last) = rangeOf(item);
      if (at < first ||
          at >= last ||
          !exportFormatCaps(codec: item.codec).video) {
        return null;
      }
      final spec = exportQueueSpec(id: item.id);
      if (spec == null) return null;
      final pixels = item.facts.width * item.height * 4;
      final ahead = (96 * 1024 * 1024 ~/ pixels.clamp(1, 1 << 32)).clamp(1, 16);
      return exportSpecOver(
          spec: spec,
          first: playback || spec.fps > 0 ? at : (at - 2).clamp(first, at),
          end: playback ? (at + ahead).clamp(at + 1, last) : at + 1);
    }, range: rangeOf(item));
  }

  void showSource() {
    final comp = source;
    if (comp != null) _drive(() => _front(comp));
  }

  void toggle(int id, {bool original = false, bool restart = false}) {
    final item = delivery.active;
    if (item == null || item.id != id || ((original || restart) && !item.held)) {
      return;
    }
    if (item.held && !original && delivery.canRevise) {
      var ok = false;
      try {
        final comp = source;
        if (comp != null) {
          ok = restart
              ? comp.restartExport(id: id)
              : comp.updateExportSnapshot(id: id);
        }
      } catch (_) {}
      if (!ok) {
        _app.postNotice(l10n.exportRefreshRefused, error: true);
        return;
      }
    } else {
      exportQueuePause(id: id, paused: !item.held);
    }
    refresh();
  }

  void cancel(int id) {
    if (delivery.active?.id != id) return;
    exportQueueCancel(id: id);
    refresh();
  }

  final target = ValueNotifier<ExportTarget?>(null);
  CompositionReference? running;
  pixels.Image? image;
  int imageFrame = 0;
  Timer? _timer;
  bool _active = false;
  bool _polling = false;
  int _revision = 0;

  void syncPage() {
    final active = _ui.workspace.activePreset == WorkspacePreset.export;
    if (_active == active) return;
    _active = active;
    _scheduleQueue();
    _revision++;
    if (active) {
      if (_ran != null && look.value == _ran) _following = true;
      scheduleMicrotask(refresh);
      if (!kIsWeb && !_polling) _timer = Timer(Duration.zero, _poll);
    } else {
      _timer?.cancel();
      target.value = null;
      _job = null;
      _paused = false;
      _clear();
    }
  }

  int? _job;
  bool _paused = false;

  void observeQueue(List<BridgeExportQueueItem> items) {
    final job = items
        .where((r) => r.state is BridgeExportQueueState_Running)
        .firstOrNull;
    final held = job?.held ?? false;
    final canRevise = job?.activity?.canRevise == true;
    final comp = canRevise && held
        ? _app
            .comps()
            .where((p) => p.$1.internalid == job?.comp)
            .firstOrNull
            ?.$1
        : null;
    var edited = false;
    if (comp != null && job != null) {
      try {
        edited = comp.exportHasEdits(id: job.id);
      } catch (_) {}
    }
    delivery.read(items,
        available: canRevise && (!held || comp != null), changed: edited);
    final editing = target.value?.queued;
    if (editing != null &&
        !items.any((item) =>
            item.id == editing &&
            (item.state is BridgeExportQueueState_Waiting ||
                item.state is BridgeExportQueueState_Failed))) {
      target.value = null;
    }
    if (job?.id != _ran) {
      if (_ran == null) _following = true;
      if (job == null) _following = false;
      if (job != null && _following) look.value = job.id;
      _ran = job?.id;
    }
    if (!_active) return;
    if (delivery.rewindFrame case final frame? when _following) {
      final current = _ui.selectedComp;
      if (current != null && current.internalid == job?.comp) {
        _drive(() => _ui.followExportFrame(current, frame));
      }
    }
    if (_job == job?.id && _paused == held) return;
    _paused = held;
    if (held) {
      _job = job?.id;
      _revision++;
      _clear();
      notifyListeners();
      _ui.requestFrame();
      return;
    }
    _job = job?.id;
    if (job == null || !_following) return;
    showSource();
  }

  void _front(CompositionReference comp, {int? frame}) {
    if (_ui.playing.value) _ui.stopPlayback(restorePlayhead: false);
    if (_ui.selectedComp != comp ||
        _ui.views.active?.compId != comp.internalid.toString()) {
      _ui.setSelectedComp(comp, atFrame: frame);
    }
  }

  void _clear() {
    running = null;
    image?.dispose();
    image = null;
  }

  Future<void> _poll() async {
    _polling = true;
    final revision = _revision;
    var delay = const Duration(milliseconds: 100);
    try {
      if (_paused) return;
      final state = await exportMonitor();
      if (revision != _revision) return;
      final id = state.comp;
      if (id == null) {
        if (running != null) {
          _clear();
          notifyListeners();
          _ui.requestFrame();
        }
        return;
      }
      if (running?.internalid != id ||
          running?.internalproject != _app.project?.internalid) {
        final comp =
            _app.comps().where((p) => p.$1.internalid == id).firstOrNull?.$1;
        if (comp == null) {
          if (running != null) {
            _clear();
            notifyListeners();
          }
          return;
        }
        _clear();
        running = comp;
        if (_following) {
          _drive(() => _front(comp, frame: state.image?.frame.toInt()));
        }
        notifyListeners();
      }
      if (state.image case final frame?) {
        final source = running;
        if (source == null) return;
        final decoded = await decodeExportFrame(frame);
        if (revision != _revision ||
            source.internalproject != _app.project?.internalid) {
          decoded.dispose();
          return;
        }
        image?.dispose();
        image = decoded;
        imageFrame = frame.frame.toInt();
        if (_following) {
          _drive(() => _ui.followExportFrame(source, imageFrame));
        }
        notifyListeners();
      }
      delay = Duration.zero;
    } catch (e) {
      debugPrint('Export monitor: $e');
    } finally {
      _polling = false;
      if (_active) _timer = Timer(delay, _poll);
    }
  }

  @override
  void dispose() {
    _revision++;
    _active = false;
    _closed = true;
    _queueTimer?.cancel();
    delivery.dispose();
    rows.dispose();
    look.dispose();
    _ui.playheadFrame.removeListener(_moved);
    _timer?.cancel();
    _clear();
    target.dispose();
    super.dispose();
  }
}
