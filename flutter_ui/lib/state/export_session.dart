import 'dart:async';
import 'dart:math' show max;
import 'dart:typed_data';
import 'dart:ui' as pixels;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/composition.dart';
import '../src/rust/api/export.dart';
import '../src/rust/api/export/preview.dart';
import '../src/rust/api/export/strip.dart';
import '../l10n/strings.dart';
import '../shell/export_dialog_frb.dart' show exportCapsOf, exportDefaultFolder;
import '../shell/status_line_frb.dart' show statusLineExportStarted;
import 'app_state.dart';
import 'export_delivery.dart';
import 'export_plan.dart';
import 'preset_export.dart' show rememberPreset;
import 'dock.dart';
import 'ui_state.dart';

typedef ExportTarget = ({
  CompositionReference comp,
  String? on,
  bool cut,
  ({int start, int end})? timeRange,
});

abstract interface class ExportPage {
  int? get row;
  (int, int) get range;
  ExportSpan get span;
  List<ExportSpan> get spans;
  (int, int)? get clips;
  void turnTo(ExportSpan span);
  void mark(int start, int end);
  void ending(String extension);
  void take(int start, int end);
  bool keep();
  bool drop();
}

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
  if (ui.workspace.activePreset != WorkspacePreset.export) {
    ui.workspace.applyWorkspacePreset(WorkspacePreset.export);
  }
  if (comp != null) {
    final session = ui.exportSession;
    final row = exportQueueList().where((r) => r.id == queued).firstOrNull;
    if (!kIsWeb && row?.state is BridgeExportQueueState_Waiting) {
      session
        ..refresh()
        ..pick(row!);
    } else if (session._close()) {
      if (queued != null ||
          timeRange != null ||
          session.looked?.state is! BridgeExportQueueState_Running) {
        session.pickSettings();
      }
      session._front(comp);
      if (queued == null) {
        session.target.value =
            (comp: comp, on: on, cut: cut, timeRange: timeRange);
      }
      session.opened.value = queued;
    }
  }
  revealExportPanel(ui, Panel.exportQueue);
  if (comp != null) revealExportPanel(ui, Panel.exportSettings);
}

Future<void> exportAgain(
    BuildContext context, CompositionReference comp) async {
  final app = context.read<LumitState>();
  if (!kIsWeb && (ExportList.lastOf(comp)?.folder.isNotEmpty ?? false)) {
    final list = ExportList.of(comp, app, folder: '');
    BridgeExportSpec? spec;
    try {
      for (final job in await list.jobsFor(list.files)) {
        spec = job.spec;
        comp.queueExport(spec: spec, path: job.path, start: true);
      }
      list.remember(list.files);
    } catch (error) {
      app.postNotice(
          spec != null && comp.addonNeeded(spec: spec) != null
              ? l10n.importAddonMissing
              : '$error',
          error: true, cause: error);
    } finally {
      list.dispose();
    }
    statusLineExportStarted.value++;
    return;
  }
  BridgeExportQueueItem? last;
  for (final item in kIsWeb ? const [] : exportQueueList()) {
    if (item.comp == comp.internalid &&
        item.group == null &&
        item.state is! BridgeExportQueueState_Waiting &&
        item.id > (last?.id ?? -1)) {
      last = item;
    }
  }
  final over = context.read<LumitUiState>().exportSession.over;
  if (last == null ||
      !exportItemAgain(context, comp, last, over: over.contains(comp))) {
    unawaited(openExportPage(context: context, comp: comp));
  }
}

bool exportItemAgain(
    BuildContext context, CompositionReference comp, BridgeExportQueueItem item,
    {required bool over}) {
  final spec = exportQueueSpec(id: item.id);
  if (spec == null) return false;
  try {
    comp.queueExport(
        spec: spec,
        path: over ? item.path : comp.exportUntaken(spec: spec, path: item.path),
        start: true);
  } catch (error) {
    context.read<LumitState>().postNotice(
        comp.addonNeeded(spec: spec) != null
            ? l10n.importAddonMissing
            : '$error',
        error: true, cause: error);
    return true;
  }
  unawaited(rememberPreset(comp, spec));
  if (item.state is BridgeExportQueueState_Failed) {
    exportQueueRemove(id: item.id);
  }
  statusLineExportStarted.value++;
  return true;
}

void revealExportPanel(LumitUiState ui, Panel panel) {
  ui.revealPanel(panel);
  final pane =
      panesIn(ui.split).where((p) => p.panel == panel).firstOrNull ??
          panel.pane();
  if (!shownMaximised(ui.split, ui.maximisedPane.value, pane)) {
    ui.maximisedPane.value = null;
  }
}

