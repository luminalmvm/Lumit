import 'dart:async';
import 'dart:ui' as pixels;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../src/rust/api/export/preview.dart';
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
    ui.exportSession._front(comp);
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
  ExportSession(this._ui, this._app);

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

  CompositionReference? get source {
    final item = delivery.active;
    return item == null ? null : _compOf(item);
  }

  CompositionReference? _compOf(BridgeExportQueueItem item) =>
      item.facts.elsewhere
          ? null
          : _app
              .comps()
              .where((p) => p.$1.internalid == item.comp)
              .firstOrNull
              ?.$1;

  void showSource() {
    final comp = source;
    if (comp != null) _front(comp);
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
    final canRevise =
        job?.activity?.canRevise == true && !job!.facts.elsewhere;
    final comp = canRevise && held ? _compOf(job) : null;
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
    if (!_active) return;
    if (delivery.rewindFrame case final frame?) {
      final current = _ui.selectedComp;
      if (current != null && current.internalid == job?.comp) {
        _ui.followExportFrame(current, frame);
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
    if (job == null) return;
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
        final comp = delivery.active?.facts.elsewhere == true
            ? null
            : _app.comps().where((p) => p.$1.internalid == id).firstOrNull?.$1;
        if (comp == null) {
          if (running != null) {
            _clear();
            notifyListeners();
          }
          return;
        }
        _clear();
        running = comp;
        _front(comp, frame: state.image?.frame.toInt());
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
        _ui.followExportFrame(source, frame.frame.toInt());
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
    _timer?.cancel();
    _clear();
    target.dispose();
    super.dispose();
  }
}