Future<pixels.Image> decodeExportFrame(Uint8List rgba, int width, int height) {
  final image = Completer<pixels.Image>();
  pixels.decodeImageFromPixels(rgba, width, height,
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
  final over = <CompositionReference>{};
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
    for (final list in _lists) {
      list.saw(items);
    }
    _open();
    _scheduleQueue();
  }

  CompositionReference? get source => _compOf(delivery.active);

  CompositionReference? _compOf(BridgeExportQueueItem? item) =>
      item == null || item.facts.elsewhere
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
          !r.facts.elsewhere &&
          r.comp == _ui.selectedComp?.internalid)
      .firstOrNull;

  final beside = ValueNotifier<ExportFile?>(null);

  final opened = ValueNotifier<int?>(null);
  final drafts = <Object, ExportDraft>{};
  ExportPage? page;

  final _lists = <ExportList>[];

  @visibleForTesting
  bool get settled => _lists.every((list) => list.settled);

  ExportList listOf(CompositionReference comp) {
    final list = _lists.where((l) => l.front(comp)).firstOrNull ??
        ExportList.of(comp, _app,
            folder: exportDefaultFolder(exportDefaultsGet(),
                projectPath: _app.project?.path()));
    if (_lists.firstOrNull != list) {
      _lists
        ..remove(list)
        ..insert(0, list);
    }
    return list;
  }

  void addComp(ExportList list, CompositionReference comp) {
    final own = _lists.where((l) => l != list && l.holds(comp)).firstOrNull;
    list.addComp(comp,
        own: own?.groups.firstWhere((g) => g.comp == comp));
    show(comp);
  }

  bool canPair(ExportList list, ExportFile file) =>
      file != list.open &&
      list.group.files.contains(file) &&
      file.draft != null &&
      [file, list.open].every((f) =>
          !exportIsStill(f.format) && exportCapsOf(f.format).video);

  void pairFile(ExportList list, ExportFile file) {
    if (!canPair(list, file)) return;
    pickSettings();
    beside.value = beside.value == file ? null : file;
  }

  (ExportList, ExportFile)? get pair {
    final file = beside.value;
    final list = _lists.firstOrNull;
    return file == null ||
            list == null ||
            !canPair(list, file) ||
            looked != null && page?.row != looked?.id
        ? null
        : (list, file);
  }

  void pickFile(ExportList list, ExportFile file) {
    beside.value = null;
    list.pick(file);
    if (list.open == file) show(list.groupOf(file).comp);
  }

  void show(CompositionReference comp) {
    pickSettings();
    _front(comp);
  }

  bool keep() => page?.keep() ?? true;

  void _open() {
    final item = looked;
    if (item?.state is BridgeExportQueueState_Waiting) opened.value = item!.id;
  }

  bool _close() {
    if (opened.value == null) return true;
    if (!keep()) return false;
    opened.value = null;
    return true;
  }

  void leaveComp() {
    _close();
    opened.value = null;
    target.value = null;
  }

  bool pickComposition() {
    if (opened.value == null) return false;
    if (_close()) pickSettings();
    return true;
  }

  int _since(BridgeExportQueueItem item) =>
      item.facts.clock == null || item.comp != _ui.selectedComp?.internalid
          ? 0
          : _ui.model.trimmed - item.facts.clock!.trimmed;

  (int, int) rangeOf(BridgeExportQueueItem item) {
    if (page case final page? when page.row == item.id) return page.range;
    final start = item.activity?.first ?? item.rangeStartFrame;
    final end = item.activity?.end ?? item.rangeEndFrame;
    if (start >= 0 && end > start) return rangeBy((start, end), -_since(item));
    final area = _ui.model.heldWorkArea;
    return (area.start, area.end);
  }

  void pick(BridgeExportQueueItem item) {
    final comp = _compOf(item);
    if (comp == null || item.job.isNotEmpty) return;
    if (item.id != opened.value && !_close()) return;
    look.value = item.id;
    _following = item.state is BridgeExportQueueState_Running;
    _drive(() {
      _front(comp);
      final (start, end) = rangeOf(item);
      final at = _ui.playheadFrame.value;
      if (!_following && (at < start || at >= end)) _ui.scrubTo(start);
    });
    _open();
    notifyListeners();
    _ui.requestFrame();
  }

  void showLayer(BridgeExportQueueItem item) {
    final (comp, fault) = (_compOf(item), item.fault);
    if (comp == null || fault == null || !_close()) return;
    pickSettings();
    final space = _ui.workspace;
    space.openWorkspace(space.compWorkspace(comp.internalid.toString(),
        nle: comp.durationInfo().$1));
    _front(comp, frame: fault.frame);
    _ui.scrubTo(fault.frame);
    final layer = _ui.model.byId(fault.layer)?.layer;
    if (layer != null) _ui.setSelection([layer]);
  }

  void pickSettings() {
    if (look.value == null || look.value == opened.value) return;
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
    final (first, last) = rangeBy((start, end), _since(item));
    try {
      exportQueueUpdate(
          id: item.id,
          spec: exportSpecOver(spec: spec, first: first, end: last),
          path: item.path);
      if (page case final page? when page.row == item.id) page.take(start, end);
    } catch (_) {
      _app.postNotice(l10n.exportQueueNotWaiting, error: true);
    }
    refresh();
  }

  ExportSource? get shown {
    final item = looked;
    if (item == null || page?.row == item.id) return _ui.exportSource.value;
    final comp = _compOf(item);
    if (comp == null) return null;
    return ExportSource(comp, (at, playback) {
      final spec = exportQueueSpec(id: item.id);
      return spec == null
          ? null
          : _sampled(spec, rangeOf(item), at, playback,
              size: (item.facts.width, item.height),
              fps: item.fps,
              frames: item.facts.frames);
    }, range: rangeOf(item));
  }

  ExportSource? get shownBeside {
    if (pair case (final list, final file)) {
      final of = list.group;
      return ExportSource(of.comp, (at, playback) {
        final spec = file.draft!.spec;
        final fps = of.rateOf(spec);
        final most = of.spansOf(file).map((s) => s.$3 - s.$2).reduce(max);
        return _sampled(spec, of.range, at, playback,
            size: of.sizeOf(spec),
            fps: fps,
            frames: (most * fps / of.fps).round());
      }, range: of.range);
    }
    return null;
  }

  static BridgeExportSpec? _sampled(
      BridgeExportSpec spec, (int, int) range, int at, bool playback,
      {required (int, int) size, required double fps, required int frames}) {
    final (first, last) = range;
    if (at < first ||
        at >= last ||
        !exportFormatCaps(codec: spec.codec).video) {
      return null;
    }
    final (width, height) = size;
    final pixels = width * height * 4;
    final ahead = (96 * 1024 * 1024 ~/ pixels.clamp(1, 1 << 32)).clamp(1, 16);
    return exportSpecSample(
        spec: spec,
        first: playback || spec.fps > 0 ? at : (at - 2).clamp(first, at),
        end: playback ? (at + ahead).clamp(at + 1, last) : at + 1,
        width: width,
        height: height,
        fps: fps,
        frames: frames);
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
      Object? cause;
      try {
        final comp = source;
        if (comp != null) {
          ok = restart
              ? comp.restartExport(id: id)
              : comp.updateExportSnapshot(id: id);
        }
      } catch (error) {
        cause = error;
      }
      if (!ok) {
        _app.postNotice(l10n.exportRefreshRefused, error: true, cause: cause);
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
      leaveComp();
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
    if (opened.value case final editing?) {
      final item = items.where((i) => i.id == editing).firstOrNull;
      if (item?.state
          case null ||
              BridgeExportQueueState_Running() ||
              BridgeExportQueueState_Done()) {
        final lost = page?.row == editing && page!.drop();
        opened.value = null;
        if (lost && item != null) {
          _app.postNotice(
              l10n.exportStartedUnchanged(
                  item.path.split(RegExp(r'[/\\]')).last),
              error: true);
        }
      }
    }
    if (job?.id != _ran) {
      if (_ran == null) _following = _close();
      if (job == null) _following = false;
      if (job != null && _following) look.value = job.id;
      _ran = job?.id;
    }
    if (!_active) return;
    if (delivery.rewindFrame case final frame? when _following) {
      final current = _ui.selectedComp;
      if (current != null && current == _compOf(job)) {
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
        if (_following) {
          _drive(() => _front(comp, frame: state.image?.frame.toInt()));
        }
        notifyListeners();
      }
      if (state.image case final frame?) {
        final source = running;
        if (source == null) return;
        final decoded = await decodeExportFrame(frame.rgba, frame.width, frame.height);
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
    beside.dispose();
    _ui.playheadFrame.removeListener(_moved);
    _timer?.cancel();
    _clear();
    target.dispose();
    opened.dispose();
    for (final list in _lists) {
      list.dispose();
    }
    super.dispose();
  }
}
