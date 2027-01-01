// The export queue window: what is waiting, what is writing, what landed.
//
// **In plain terms.** Only one export can run at a time, so the rest wait in a
// list — and this is that list. Each row is one item: the composition it was
// made from, where it writes, and how far it has got. An item was photographed
// when it was added (docs/06 §7.1), so a row goes on writing what you queued
// however much the project changes afterwards.
//
// The one bridge call in a rebuild path would be asking for the queue, so it is
// not in one: the timer reads, and `build` draws what was read.
//
// **A graphics template's rows fold.** The rows queued together from one
// template share a group, and are drawn under one heading, shut until it is
// opened: how many are done, a bar across the run, and the failed ones. A
// shut run is dragged as one block.
//
// **How the drag is drawn follows the Motion setting** (docs/15 §8.1). At Full
// the row is carried and the rows it passes step aside. At Minimal and None
// nothing moves: an accent line marks the place the row would take, the same
// line an effect stack draws.

import 'dart:async';

import 'package:flutter/foundation.dart' show kIsWeb, setEquals;
import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/services.dart'
    show HardwareKeyboard, KeyDownEvent, KeyEvent, KeyUpEvent, LogicalKeyboardKey;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/finished.dart';
import 'package:lumit_flutter/src/rust/api/export/session.dart';
import 'package:lumit_flutter/src/rust/api/remote.dart';
import 'package:lumit_flutter/src/rust/api/shell.dart' show revealInFolder;
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart';
import '../panels/timeline_extras_frb.dart' show showMenuAt;
import '../state/remote_exports_frb.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/middle_ellipsis.dart';
import 'dialog_frame.dart';
import '../state/export_delivery.dart' show exportIsSound;
import '../state/export_plan.dart' show exportHalted;
import '../state/export_session.dart';
import '../state/external_links.dart';
import '../state/file_dialogs.dart' show pickFolder;
import '../state/media_library.dart' show assetName;
import 'export_dialog_frb.dart'
    show exportNumberWell, exportFormatLabel, exportFormatName;
import 'export_pick_frb.dart';
import 'export_queue_rows.dart';
import 'pro_window.dart' show writtenBytes;
import 'review_link_parts.dart' show reviewTag;
import 'settings_account.dart' show askBefore;
import 'status_line_frb.dart';

const double exportQueueWidth = 800;

const double exportQueueRow = 28;
const double exportQueueListMax = 320;

const double _runIndent = 18;

class _Line {
  const _Line({this.item, this.inRun = false, this.group, this.run = const []});

  final BridgeExportQueueItem? item;

  final bool inRun;

  final int? group;
  final List<BridgeExportQueueItem> run;

  /// What the line is known by across reads of the queue.
  String get key => item != null ? 'item-${item!.id}' : 'run-$group';
}

/// How often the window asks the engine how the queue is getting on: fast
/// enough to feel live, slow enough that asking is not itself work.
const Duration _pollInterval = Duration(milliseconds: 250);

class ExportQueuePanel extends StatelessWidget {
  const ExportQueuePanel({super.key});

  @override
  Widget build(BuildContext context) => LayoutBuilder(
        builder: (context, size) {
          final queue = ExportQueueBody(
            docked: true,
            list: null,
            move: null,
            onClose: () {},
          );
          if (size.maxWidth >= 260) return queue;
          return SingleChildScrollView(
            scrollDirection: Axis.horizontal,
            child: SizedBox(width: 260, child: queue),
          );
        },
      );
}

class ExportQueueBody extends StatefulWidget {
  /// The read seam, injected by tests so no engine has to hold a queue.
  final List<BridgeExportQueueItem> Function()? list;

  final void Function({required int id, required int index})? move;

  final List<BridgeRemoteJob> Function()? jobs;
  final List<BridgeComputer> Function()? computers;
  final VoidCallback onClose;

  final bool docked;

  const ExportQueueBody(
      {super.key, this.docked = false,
      required this.list,
      required this.move,
      this.jobs,
      this.computers,
      required this.onClose});

  @override
  State<ExportQueueBody> createState() => _ExportQueueState();
}

class _ExportQueueState extends State<ExportQueueBody> {
  List<BridgeExportQueueItem> _items = const [];
  Timer? _poll;
  ExportSession? _session;
  void _received() => _refresh(poll: true);

  void _looked() {
    if (mounted) setState(() {});
  }
  final _scroll = ScrollController();

  /// The open project's compositions by id, so a waiting row can open its
  /// settings. An item from a comp since deleted, or from another project,
  /// finds nothing here and keeps the settings it has.
  Map<String, CompositionReference> _comps = const {};

  List<_Line> _lines = const [];
  int _waitFrom = 0;
  int _doneFrom = 0;
  int? _newest;
  int? _copied;
  Timer? _copiedFor;
  final Set<int> _openRuns = {};

  /// A drag that is marked rather than carried: the line in hand, where the
  /// pointer went down, and the place it is aimed at. All null between drags,
  /// and never set while rows are carried.
  String? _markedKey;
  double _markedFrom = 0;
  int? _markedTo;

  /// When the window first saw each item running, and the frame it was on,
  /// for the time it has left.
  final Map<int, (DateTime, int)> _seenRunning = {};

  /// Whether the queue will start the next item by itself: false before
  /// Start, and after Stop after this one.
  bool _goesOn = false;

  List<BridgeRemoteJob> _jobs = const [];
  List<BridgeComputer> _computers = const [];

  final Map<String, (DateTime, int)> _jobRunning = {};

  Iterable<BridgeRemoteJob> get _sent => _jobs.where((j) => j.sent);
  BridgeRemoteJob? _doing(String job) => job.isEmpty
      ? null
      : _jobs.where((j) => !j.sent && j.job == job).firstOrNull;

  /// Jobs this computer does for another that have no place in its queue
  /// yet, while their files arrive.
  Iterable<BridgeRemoteJob> get _arriving => _jobs.where((j) =>
      !j.sent && !_items.any((item) => item.job == j.job));

  @override
  void initState() {
    super.initState();
    if (widget.docked && widget.list == null && !kIsWeb) {
      final session = _session = context.read<LumitUiState>().exportSession;
      session.rows.addListener(_received);
      session.look.addListener(_looked);
      session.watchQueue();
      scheduleMicrotask(session.refresh);
    } else {
      _refresh();
      _poll = Timer.periodic(_pollInterval, (_) => _refresh(poll: true));
    }
  }

  @override
  void dispose() {
    _session?.rows.removeListener(_received);
    _session?.look.removeListener(_looked);
    _session?.releaseQueue();
    _poll?.cancel();
    _copiedFor?.cancel();
    _scroll.dispose();
    super.dispose();
  }

  void _refresh({bool poll = false}) {
    if (!mounted) return;
    if (!poll && _session != null) {
      _session!.refresh();
      return;
    }
    final items = _session?.rows.value ?? (widget.list ?? exportQueueList)();
    if (_scheduled != null &&
        widget.list == null &&
        !setEquals(_scheduledIds, _pending(items))) {
      _unschedule();
    }
    final hadJobs = _jobs.isNotEmpty;
    try {
      if (items.isNotEmpty) {
        _comps = {
          for (final (comp, _) in context.read<LumitState>().comps())
            comp.internalid.toString(): comp,
        };
      }
    } catch (_) {
    }
    try {
      _goesOn = exportQueueGoesOn();
    } catch (_) {
    }
    try {
      _jobs = (widget.jobs ?? remoteJobs)();
      _computers = (widget.computers ?? remoteComputers)();
    } catch (_) {
    }
    if (poll && !hadJobs && _jobs.isEmpty && items.isEmpty && _items.isEmpty) return;
    setState(() {
      _items = items;
      _newest = items
          .where((row) =>
              row.state is BridgeExportQueueState_Done &&
              row.group == null &&
              row.job.isEmpty)
          .lastOrNull
          ?.id;
      _lines = _fold(_items);
      // A row that started exporting while it was in hand has lost the
      // gesture that would have ended the drag, so its mark is taken down
      // here.
      final marked = _lines.where((l) => l.key == _markedKey).firstOrNull;
      if (_markedKey != null && (marked == null || _blockOf(marked).isEmpty)) {
        _markedKey = null;
        _markedFrom = 0;
        _markedTo = null;
      }
    });
  }

  List<_Line> _fold(List<BridgeExportQueueItem> items) {
    final runs = <int, List<BridgeExportQueueItem>>{};
    for (final item in items) {
      if (item.group case final group?) (runs[group] ??= []).add(item);
    }
    _openRuns.retainAll(runs.keys);
    final lines = <_Line>[];
    for (final item in items) {
      final group = item.group;
      if (group == null) {
        lines.add(_Line(item: item));
        continue;
      }
      final run = runs.remove(group);
      if (run == null) continue;
      lines.add(_Line(group: group, run: run));
      if (_openRuns.contains(group)) {
        for (final row in run) {
          lines.add(_Line(item: row, inRun: true));
        }
      }
    }
    if (widget.docked) return _sorted(lines);
    _waitFrom = 0;
    _doneFrom = lines.length;
    return lines;
  }

  List<_Line> _sorted(List<_Line> lines) {
    final now = <_Line>[], waiting = <_Line>[];
    final done = <List<_Line>>[];
    var part = now;
    for (final line in lines) {
      if (!line.inRun) {
        final rows = line.item == null ? line.run : [line.item!];
        if (rows.every((r) => r.state is BridgeExportQueueState_Done)) {
          done.add(part = []);
        } else {
          part = line.item == null ||
                  line.item!.state is BridgeExportQueueState_Waiting
              ? waiting
              : now;
        }
      }
      part.add(line);
    }
    _waitFrom = now.length;
    _doneFrom = now.length + waiting.length;
    return [...now, ...waiting, for (final part in done.reversed) ...part];
  }

  /// The items a drag of [line] moves: a waiting item, or the waiting rows of
  /// a shut run. Empty for a line that cannot be picked up.
  List<int> _blockOf(_Line line) {
    if (line.item case final item?) {
      return item.state is BridgeExportQueueState_Waiting ? [item.id] : const [];
    }
    if (_openRuns.contains(line.group)) return const [];
    return [
      for (final item in line.run)
        if (item.state is BridgeExportQueueState_Waiting && !item.held) item.id,
    ];
  }

  /// Move the line at [from] to the place [to] in the list without it, the
  /// index `onReorderItem` gives. Its items land before the first item of the
  /// line now at [to], or last. Each is moved on its own, in the order that
  /// keeps the block's own order.
  void _moveLines(int from, int to) {
    final lines = _lines;
    if (from < 0 || from >= lines.length) return;
    final block = _blockOf(lines[from]);
    if (block.isEmpty) return;
    final rest = [...lines]..removeAt(from);
    final order = [for (final item in _items) item.id];
    final after = [
      for (final id in order)
        if (!block.contains(id)) id,
    ];
    int? anchor;
    if (to < rest.length - (lines.length - _doneFrom)) {
      final line = rest[to];
      anchor = line.item?.id ??
          line.run.map((i) => i.id).where((id) => !block.contains(id)).firstOrNull;
    }
    var at = anchor == null ? after.length : after.indexOf(anchor);
    if (at < 0) at = after.length;
    after.insertAll(at, block);
    final down = after.indexOf(block.first) > order.indexOf(block.first);
    try {
      for (final id in down ? block.reversed : block) {
        (widget.move ?? exportQueueMove)(id: id, index: after.indexOf(id));
      }
    } catch (_) {
      // The queue turned over under the drag; re-reading is the recovery.
    }
    _refresh();
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    final carries = scope.motion.carries && !widget.docked;
    final waiting = _pending(_items).length;
    final active = widget.docked && _items.any((row) => row.state is BridgeExportQueueState_Running);
    final queuedNext = _items.any((row) => row.state is BridgeExportQueueState_Waiting && row.armed && !row.held);
    final done = _items
        .where((item) => item.state is BridgeExportQueueState_Done)
        .length;
    // Sent exports count where they stand, and they head a group each for
    // the computer doing them. With none, the list is this computer's alone
    // and has no headings.
    final sent = _sent.toList();
    final arriving = _arriving.toList();
    final others = {for (final job in sent) job.other: job.otherName};
    final sentWaiting = sent.where((j) => switch (j.stage) {
          BridgeRemoteStage.away ||
          BridgeRemoteStage.checking ||
          BridgeRemoteStage.sending ||
          BridgeRemoteStage.queued =>
            true,
          BridgeRemoteStage.paused => j.frame == 0,
          _ => false,
        });
    final sentDone =
        sent.where((j) => j.stage == BridgeRemoteStage.done).length;
    final arrivingWaiting = arriving
        .where((j) =>
            !remoteEnded(j.stage) && j.stage != BridgeRemoteStage.exporting)
        .length;
    final arrivingDone =
        arriving.where((j) => j.stage == BridgeRemoteStage.done).length;
    final empty = _items.isEmpty && sent.isEmpty && arriving.isEmpty;
    final left = widget.docked ? _session?.delivery.left : null;

    return Focus(
        autofocus: !widget.docked,
        onKeyEvent: _menuKey,
        child: DialogFrame(
          width: exportQueueWidth,
          docked: widget.docked,
          children: [
            if (!widget.docked)
              dialogTitleBar(
                t,
                title: l10n.exportQueueTitle,
                onClose: widget.onClose,
                keyPrefix: 'export-queue',
              ),
            GestureDetector(
                behavior: HitTestBehavior.translucent,
                onTap: _session?.pickComposition,
                onSecondaryTapUp: (up) => _queueMenu(up.globalPosition),
                child: Padding(
                  padding: exportBodyPaddingForQueue,
                  child: empty
                      ? SizedBox(
                          height: exportQueueRow,
                          child: Align(
                            alignment: Alignment.center,
                            child: Text(l10n.exportQueueEmpty,
                                key: const ValueKey('export-queue-empty'),
                                style: t.body.copyWith(color: t.textMuted)),
                          ),
                        )
                      : ConstrainedBox(
                          constraints: BoxConstraints(
                              maxHeight: widget.docked
                                  ? double.infinity
                                  : exportQueueListMax),
                          child: CustomScrollView(
                            controller: _scroll,
                            shrinkWrap: !widget.docked,
                            slivers: [
                              if (others.isNotEmpty &&
                                  (_items.isNotEmpty || arriving.isNotEmpty))
                                SliverToBoxAdapter(
                                  child: _heading(
                                      t, l10n.deviceThisComputer, null,
                                      first: true),
                                ),
                              // Another computer's exports with no place in the
                              // queue are those from before Lumit last started,
                              // older than any row in it, so they come first.
                              SliverList.list(children: [
                                for (final job in arriving) _jobRow(t, job),
                              ]),
                              if (carries)
                                SliverReorderableList(
                                  itemCount: _lines.length,
                                  itemBuilder: (context, index) =>
                                      _row(t, _lines[index], index),
                                  // `onReorderItem` gives the place the row lands in
                                  // the list without it.
                                  onReorderItem: _moveLines,
                                  proxyDecorator: (child, index, animation) =>
                                      _lifted(t, child),
                                )
                              else
                                SliverList.builder(
                                  itemCount: _lines.length,
                                  findChildIndexCallback: (key) {
                                    final at = _lines
                                        .indexWhere((l) => _rowKey(l) == key);
                                    return at < 0 ? null : at;
                                  },
                                  itemBuilder: (context, index) =>
                                      _markedRow(t, _lines[index], index),
                                ),
                              for (final MapEntry(key: id, value: name)
                                  in others.entries) ...[
                                SliverToBoxAdapter(
                                  child: _heading(
                                      t,
                                      _computers
                                              .where((c) => c.id == id)
                                              .firstOrNull
                                              ?.name ??
                                          name,
                                      _computers
                                          .where((c) => c.id == id)
                                          .firstOrNull,
                                      first: _items.isEmpty &&
                                          arriving.isEmpty &&
                                          id == others.keys.first),
                                ),
                                SliverList.list(children: [
                                  for (final job in sent)
                                    if (job.other == id) _jobRow(t, job),
                                ]),
                              ],
                            ],
                          ),
                        ),
                )),
            GestureDetector(
                behavior: HitTestBehavior.translucent,
                onSecondaryTapUp: (up) => _queueMenu(up.globalPosition),
                child: dialogFooter(
                  t,
                  stacked: widget.docked,
                  summary: empty
                      ? ''
                      : [
                          if (left != null) exportLeftAlone(left),
                          if (!widget.docked)
                            l10n.exportQueueSummary(
                              '${waiting + sentWaiting.length + arrivingWaiting}',
                              '${done + sentDone + arrivingDone}'),
                          if (_moving case final moving?) moving,
                        ].join(' · '),
                  keyPrefix: 'export-queue',
                  actions: [
                    if (widget.docked && !active &&
                        !kIsWeb &&
                        !_goesOn &&
                        (waiting > 0 || _scheduled != null))
                      LumitTooltip(
                        message: l10n.exportKeepOpen,
                        child: HouseButton(
                          onPressed:
                              _scheduled == null ? _schedule : _unschedule,
                          child: Text(_scheduled == null
                              ? l10n.exportSchedule
                              : '${l10n.exportUnschedule}  ${_clock(_scheduled!)}'),
                        ),
                      ),
                    HouseButton(
                      key: const ValueKey('export-queue-add'),
                      padding: const EdgeInsets.symmetric(horizontal: 12),
                      onPressed: () => showExportPickFrb(context: context),
                      child: Text(l10n.exportQueueAddComps),
                    ),
                    if (!widget.docked)
                      HouseButton(
                        key: const ValueKey('export-queue-dismiss'),
                        padding: const EdgeInsets.symmetric(horizontal: 12),
                        onPressed: widget.onClose,
                        child: Text(l10n.close),
                      ),
                    if (active && waiting > 0)
                      HouseButton(
                        onPressed: () {
                          queuedNext ? exportQueueStopAfter() : _start();
                          _refresh();
                        },
                        child: Text(queuedNext ? l10n.exportQueueStopAfter : l10n.exportQueueContinue),
                      )
                    else if (!active)
                    HouseButton(
                      key: const ValueKey('export-queue-start'),
                      primary: true,
                      padding: const EdgeInsets.symmetric(horizontal: 16),
                      onPressed: waiting == 0 || _goesOn ? null : _start,
                      child: Text(widget.docked ? l10n.exportQueueStartRun : l10n.exportQueueStart),
                    ),
                  ],
                )),
          ],
        ));
  }

  /// The queue's menu from the keyboard, as the menu key or Shift+F10 opens
  /// one: at the foot of the window, where its right-click lands. Its rows
  /// then answer the arrows and Enter as every menu's do.
  KeyEventResult _menuKey(FocusNode node, KeyEvent event) {
    final box = context.findRenderObject();
    if (!_asksMenu(event) || box is! RenderBox) {
      return KeyEventResult.ignored;
    }
    _queueMenu(box.localToGlobal(Offset(24, box.size.height - 24)));
    return KeyEventResult.handled;
  }

  static Timer? _alarm;
  static DateTime? _scheduled;
  static Set<int> _scheduledIds = {};

  static String _clock(DateTime time) =>
      "${time.hour.toString().padLeft(2, '0')}:${time.minute.toString().padLeft(2, '0')}";

  static void _unschedule() {
    _alarm?.cancel();
    _alarm = null;
    _scheduled = null;
    _scheduledIds = {};
  }

  static Set<int> _pending(List<BridgeExportQueueItem> items) => {
        for (final item in items)
          if (item.state is BridgeExportQueueState_Waiting && !item.held) item.id,
      };

  Future<void> _schedule() async {
    final ids = _pending(_items);
    if (ids.isEmpty) return;
    final suggested = DateTime.now().add(const Duration(minutes: 30));
    var hour = suggested.hour;
    var minute = suggested.minute;
    final time = await showLumitModal<DateTime>(
      context: context,
      id: 'export-schedule',
      builder: (close) => FloatSurface(
        width: 320,
        child: StatefulBuilder(builder: (context, edit) {
          final t = ThemeScope.of(context).theme;
          Widget field(int value, int max, ValueChanged<int> update) =>
              SizedBox(
                width: exportNumberWell,
                height: dialogControlHeight,
                child: DragValueField(
                  value: value,
                  min: 0,
                  max: max,
                  fill: t.surface0,
                  onChanged: (v) => edit(() => update(v.toInt())),
                ),
              );
          final now = DateTime.now();
          DateTime when(int offset) =>
              DateTime(now.year, now.month, now.day + offset, hour, minute);
          final next = when(0).isAfter(now) ? when(0) : when(1);
          return Padding(
            padding: const EdgeInsets.all(dialogPadding),
            child: Column(mainAxisSize: MainAxisSize.min, children: [
              Row(children: [
                Expanded(child: FittedText(l10n.exportSchedule, t.bodyPrimary)),
                field(hour, 23, (v) => hour = v),
                Text(' : ', style: dialogMono(t)),
                field(minute, 59, (v) => minute = v),
              ]),
              const SizedBox(height: 12),
              Row(children: [
                Expanded(
                    child: FittedText(
                        '${next.toIso8601String().substring(0, 10)}  ${_clock(next)}',
                        dialogMono(t))),
                HouseButton(
                    small: true,
                    frameless: true,
                    onPressed: () => close(null),
                    child: Text(l10n.cancel)),
                HouseButton(
                    small: true,
                    primary: true,
                    onPressed: () => close(next),
                    child: Text(l10n.apply)),
              ]),
            ]),
          );
        }),
      ),
    );
    if (!mounted ||
        time == null ||
        !time.isAfter(DateTime.now()) ||
        !setEquals(ids, _pending(exportQueueList()))) {
      return;
    }
    _unschedule();
    _scheduled = time;
    _scheduledIds = ids;
    _alarm = Timer(time.difference(DateTime.now()), () {
      _unschedule();
      if (!setEquals(ids, _pending(exportQueueList())) || exportQueueGoesOn()) {
        return;
      }
      _session?.keep();
      exportQueueStart();
      statusLineExportStarted.value++;
      if (mounted) _refresh();
    });
    _refresh();
  }

  void _start() {
    if (_session?.keep() == false) return;
    _unschedule();
    exportQueueStart();
    // Wake the status line, which polls only while an export is live.
    statusLineExportStarted.value++;
    _refresh();
  }

  /// Move a waiting item to another place in the list. The engine refuses
  /// anything else — running, run, or gone — and its refusal needs no notice
  /// here, because the list that comes back is the answer.
  void _move(int from, int to) {
    final items = _items;
    if (from < 0 || from >= items.length) return;
    try {
      (widget.move ?? exportQueueMove)(id: items[from].id, index: to);
    } catch (_) {
      // The queue turned over under the drag; re-reading is the recovery.
    }
    _refresh();
  }

  /// One item's row, and — while it is waiting — the grip that moves it.
  ///
  /// Not a bare `Draggable`: inside a scrolling list that loses the gesture to
  /// the list itself, and this also scrolls the list when the row is carried
  /// past its edge.
  static Key _rowKey(_Line line) =>
      ValueKey<String>('export-queue-row-${line.key}');

  Widget _row(LumitTheme t, _Line line, int index) {
    final row = _lineFace(t, line);
    return KeyedSubtree(
      key: _rowKey(line),
      child: _blockOf(line).isNotEmpty
          // The row is picked up anywhere along it, not only where there
          // happens to be a letter: a row of text and gaps hit-tests only on
          // its text, and half of it would be dead to the grip.
          ? ReorderableDragStartListener(
              index: index,
              child: Listener(behavior: HitTestBehavior.opaque, child: row),
            )
          : row,
    );
  }

  Widget _markedRow(LumitTheme t, _Line entry, int index) {
    final row = _lineFace(t, entry);
    final from = _lines.indexWhere((l) => l.key == _markedKey);
    final to = _markedTo;
    final marked = from >= 0 && to == index && to != from;
    final below = marked && index > from;
    final line = BorderSide(color: t.m.drop, width: 2);
    final face = DecoratedBox(
        key: marked ? const ValueKey('export-queue-drop-line') : null,
        // Foreground, so the line sits over the row rather than under it,
        // and always in the tree so a row is not rebuilt by being aimed at.
        position: DecorationPosition.foreground,
        decoration: BoxDecoration(
          border: !marked
              ? null
              : below
                  ? Border(bottom: line)
                  : Border(top: line),
        ),
        child: _blockOf(entry).isNotEmpty
            ? GestureDetector(
                supportedDevices: dragDevices,
                behavior: HitTestBehavior.opaque,
                // From where the pointer went down, not from where the drag
                // was recognised: the distance in between is part of how far
                // the row has been taken.
                dragStartBehavior: DragStartBehavior.down,
                onVerticalDragStart: (d) => setState(() {
                  _markedKey = entry.key;
                  _markedFrom = d.localPosition.dy + _scroll.offset;
                  _markedTo = index;
                }),
                onVerticalDragUpdate: (d) {
                  final at = _lines.indexWhere((l) => l.key == _markedKey);
                  if (at < 0) return;
                  final position = _scroll.position;
                  final viewport = position.context.storageContext.findRenderObject();
                  if (viewport is RenderBox) {
                    final y = viewport.globalToLocal(d.globalPosition).dy;
                    final edge = position.viewportDimension - 12;
                    final step = y < 12 ? y - 12 : y > edge ? y - edge : 0.0;
                    if (step != 0) {
                      _scroll.jumpTo((_scroll.offset + step.clamp(-12.0,12.0))
                          .clamp(position.minScrollExtent, position.maxScrollExtent));
                    }
                  }
                  final travel = d.localPosition.dy + _scroll.offset - _markedFrom;
                  final next = (at + (travel / (widget.docked ? _dockedHeight : exportQueueRow)).round())
                      .clamp(_waitFrom, _doneFrom - 1);
                  if (next != _markedTo) setState(() => _markedTo = next);
                },
                onVerticalDragEnd: (_) {
                  final at = _lines.indexWhere((l) => l.key == _markedKey);
                  final next = _markedTo;
                  _endMarked();
                  if (at >= 0 && next != null && next != at) {
                    _moveLines(at, next);
                  }
                },
                onVerticalDragCancel: _endMarked,
                child: ColoredBox(color: _markedKey == entry.key ? t.m.raised : t.m.raised.withValues(alpha: 0), child: row),
              )
            : row,
    );
    if (!widget.docked) return KeyedSubtree(key: _rowKey(entry), child: face);
    final waits = index == _waitFrom && _doneFrom > _waitFrom;
    return Column(
      key: _rowKey(entry),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (waits || index == _doneFrom) _part(t, done: !waits, first: index == 0),
        KeyedSubtree(key: const ValueKey('row'), child: face),
      ],
    );
  }

  Widget _part(LumitTheme t, {required bool done, required bool first}) =>
      Padding(
        padding: EdgeInsets.fromLTRB(8, first ? 0 : 12, 0, 2),
        child: SizedBox(
          height: 24,
          child: Row(children: [
            Expanded(
              child: Row(children: [
                Flexible(
                  child: FittedText(
                      done ? l10n.exportQueueDone : l10n.exportQueueWaiting,
                      t.small.copyWith(color: t.textSecondary)),
                ),
                if (!done) ...[
                  const SizedBox(width: 6),
                  Text('${_pending(_items).length}',
                      style: dialogMono(t).copyWith(color: t.textMuted)),
                ],
              ]),
            ),
            if (done)
              HouseButton(
                key: const ValueKey('export-queue-clear'),
                small: true,
                frameless: true,
                onPressed: _clearDone,
                child: Text(l10n.exportQueueRemoveFinished),
              ),
          ]),
        ),
      );

  void _endMarked() {
    if (!mounted) return;
    setState(() {
      _markedKey = null;
      _markedFrom = 0;
      _markedTo = null;
    });
  }

  Widget _lineFace(LumitTheme t, _Line line) {
    final item = line.item;
    if (item == null) return _runFace(t, line);
    final face = _rowFace(t, item);
    final row = _session == null ? _opensFolder(item, face) : face;
    return line.inRun
        ? Padding(
            padding: const EdgeInsetsDirectional.only(start: _runIndent),
            child: row)
        : row;
  }

  Widget _runFace(LumitTheme t, _Line line) {
    final group = line.group!;
    final run = line.run;
    final open = _openRuns.contains(group);
    var done = 0;
    var failed = 0;
    var progress = 0.0;
    for (final item in run) {
      switch (item.state) {
        case BridgeExportQueueState_Done():
          done++;
          progress += 1;
        case BridgeExportQueueState_Failed():
          failed++;
        case BridgeExportQueueState_Running(:final frame, :final total)
            when total > 0:
          progress += frame / total;
        default:
      }
    }
    return GestureDetector(
      key: ValueKey<String>('export-queue-run-$group'),
      behavior: HitTestBehavior.opaque,
      onTap: () => setState(() {
        if (!_openRuns.remove(group)) _openRuns.add(group);
        _lines = _fold(_items);
      }),
      onSecondaryTapDown: (press) => _runMenu(line, press.globalPosition),
      child: HoverFill(
        child: SizedBox(
          height: exportQueueRow,
          child: Row(
            children: [
              SizedBox(
                width: _runIndent,
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: TwirlTurn(
                    open: open,
                    child: glyph.LumitIcon(
                      open ? LumitIcons.collapse : LumitIcons.expand,
                      size: 12,
                      colour: t.textMuted,
                    ),
                  ),
                ),
              ),
              Expanded(
                child: FittedText(
                    l10n.exportQueueRun(run.first.groupName, run.length),
                    t.bodyPrimary),
              ),
              const SizedBox(width: 10),
              SizedBox(
                width: widget.docked ? 112 : 260,
                child: Row(
                  key: ValueKey<String>('export-queue-run-status-$group'),
                  children: [
                    Text(l10n.exportQueueRunDone(done, run.length),
                        style: dialogMono(t)),
                    const SizedBox(width: 8),
                    Expanded(
                      child: HouseProgressBar(
                          fraction: run.isEmpty ? 0 : progress / run.length),
                    ),
                    if (failed > 0) ...[
                      const SizedBox(width: 8),
                      Text(l10n.exportQueueRunFailed(failed),
                          style: dialogMono(t).copyWith(color: t.error)),
                    ],
                  ],
                ),
              ),
              if (!widget.docked)
                const SizedBox(width: 8 + 2 * (dialogCloseGlyph + 8)),
            ],
          ),
        ),
      ),
    );
  }

  void _runMenu(_Line line, Offset at) {
    final run = line.run;
    final running =
        run.any((item) => item.state is BridgeExportQueueState_Running);
    final waiting = [
      for (final item in run)
        if (item.state is BridgeExportQueueState_Waiting && !item.held) item.id,
    ];
    final done = [
      for (final item in run)
        if (item.state is BridgeExportQueueState_Done) item,
    ];
    final failed = [
      for (final item in run)
        if (item.state is BridgeExportQueueState_Failed) item.id,
    ];
    final shown = done.lastOrNull?.path ?? run.first.path;
    unawaited(showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        Widget row(String id, String label, VoidCallback? press) => commandRow(
            label,
            press == null
                ? null
                : () {
                    press();
                    _refresh();
                  },
            () => close(null),
            id: 'export-queue-run-menu-$id');
        return [
          if (running) _stopAfterRow(() => close(null)),
          row(
              'cancel',
              l10n.exportQueueCancelWaiting,
              waiting.isEmpty
                  ? null
                  : () {
                      for (final item in exportQueueList()) {
                        if (waiting.contains(item.id) &&
                            item.state is BridgeExportQueueState_Waiting) {
                          exportQueueRemove(id: item.id);
                        }
                      }
                    }),
          row(
              'clear',
              l10n.exportQueueRemoveFinished,
              done.isEmpty
                  ? null
                  : () {
                      for (final item in done) {
                        exportQueueRemove(id: item.id);
                      }
                    }),
          row(
              'again',
              l10n.exportQueueAgainFailed,
              failed.isEmpty
                  ? null
                  : () {
                      for (final id in failed) {
                        if (exportQueueAgain(id: id) != null) {
                          exportQueueRemove(id: id);
                        }
                      }
                    }),
          if (!kIsWeb)
            row('folder', l10n.projectShowInFolder, () {
              if (revealInFolder(path: shown)) return;
              final cut = shown.lastIndexOf(RegExp(r'[/\\]'));
              if (cut > 0) revealInFolder(path: shown.substring(0, cut));
            }),
        ];
      },
    ));
  }

  /// The row while it is being carried: the panel's own surface under an
  /// accent edge, rather than the Material card the default lift draws.
  Widget _lifted(LumitTheme t, Widget child) => DecoratedBox(
        decoration: BoxDecoration(color: t.m.raised),
        child: DecoratedBox(
          position: DecorationPosition.foreground,
          decoration: t.m.pickRing(selected: true, radius: 0)!,
          child: child,
        ),
      );

  /// A finished row opens the folder its file is in, with a tooltip saying so.
  /// Every other row is handed back as it is: there is no file to show yet.
  /// The remove mark still takes its own click, being the deeper of the two.
  Widget _opensFolder(BridgeExportQueueItem item, Widget row) =>
      item.state is! BridgeExportQueueState_Done ||
              item.facts.missing ||
              kIsWeb
          ? row
          : LumitTooltip(
              message: l10n.projectShowInFolder,
              child: HoverFill(
                child: GestureDetector(
                  key: ValueKey<String>('export-queue-open-${item.id}'),
                  behavior: HitTestBehavior.opaque,
                  onTap: () => revealInFolder(path: item.path),
                  child: row,
                ),
              ),
            );

  static const _dockedHeight = 48.0;

  Widget _dockedRow(LumitTheme t, BridgeExportQueueItem item, double lit) {
    final id = item.id;
    final active = item.state is BridgeExportQueueState_Running;
    final waiting = item.state is BridgeExportQueueState_Waiting;
    final own = item.job.isEmpty;
    final done = own && item.state is BridgeExportQueueState_Done;
    final ready = done && !kIsWeb && !item.facts.missing;
    final newest = ready && !item.facts.earlier && id == _newest;
    final comp = _compOf(item);
    final stale = item.facts.edited && comp != null;
    final picked = _session?.looked?.id == id;
    final spec = ThemeScope.of(context).motion.swap;
    final halted = exportHalted(item);
    final failure = halted
        ? exportHaltedWhy(item)
        : item.state is BridgeExportQueueState_Failed
            ? _status(item)
            : null;
    final along = _along(item);
    final second = failure ??
        (done
            ? exportDoneLine(item)
            : waiting && stale
                ? l10n.exportEditedSince
                : [
                    if (_paused(item)) l10n.remotePaused,
                    exportFormatName(item.codec),
                    if (item.height > 0 && !exportIsSound(item.codec))
                      '${item.height}p',
                  ].join(' · '));
    final line = Text(second,
        key: ValueKey<String>('export-queue-line-$id'),
        maxLines: failure == null ? 1 : 3,
        overflow: TextOverflow.ellipsis,
        style: t.small.copyWith(
            color: failure != null || done && item.facts.missing
                ? t.warning
                : t.textMuted));
    return AnimatedContainer(
      key: ValueKey<String>('export-queue-item-$id'),
      duration: spec.duration,
      curve: spec.curve,
      padding: const EdgeInsets.symmetric(horizontal: 8),
      decoration: BoxDecoration(
        borderRadius: BorderRadius.circular(t.m.rSm),
        color: t.textPrimary.withValues(
            alpha: picked ? 0.11 : active ? 0.075 : 0.035 * lit),
      ),
      child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Container(
              constraints: const BoxConstraints(minHeight: _dockedHeight),
              padding: const EdgeInsets.symmetric(vertical: 5),
              child: Row(children: [
                ExportRowPicture(
                  item: item,
                  live: _session,
                  onOpen: ready && canOpenExport(item.path)
                      ? () => _openFile(item.path)
                      : null,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                      mainAxisAlignment: MainAxisAlignment.center,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Row(children: [
                          Expanded(
                            child: MiddleEllipsis(
                              item.also.isEmpty
                                  ? _leaf(item.path)
                                  : '${_leaf(item.path)} ${l10n.exportQueueAlsoMore(item.also.length)}',
                              style: t.body,
                              tip: [item.compName, item.path, ...item.also]
                                  .join('\n'),
                            ),
                          ),
                          if (_doing(item.job) case final job?) ...[
                            const SizedBox(width: 6),
                            Flexible(child: reviewTag(t, job.otherName)),
                          ],
                          if (along != null) ...[
                            const SizedBox(width: 8),
                            _percent(t, along.at,
                                key: ValueKey<String>(
                                    'export-queue-status-$id')),
                          ] else if (active || !own) ...[
                            const SizedBox(width: 8),
                            ConstrainedBox(
                                constraints:
                                    const BoxConstraints(maxWidth: 112),
                                child: _statusFace(t, item)),
                          ],
                        ]),
                        SizedBox(height: along == null ? 2 : 4),
                        if (along != null) ...[
                          HouseProgressBar(
                              fraction: along.at,
                              height: 3,
                              sheen: !_paused(item)),
                          const SizedBox(height: 2),
                        ],
                        if (failure ?? along?.encoder case final hint?
                            when hint.isNotEmpty)
                          LumitTooltip(message: hint, child: line)
                        else
                          line,
                      ]),
                ),
                if (waiting && own && stale)
                  HouseButton(
                    key: ValueKey<String>('export-queue-update-$id'),
                    small: true,
                    onPressed: () {
                      _takeEdit(item);
                      _refresh();
                    },
                    child: Text(l10n.exportUpdate),
                  )
                else if (waiting || failure != null)
                  _actionMark(t, item),
                if (ready && !newest)
                  exportMark(
                      t,
                      _copied == id ? LumitIcons.tick : LumitIcons.copy,
                      _copied == id ? l10n.exportCopied : l10n.exportCopyFile,
                      () => unawaited(_copy(id)),
                      key: ValueKey<String>('export-queue-copy-$id')),
                if (done)
                  Builder(
                    builder: (context) =>
                        exportMark(t, LumitIcons.more, l10n.exportPresetMore, () {
                      final box = context.findRenderObject()! as RenderBox;
                      _showMenu(t, item,
                          box.localToGlobal(Offset(0, box.size.height)));
                    }),
                  )
                else if (!active)
                  exportMark(t, LumitIcons.close, l10n.exportQueueRemove, () {
                    exportQueueRemove(id: id);
                    _refresh();
                  }),
              ]),
            ),
            if (halted)
              Padding(
                padding: EdgeInsetsDirectional.only(
                    start: exportRowPicture.width + 10, bottom: 10),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                        l10n.exportFramesKept('${item.stopped!.frames}',
                            '${item.stopped!.total}'),
                        key: ValueKey<String>('export-queue-kept-$id'),
                        style: t.small.copyWith(color: t.textMuted)),
                    const SizedBox(height: 8),
                    Wrap(spacing: 8, runSpacing: 6, children: [
                      HouseButton(
                        key: ValueKey<String>('export-queue-carry-$id'),
                        small: true,
                        onPressed: () => _carryOn(item),
                        child: Text(l10n.exportCarryOn),
                      ),
                      if (item.stopped!.full)
                        HouseButton(
                          key: ValueKey<String>('export-queue-move-$id'),
                          small: true,
                          onPressed: () => unawaited(_elsewhere(item)),
                          child: Text(l10n.exportChangeFolder),
                        )
                      else if (item.fault != null && comp != null)
                        HouseButton(
                          key: ValueKey<String>('export-queue-layer-$id'),
                          small: true,
                          onPressed: () => _session?.showLayer(item),
                          child: Text(l10n.exportShowLayer),
                        ),
                    ]),
                  ],
                ),
              ),
            if (item.partly case final part? when !kIsWeb)
              Padding(
                padding: EdgeInsetsDirectional.only(
                    start: exportRowPicture.width + 10, bottom: 10),
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: HouseButton(
                    key: ValueKey<String>('export-queue-part-$id'),
                    small: true,
                    onPressed: () => revealInFolder(path: part.finished.last),
                    child: Text(l10n.projectShowInFolder),
                  ),
                ),
              ),
            if (newest)
              Padding(
                padding: EdgeInsetsDirectional.only(
                    start: exportRowPicture.width + 10, bottom: 10),
                child: Wrap(spacing: 8, runSpacing: 6, children: [
                  HouseButton(
                    small: true,
                    onPressed: () => revealInFolder(path: item.path),
                    child: Text(l10n.projectShowInFolder),
                  ),
                  HouseButton(
                    key: ValueKey<String>('export-queue-copy-$id'),
                    small: true,
                    onPressed: () => unawaited(_copy(id)),
                    child: Text(_copied == id
                        ? l10n.exportCopied
                        : l10n.exportCopyFile),
                  ),
                  if (stale)
                    HouseButton(
                      key: ValueKey<String>('export-queue-again-$id'),
                      small: true,
                      onPressed: () {
                        _again(comp, item);
                        _refresh();
                      },
                      child: Text(l10n.remoteExportAgain),
                    ),
                ]),
              ),
          ]),
    );
  }

  void _carryOn(BridgeExportQueueItem item, [String? path]) {
    exportQueueCarryOn(id: item.id, path: path);
    statusLineExportStarted.value++;
    _refresh();
  }

  Future<void> _elsewhere(BridgeExportQueueItem item) async {
    final folder = await pickFolder();
    final spec = exportQueueSpec(id: item.id);
    if (folder == null || spec == null || !mounted) return;
    final path = '$folder/${_leaf(item.path)}';
    final taken = exportPathTaken(
        path: path,
        codec: item.codec,
        captions: spec.captions,
        also: spec.also,
        except: item.id);
    _carryOn(
        item,
        taken
            ? exportFreePath(
                path: path,
                codec: item.codec,
                captions: spec.captions,
                also: spec.also)
            : path);
  }

  Future<void> _copy(int id) async {
    if (!await copyExport(id) || !mounted) return;
    _copiedFor?.cancel();
    setState(() => _copied = id);
    _copiedFor = Timer(const Duration(milliseconds: 1600), () {
      if (mounted) setState(() => _copied = null);
    });
  }

  Future<void> _toProject(BridgeExportQueueItem item) async {
    final app = context.read<LumitState>();
    final files = await exportQueueFiles(id: item.id);
    if (files.isEmpty || !await app.importFootagePaths([files.first])) return;
    app.postNotice(l10n.exportToProjectDone(_leaf(item.path)));
  }

  int? _stepped;

  void _step(BridgeExportQueueItem from, int by) {
    final own = [
      for (final line in _lines)
        if (line.item case final item? when item.job.isEmpty) item,
    ];
    final at = own.indexWhere((item) => item.id == from.id) + by;
    if (at < 0 || at >= own.length) return;
    _session!.pick(own[at]);
    if (_session!.look.value == own[at].id) {
      setState(() => _stepped = own[at].id);
      WidgetsBinding.instance.addPostFrameCallback((_) => _stepped = null);
    }
  }

  Widget _rowFace(LumitTheme t, BridgeExportQueueItem item) => ExportKeyRow(
      open: (at) => _showMenu(t, item, at),
      press: _session == null ? null : () => _session!.pick(item),
      step: _session == null ? null : (by) => _step(item, by),
      back: _session?.pickComposition,
      wanted: _stepped == item.id,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: _session == null ? null : () => _session!.pick(item),
        onSecondaryTapDown: (press) => _showMenu(t, item, press.globalPosition),
        child: HoverMark(
          cursor: MouseCursor.defer,
          builder: (context, lit) => widget.docked ? _dockedRow(t, item, lit) : SizedBox(
            height: exportQueueRow,
            child: Row(
              key: ValueKey<String>('export-queue-item-${item.id}'),
              children: [
                ...[
                  SizedBox(
                    width: 150,
                    child: _named(t, item.compName, _doing(item.job)),
                  ),
                  const SizedBox(width: 10),
                  SizedBox(
                    width: 120,
                    child: LumitTooltip(
                      message: exportFormatLabel(item.codec),
                      child: FittedText(
                          item.preset.isEmpty
                              ? exportFormatLabel(item.codec)
                              : item.preset,
                          t.body.copyWith(color: t.textMuted)),
                    ),
                  ),
                  const SizedBox(width: 10),
                ],
                Expanded(
                  child: MiddleEllipsis(
                    item.also.isEmpty
                        ? _leaf(item.path)
                        : '${_leaf(item.path)} '
                            '${l10n.exportQueueAlsoMore(item.also.length)}',
                    style: dialogMono(t),
                    tip: [item.path, ...item.also].join('\n'),
                  ),
                ),
                const SizedBox(width: 10),
                SizedBox(
                    width: 260,
                    child: _statusFace(t, item)),
                const SizedBox(width: 8),
                IgnorePointer(
                  ignoring: lit <= 0 && item.state is! BridgeExportQueueState_Running,
                  child: Opacity(
                    opacity: lit > 0 || item.state is BridgeExportQueueState_Running ? 1 : 0,
                    child: Row(mainAxisSize: MainAxisSize.min, children: [
                      _actionMark(t, item),
                      LumitTooltip(
                        message: item.state is BridgeExportQueueState_Running
                            ? l10n.exportCancel
                            : l10n.exportQueueRemove,
                        child: HoverMark(
                          builder: (context, lit) => GestureDetector(
                            key: ValueKey<String>(
                                'export-queue-drop-${item.id}'),
                            behavior: HitTestBehavior.opaque,
                            onTap: () {
                              // Cancel while it writes, forget once it has stopped: one
                              // mark, because "take this off my list" is one wish.
                              if (item.state
                                  is BridgeExportQueueState_Running) {
                                exportQueueCancel(id: item.id);
                              } else {
                                exportQueueRemove(id: item.id);
                              }
                              _refresh();
                            },
                            child: SizedBox(
                              width: dialogCloseGlyph + 8,
                              height: exportQueueRow,
                              child: Center(
                                child: glyph.LumitIcon(
                                  LumitIcons.close,
                                  size: dialogCloseGlyph,
                                  colour: Color.lerp(
                                      t.textMuted, t.textPrimary, lit),
                                  semanticLabel: l10n.exportQueueRemove,
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ]),
                  ),
                ),
              ],
            ),
          ),
        ),
      ));

  CompositionReference? _compOf(BridgeExportQueueItem item) =>
      item.facts.elsewhere ? null : _comps[item.comp.toString()];

  bool _canRevise(BridgeExportQueueItem item) =>
      item.activity?.canRevise == true && _compOf(item) != null;

  String _resumeLabel(BridgeExportQueueItem item) =>
      !_canRevise(item) ? l10n.exportResumeOriginal :
      _session?.delivery.edited == false ? l10n.exportResume : l10n.exportResumeEdits;

  void _takeEdit(BridgeExportQueueItem item) {
    final comp = _compOf(item);
    Object? cause;
    try {
      if (comp != null && comp.updateExportSnapshot(id: item.id)) return;
    } catch (error) {
      cause = error;
    }
    context.read<LumitState>()
        .postNotice(l10n.exportRefreshRefused, error: true, cause: cause);
  }

  void _togglePause(BridgeExportQueueItem item) {
    _seenRunning.remove(item.id);
    if (_session case final session?) {
      session.toggle(item.id);
    } else if (item.held && _canRevise(item)) {
      _takeEdit(item);
    } else {
      exportQueuePause(id: item.id, paused: !item.held);
    }
  }

  Future<void> _openFile(String path) async {
    if (!await openExportFile(path) && mounted) {
      context.read<LumitState>().postNotice(l10n.couldNotOpen(assetName(path)), error: true);
    }
  }

  void _showMenu(LumitTheme t, BridgeExportQueueItem item, Offset at) {
    final comp = _compOf(item);
    final running = item.state is BridgeExportQueueState_Running;
    final waiting = item.state is BridgeExportQueueState_Waiting;
    final done = item.state is BridgeExportQueueState_Done;
    final index = _items.indexOf(item);
    final turns = [
      for (final row in _items)
        if (row.state is BridgeExportQueueState_Waiting) row.id,
    ];
    final job = item.job.isNotEmpty;
    final here = done && !item.facts.missing;
    final log = job && item.state is BridgeExportQueueState_Failed
        ? remoteLog(job: item.job)
        : null;
    unawaited(showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        Widget row(String id, String label, VoidCallback? press) => commandRow(
            label,
            press == null
                ? null
                : () {
                    press();
                    _refresh();
                  },
            () => close(null),
            id: 'export-queue-menu-$id');
        return [
          if (running) _stopAfterRow(() => close(null)),
          if (exportHalted(item)) ...[
            row('carry', l10n.exportCarryOn, () => _carryOn(item)),
            if (!kIsWeb)
              row('move', l10n.exportChangeFolder,
                  () => unawaited(_elsewhere(item))),
          ],
          if (waiting && !job && item.group == null && comp != null)
            row('refresh', l10n.exportRefreshEdit, () => _takeEdit(item)),
          if (waiting && !job && !exportHalted(item))
            row('hold', item.held ? l10n.remoteGoOn : l10n.remotePause,
                () => exportQueuePause(id: item.id, paused: !item.held)),
          if (running)
            row('pause', item.held ? _resumeLabel(item) : l10n.remotePause,
                () => _togglePause(item)),
          if (running && item.held && _canRevise(item))
            row('original', l10n.exportResumeOriginal,
                () => exportQueuePause(id: item.id, paused: false)),
          if (running && item.held && _canRevise(item) && _session != null)
            row('restart', l10n.exportRestart, () => _session!.toggle(item.id, restart:true)),
          if (done && canOpenExport(item.path))
            row('file', l10n.exportOpenFile,
                here ? () => _openFile(item.path) : null),
          if (done && !kIsWeb)
            row('open', l10n.projectShowInFolder,
                here ? () => revealInFolder(path: item.path) : null)
          else if (item.partly case final part? when !kIsWeb)
            row('open', l10n.projectShowInFolder,
                () => revealInFolder(path: part.finished.last)),
          if (done && !job && !kIsWeb) ...[
            row('copy', l10n.exportCopyFile,
                here ? () => unawaited(_copy(item.id)) : null),
            row(
                'project',
                l10n.exportToProject,
                here && context.read<LumitState>().project != null
                    ? () => unawaited(_toProject(item))
                    : null),
          ],
          if (log != null && log.isNotEmpty && !kIsWeb)
            row('log', l10n.remoteShowLog, () => revealInFolder(path: log)),
          // A failed row too, where its settings are what has to change. Not
          // for another computer's export, whose composition isn't here.
          if (!job && (waiting || item.state is BridgeExportQueueState_Failed))
            row(
                'settings',
                l10n.exportQueueSettingsEllipsis,
                comp == null
                    ? null
                    : () => openExportPage(
                        context: context, comp: comp, queued: item.id)),
          if (!running && !job)
            row(
                'duplicate',
                l10n.menuDuplicate,
                item.facts.kept || comp != null
                    ? () => _duplicateRow(item)
                    : null),
          if (!job && (done || item.state is BridgeExportQueueState_Failed))
            row(
                'again',
                item.group != null
                    ? l10n.exportQueueAgain
                    : l10n.remoteExportAgain,
                item.group != null
                    ? () {
                        if (exportQueueAgain(id: item.id) != null) {
                          exportQueueRemove(id: item.id);
                        }
                      }
                    : comp == null
                        ? null
                        : () => _again(comp, item)),
          if (waiting && turns.length > 1) ...[
            const MenuDivider(),
            row('top', l10n.moveToTop,
                turns.first == item.id ? null : () => _move(index, 0)),
            row(
                'bottom',
                l10n.moveToBottom,
                turns.last == item.id
                    ? null
                    : () => _move(index, _items.length - 1)),
          ],
          const MenuDivider(),
          row(
              'remove',
              running ? l10n.exportCancel : l10n.exportQueueRemove,
              () => running
                  ? exportQueueCancel(id: item.id)
                  : exportQueueRemove(id: item.id)),
        ];
      },
    ));
  }

  Widget _stopAfterRow(VoidCallback close) =>
      commandRow(l10n.exportQueueStopAfter, () {
        _goesOn ? exportQueueStopAfter() : exportQueueStart();
        _refresh();
      }, close, id: 'export-queue-menu-stop-after', ticked: !_goesOn);

  void _queueMenu(Offset at) {
    final running =
        _items.any((item) => item.state is BridgeExportQueueState_Running);
    final waiting =
        _items.any((item) => item.state is BridgeExportQueueState_Waiting);
    final last = _items
        .where((item) => item.state is BridgeExportQueueState_Done)
        .lastOrNull;
    unawaited(showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        Widget row(String id, String label, VoidCallback? press) =>
            commandRow(label, press, () => close(null),
                id: 'export-queue-menu-$id');
        return [
          if (!kIsWeb && !_goesOn && (waiting || _scheduled != null))
            row(
                'schedule',
                _scheduled == null
                    ? l10n.exportSchedule
                    : l10n.exportUnschedule,
                _scheduled == null ? _schedule : _unschedule),
          row('start', l10n.exportQueueStart,
              waiting && !_goesOn ? _start : null),
          if (running) _stopAfterRow(() => close(null)),
          const MenuDivider(),
          row('add', l10n.exportQueueAddComps,
              () => showExportPickFrb(context: context)),
          if (!kIsWeb)
            row('folder', l10n.projectShowInFolder,
                last == null ? null : () => revealInFolder(path: last.path)),
          row(
              'cancel-all',
              l10n.exportQueueCancelAll,
              running ||
                      waiting ||
                      _sent.any((j) => !remoteEnded(j.stage))
                  ? () => unawaited(_cancelAll())
                  : null),
          row(
              'clear',
              l10n.exportQueueRemoveFinished,
              last == null &&
                      !_jobs.any((job) => job.stage == BridgeRemoteStage.done)
                  ? null
                  : _clearDone),
        ];
      },
    ));
  }

  void _clearDone() {
    for (final item in _items) {
      if (item.state is BridgeExportQueueState_Done) {
        exportQueueRemove(id: item.id);
      }
    }
    for (final job in _jobs) {
      if (job.stage == BridgeRemoteStage.done) remoteRemove(job: job.job);
    }
    _refresh();
  }

  void _duplicateRow(BridgeExportQueueItem item) {
    final spec = exportQueueSpec(id: item.id);
    if (spec == null) return;
    final path = exportFreePath(
            path: item.path,
            codec: item.codec,
            captions: spec.captions,
            also: spec.also);
    final copy = exportQueueAgain(id: item.id);
    if (copy == null) return;
    try {
      exportQueueUpdate(id: copy, spec: spec, path: path);
    } catch (_) {
      exportQueueRemove(id: copy);
      rethrow;
    }
  }

  void _again(CompositionReference comp, BridgeExportQueueItem item) =>
      exportItemAgain(context, comp, item,
          over: item.state is! BridgeExportQueueState_Done);

  Widget _actionMark(LumitTheme t, BridgeExportQueueItem item) {
    final comp = _compOf(item);
    const size = Size(dialogCloseGlyph + 8, exportQueueRow);
    final open = item.state is BridgeExportQueueState_Waiting ||
        item.state is BridgeExportQueueState_Failed;
    final running = item.state is BridgeExportQueueState_Running;
    if (!running && (!open || comp == null)) return SizedBox.fromSize(size: size);
    final label = !running
        ? l10n.exportQueueSettings
        : item.held
            ? _resumeLabel(item)
            : _canRevise(item) ? l10n.remotePause : l10n.exportPauseOriginalOnly;
    final icon = !running
        ? LumitIcons.settings
        : item.held ? LumitIcons.play : LumitIcons.pause;
    return LumitTooltip(
      message: label,
      child: HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>(running
              ? 'export-queue-pause-${item.id}'
              : 'export-queue-settings-${item.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: () {
            if (running) {
              _togglePause(item);
              _refresh();
            } else if (comp != null) {
              openExportPage(context: context, comp: comp, queued: item.id);
            }
          },
          child: SizedBox.fromSize(
            size: size,
            child: Center(
              child: glyph.LumitIcon(
                icon,
                size: dialogCloseGlyph,
                colour: Color.lerp(t.textMuted, t.textPrimary, lit),
                semanticLabel: label,
              ),
            ),
          ),
        ),
      ),
    );
  }

  static bool _paused(BridgeExportQueueItem item) => switch (item.state) {
        BridgeExportQueueState_Running(:final paused) => paused,
        BridgeExportQueueState_Waiting() => item.held,
        _ => false,
      };

  ({double at, String encoder})? _along(BridgeExportQueueItem item) {
    if (item.state
        case BridgeExportQueueState_Running(
          :final frame,
          :final total,
          :final encoder
        )) {
      final d = _session?.delivery;
      if (d != null && d.active?.id == item.id && d.total > 0) {
        return (at: d.fraction, encoder: encoder);
      }
      if (total > 0) return (at: frame / total, encoder: encoder);
    }
    return null;
  }

  Widget _percent(LumitTheme t, double at, {Key? key}) =>
      Text(l10n.exportQueuePercent((100 * at).floor()),
          key: key, style: dialogMono(t));

  /// How one item is getting on. A running one is a bar with how far it has
  /// got and how long it has left, its encoder on hover. An error is longer
  /// than the column, so a failed item shows all of it on hover.
  Widget _statusFace(LumitTheme t, BridgeExportQueueItem item) {
    final key = ValueKey<String>('export-queue-status-${item.id}');
    if (_doing(item.job) case final job?
        when job.stage == BridgeRemoteStage.sending ||
            job.stage == BridgeRemoteStage.returning ||
            (job.stage == BridgeRemoteStage.done &&
                job.lands == BridgeRemoteLands.sender)) {
      return _jobStatus(t, job);
    }
    if (_paused(item)) {
      return Text(l10n.remotePaused,
          key: key,
          style: dialogMono(t).copyWith(color: t.textMuted),
          textAlign: TextAlign.right);
    }
    if (item.state
        case BridgeExportQueueState_Running(
          :final frame,
          :final total,
          :final encoder
        ) when total > 0) {
      final seen = _seenRunning[item.id] ??= (DateTime.now(), frame);
      final left = exportTimeLeft(
          done: frame - seen.$2,
          left: total - frame,
          taken: DateTime.now().difference(seen.$1));
      return LumitTooltip(
        message: encoder,
        child: Row(
          key: key,
          children: [
            Expanded(child: HouseProgressBar(fraction: frame / total)),
            const SizedBox(width: 8),
            _percent(t, frame / total),
            if (left != null) ...[
              const SizedBox(width: 8),
              Flexible(
                child: Text(left,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(color: t.textMuted)),
              ),
            ],
          ],
        ),
      );
    }
    final failed = item.state is BridgeExportQueueState_Failed;
    final text = Text(
      widget.docked && item.state is BridgeExportQueueState_Done
          ? l10n.exportQueueDone
          : failed && widget.docked && (item.state as BridgeExportQueueState_Failed).error != 'cancelled'
          ? (exportHalted(item) ? l10n.exportStopped : l10n.exportQueueFailed)
          : _status(item),
      key: key,
      style: dialogMono(t).copyWith(color: failed ? t.warning : t.textMuted),
      overflow: TextOverflow.ellipsis,
      textAlign: TextAlign.right,
    );
    return failed || widget.docked && item.state is BridgeExportQueueState_Done
        ? LumitTooltip(message: _status(item), child: text) : text;
  }

  String _status(BridgeExportQueueItem item) => switch (item.state) {
        BridgeExportQueueState_Waiting() => l10n.exportQueueWaiting,
        BridgeExportQueueState_Running() => l10n.exportQueuePreparing,
        BridgeExportQueueState_Done(:final seconds, :final bytes) => [
            l10n.exportQueueDone,
            if (seconds > 0) clockTime(seconds),
            if (bytes > 0) fileSize(bytes),
          ].join(' · '),
        BridgeExportQueueState_Failed(:final error) => exportErrorWords(error),
      };

  static String _leaf(String path) => path.split(RegExp(r'[/\\]')).last;

  Widget _heading(LumitTheme t, String name, BridgeComputer? computer,
          {bool first = false}) =>
      Padding(
        padding: EdgeInsets.only(top: first ? 0 : 10, bottom: 2),
        child: Row(children: [
          Flexible(
            child: Text(name,
                style: t.small.copyWith(color: t.textSecondary),
                overflow: TextOverflow.ellipsis),
          ),
          if (computer != null) ...[
            const SizedBox(width: 8),
            Text(
                computer.online
                    ? l10n.remoteOnline
                    : remoteAwayWords(computer.seen),
                style: t.small.copyWith(color: t.textMuted)),
          ],
        ]),
      );

  Widget _named(LumitTheme t, String name, BridgeRemoteJob? doing) =>
      doing == null
          ? FittedText(name, t.body)
          : Row(children: [
              Flexible(child: FittedText(name, t.body)),
              const SizedBox(width: 6),
              reviewTag(t, doing.otherName),
            ]);

  Widget _jobRow(LumitTheme t, BridgeRemoteJob job) {
    final under = widget.docked &&
        job.stage == BridgeRemoteStage.exporting &&
        job.total > 0 &&
        job.frame > 0;
    final name = MiddleEllipsis(
      job.path.isEmpty ? job.file : _leaf(job.path),
      style: dialogMono(t),
      tip: job.path.isEmpty ? (job.there.isEmpty ? null : job.there) : job.path,
    );
    return ExportKeyRow(
      open: (at) => _jobMenu(job, at),
      child: GestureDetector(
        key: ValueKey<String>('export-queue-job-${job.job}'),
        onSecondaryTapDown: (press) => _jobMenu(job, press.globalPosition),
        child: HoverMark(
          cursor: MouseCursor.defer,
          builder: (context, lit) => SizedBox(
            height: exportQueueRow,
            child: Row(children: [
              if (!widget.docked) ...[
                SizedBox(
                  width: 150,
                  child: _named(t, job.compName, job.sent ? null : job),
                ),
                const SizedBox(width: 10),
                SizedBox(
                  width: 120,
                  child: LumitTooltip(
                    message: exportFormatLabel(job.codec),
                    child: FittedText(
                        job.preset.isEmpty
                            ? exportFormatLabel(job.codec)
                            : job.preset,
                        t.body.copyWith(color: t.textMuted)),
                  ),
                ),
                const SizedBox(width: 10),
              ],
              if (under)
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      Row(children: [
                        Expanded(child: name),
                        const SizedBox(width: 8),
                        _percent(t, job.frame / job.total,
                            key: ValueKey<String>(
                                'export-queue-job-status-${job.job}')),
                      ]),
                      const SizedBox(height: 3),
                      roomPacedBar(job.frame / job.total, height: 3),
                    ],
                  ),
                )
              else ...[
                Expanded(child: name),
                const SizedBox(width: 10),
                SizedBox(
                    width: widget.docked ? 86 : 260,
                    child: _jobStatus(t, job)),
              ],
              const SizedBox(width: 8),
              IgnorePointer(
                ignoring: lit <= 0,
                child: Opacity(
                  opacity: lit > 0 ? 1 : 0,
                  child: Row(mainAxisSize: MainAxisSize.min, children: [
                    const SizedBox(width: dialogCloseGlyph + 8),
                    _jobDrop(t, job),
                  ]),
                ),
              ),
            ]),
          ),
        ),
      ));
  }

  Widget _jobDrop(LumitTheme t, BridgeRemoteJob job) {
    final ended = remoteEnded(job.stage);
    final label = ended ? l10n.exportQueueRemove : l10n.cancel;
    return LumitTooltip(
      message: label,
      child: HoverMark(
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('export-queue-job-drop-${job.job}'),
          behavior: HitTestBehavior.opaque,
          onTap: () {
            if (ended) {
              remoteRemove(job: job.job);
            } else {
              remoteCancel(job: job.job);
            }
            _refresh();
          },
          child: SizedBox(
            width: dialogCloseGlyph + 8,
            height: exportQueueRow,
            child: Center(
              child: glyph.LumitIcon(
                LumitIcons.close,
                size: dialogCloseGlyph,
                colour: Color.lerp(t.textMuted, t.textPrimary, lit),
                semanticLabel: label,
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _jobStatus(LumitTheme t, BridgeRemoteJob job) {
    final key = ValueKey<String>('export-queue-job-status-${job.job}');
    final name = job.otherName;
    Widget words(String text, {bool failed = false}) {
      final line = Text(
        text,
        key: key,
        style: dialogMono(t).copyWith(color: failed ? t.warning : t.textMuted),
        overflow: TextOverflow.ellipsis,
        textAlign: TextAlign.right,
      );
      return failed ? LumitTooltip(message: text, child: line) : line;
    }

    if (job.stage != BridgeRemoteStage.exporting) _jobRunning.remove(job.job);
    final amount = remoteSizeOf(job.bytes, job.size);
    return switch (job.stage) {
      BridgeRemoteStage.away => words(l10n.remoteWaitingFor(name)),
      BridgeRemoteStage.checking => _transfer(t, key, l10n.remoteCheckingFiles,
          job.size <= 0 ? 0 : job.bytes / job.size,
          job.size <= 0
              ? null
              : l10n.exportQueuePercent((job.bytes * 100 / job.size).floor())),
      BridgeRemoteStage.sending => _transfer(
          t,
          key,
          job.sent ? l10n.remoteSending(amount) : l10n.remoteReceiving(amount),
          job.size <= 0 ? 0 : job.bytes / job.size,
          _leftAt(job)),
      BridgeRemoteStage.queued => words(l10n.remoteInQueue(name)),
      BridgeRemoteStage.paused => words(l10n.remotePaused),
      BridgeRemoteStage.exporting => _exporting(t, key, job),
      BridgeRemoteStage.returning
          when !job.sent &&
              _computers.any((c) => c.id == job.other && !c.online) =>
        words(l10n.remoteWaitingFor(name)),
      BridgeRemoteStage.returning => _transfer(
          t,
          key,
          job.sent
              ? l10n.remoteBringingBack(amount)
              : l10n.remoteSendingBack(amount),
          job.size <= 0 ? 0 : job.bytes / job.size,
          _leftAt(job)),
      BridgeRemoteStage.done => words(job.lands == BridgeRemoteLands.worker
          ? (job.sent && job.path.isEmpty
              ? l10n.remoteKeptOn(name)
              : l10n.exportQueueDone)
          : (job.sent ? l10n.exportQueueDone : l10n.remoteSentTo(name))),
      BridgeRemoteStage.failed => words(remoteWhy(job.error), failed: true),
      BridgeRemoteStage.cancelled => words(l10n.remoteCancelled),
    };
  }

  Widget _transfer(LumitTheme t, Key key, String text, double fraction,
          String? left) =>
      Column(
        key: key,
        mainAxisAlignment: MainAxisAlignment.center,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            mainAxisAlignment: MainAxisAlignment.end,
            children: [
              Flexible(
                child: Text(text,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: dialogMono(t).copyWith(
                        color: t.textMuted,
                        fontFeatures: const [FontFeature.tabularFigures()])),
              ),
              if (left != null && !widget.docked) ...[
                const SizedBox(width: 8),
                Text(left, style: t.small.copyWith(color: t.textMuted)),
              ],
            ],
          ),
          const SizedBox(height: 3),
          HouseProgressBar(fraction: fraction, height: 2, pro: true),
        ],
      );

  /// Another computer's export while it runs, drawn as one here is. Until
  /// its first frame it is getting ready there. Its readings come at the
  /// room's pace, so the bar runs between them, and the time left is
  /// counted from the first frame on.
  Widget _exporting(LumitTheme t, Key key, BridgeRemoteJob job) {
    if (job.total <= 0 || job.frame <= 0) {
      return Text(l10n.exportQueuePreparing,
          key: key,
          style: dialogMono(t).copyWith(color: t.textMuted),
          textAlign: TextAlign.right);
    }
    final seen = _jobRunning[job.job] ??= (DateTime.now(), job.frame);
    final left = exportTimeLeft(
        done: job.frame - seen.$2,
        left: job.total - job.frame,
        taken: DateTime.now().difference(seen.$1));
    return Row(
      key: key,
      children: [
        Expanded(child: roomPacedBar(job.frame / job.total)),
        const SizedBox(width: 8),
        _percent(t, job.frame / job.total),
        if (left != null) ...[
          const SizedBox(width: 8),
          Flexible(
            child: Text(left,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.small.copyWith(color: t.textMuted)),
          ),
        ],
      ],
    );
  }

  static String? _leftAt(BridgeRemoteJob job) =>
      job.rate <= 0 || job.size <= job.bytes
          ? null
          : exportMinutesLeft((job.size - job.bytes) / job.rate / 60);

  String? get _moving {
    var left = 0, rate = 0;
    for (final job in _jobs) {
      if (job.stage == BridgeRemoteStage.sending ||
          job.stage == BridgeRemoteStage.returning) {
        left += (job.size - job.bytes).clamp(0, job.size);
        rate += job.rate;
      }
    }
    if (left <= 0 || rate <= 0) return null;
    return l10n.remoteLeftAt(writtenBytes(left), writtenBytes(rate));
  }

  void _jobMenu(BridgeRemoteJob job, Offset at) {
    final ended = remoteEnded(job.stage);
    final paused = job.stage == BridgeRemoteStage.paused;
    final unstarted = !ended &&
        job.frame == 0 &&
        job.stage != BridgeRemoteStage.exporting &&
        job.stage != BridgeRemoteStage.returning;
    final here = job.lands == BridgeRemoteLands.sender;
    final log = !job.sent && job.stage == BridgeRemoteStage.failed
        ? remoteLog(job: job.job)
        : '';
    final app = context.read<LumitState>();
    final others = [
      if (_computers.length > 1) '',
      for (final c in _computers)
        if (c.id != job.other && c.takes) c.id,
    ];
    unawaited(showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) {
        Widget row(String id, String label, VoidCallback press) =>
            commandRow(label, () {
              press();
              _refresh();
            }, () => close(null), id: 'export-queue-job-menu-$id');
        return [
          if (!ended)
            row('pause', paused ? l10n.remoteGoOn : l10n.remotePause,
                () => remotePause(job: job.job, paused: !paused)),
          if (job.sent &&
              job.stage == BridgeRemoteStage.done &&
              job.path.isNotEmpty &&
              !kIsWeb)
            row('open', l10n.projectShowInFolder,
                () => revealInFolder(path: job.path)),
          if (job.sent &&
              job.stage == BridgeRemoteStage.done &&
              !here &&
              job.path.isEmpty)
            row('bring', l10n.remoteBringHere,
                () => unawaited(remoteBringHere(app, job.job, job.file))),
          if (log.isNotEmpty && !kIsWeb)
            row('log', l10n.remoteShowLog, () => revealInFolder(path: log)),
          if (job.sent && ended)
            row('again', l10n.remoteExportAgain, () => _try(app, () {
                  remoteAgain(job: job.job);
                })),
          if (job.sent && unstarted && others.isNotEmpty)
            SubmenuRow(
              key: const ValueKey('export-queue-job-menu-send-to'),
              closeParent: () => close(null),
              submenu: (dismiss) => FloatSurface(
                child: IntrinsicWidth(
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      for (final id in others)
                        MenuRow(
                          key: ValueKey<String>(
                              'export-queue-job-menu-send-to-$id'),
                          onPressed: () {
                            dismiss();
                            _try(app, () {
                              remoteMove(job: job.job, computer: id);
                            });
                            _refresh();
                          },
                          child: Text(id.isEmpty
                              ? l10n.remoteAnyComputer
                              : _computers.firstWhere((c) => c.id == id).name),
                        ),
                    ],
                  ),
                ),
              ),
              child: MenuLabel(l10n.remoteSendTo),
            ),
          const MenuDivider(),
          if (!ended)
            row('cancel', l10n.cancel, () => remoteCancel(job: job.job)),
          row('remove', l10n.exportQueueRemove,
              () => remoteRemove(job: job.job)),
        ];
      },
    ));
  }

  static void _try(LumitState app, VoidCallback call) {
    try {
      call();
    } catch (_) {
      app.postNotice(l10n.remoteNoComputer, error: true);
    }
  }

  Future<void> _cancelAll() async {
    if (!await askBefore(
            context, l10n.exportQueueCancelAllAsk, l10n.exportQueueCancelAll,
            no: l10n.exportQueueKeepExporting) ||
        !mounted) {
      return;
    }
    for (final item in _items) {
      if (item.state is BridgeExportQueueState_Waiting ||
          item.state is BridgeExportQueueState_Running) {
        exportQueueCancel(id: item.id);
      }
    }
    for (final job in _jobs) {
      if (!remoteEnded(job.stage)) remoteCancel(job: job.job);
    }
    _refresh();
  }
}

/// [seconds] as a clock reads it: `2:31`, or `1:02:31` past the hour.
String clockTime(int seconds) {
  String two(int n) => n.toString().padLeft(2, '0');
  final h = seconds ~/ 3600;
  final m = seconds ~/ 60 % 60;
  final s = two(seconds % 60);
  return h > 0 ? '$h:${two(m)}:$s' : '$m:$s';
}

/// A file's size, in kilobytes under one megabyte.
String fileSize(int bytes) => bytes < 1e6
    ? '${(bytes / 1e3).ceil()} ${l10n.unitKb}'
    : bytes < 1e9
        ? '${(bytes / 1e6).toStringAsFixed(bytes < 1e7 ? 1 : 0)} ${l10n.unitMb}'
        : '${(bytes / 1e9).toStringAsFixed(1)} ${l10n.unitGb}';

const EdgeInsets exportBodyPaddingForQueue =
    EdgeInsets.fromLTRB(14, 10, 14, 12);

/// How long a running export has left, in words for the strip, or null while
/// there is too little to go on.
///
/// It is frames done over time taken since the strip first saw the export, so
/// it follows the average speed and one slow frame does not move it. Nothing
/// is said for the first five seconds, when that average is mostly noise.
String? exportTimeLeft(
    {required int done, required int left, required Duration taken}) {
  if (done <= 0 || left <= 0 || taken < const Duration(seconds: 5)) return null;
  return exportMinutesLeft(taken.inMilliseconds / 60000 * left / done);
}

String exportMinutesLeft(double exact) {
  final minutes = exact.round();
  if (minutes < 1) return l10n.exportLeftUnderMinute;
  return minutes < 120
      ? l10n.exportLeftMinutes('$minutes')
      : l10n.exportLeftHours('${(minutes / 60).round()}');
}

String exportLeftAlone(double exact) {
  final words = exportMinutesLeft(exact);
  return words.replaceRange(0, 1, words[0].toUpperCase());
}

bool _asksMenu(KeyEvent event) =>
    event is KeyDownEvent &&
    (event.logicalKey == LogicalKeyboardKey.contextMenu ||
        (event.logicalKey == LogicalKeyboardKey.f10 &&
            HardwareKeyboard.instance.isShiftPressed));

class ExportKeyRow extends StatefulWidget {
  const ExportKeyRow(
      {super.key,
      required this.open,
      this.other,
      this.press,
      this.step,
      this.stretch,
      this.back,
      this.wanted = false,
      required this.child});

  final void Function(Offset at) open;
  final VoidCallback? press;
  final void Function(int by)? step;
  final void Function(int by)? stretch;
  final bool Function()? back;
  final bool Function(LogicalKeyboardKey key)? other;
  final bool wanted;
  final Widget child;

  @override
  State<ExportKeyRow> createState() => _ExportKeyRowState();
}

class _ExportKeyRowState extends State<ExportKeyRow> {
  bool _focused = false;
  final _node = FocusNode();

  @override
  void didUpdateWidget(ExportKeyRow old) {
    super.didUpdateWidget(old);
    if (!widget.wanted || old.wanted) return;
    _node.requestFocus();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      for (final edge in const [
        ScrollPositionAlignmentPolicy.keepVisibleAtStart,
        ScrollPositionAlignmentPolicy.keepVisibleAtEnd,
      ]) {
        Scrollable.ensureVisible(context, alignmentPolicy: edge);
      }
    });
  }

  @override
  void dispose() {
    _node.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Focus(
      focusNode: _node,
      onFocusChange: (has) => setState(() => _focused = has),
      onKeyEvent: (node, event) {
        final press = widget.press;
        final by = switch (event.logicalKey) {
          LogicalKeyboardKey.arrowUp => -1,
          LogicalKeyboardKey.arrowDown => 1,
          _ => 0,
        };
        final keys = HardwareKeyboard.instance;
        if (node.hasPrimaryFocus &&
            event is! KeyUpEvent &&
            !keys.isMetaPressed &&
            !keys.isControlPressed &&
            !keys.isAltPressed) {
          final move = keys.isShiftPressed ? widget.stretch : widget.step;
          if (by != 0 && move != null) {
            move(by);
            return KeyEventResult.handled;
          }
          if (!keys.isShiftPressed &&
              event.logicalKey == LogicalKeyboardKey.escape &&
              widget.back?.call() == true) {
            return KeyEventResult.handled;
          }
          if (!keys.isShiftPressed &&
              event is KeyDownEvent &&
              widget.other?.call(event.logicalKey) == true) {
            return KeyEventResult.handled;
          }
        }
        if (press != null &&
            node.hasPrimaryFocus &&
            event is KeyDownEvent &&
            [
              LogicalKeyboardKey.enter,
              LogicalKeyboardKey.numpadEnter,
              LogicalKeyboardKey.space,
            ].contains(event.logicalKey)) {
          press();
          return KeyEventResult.handled;
        }
        final box = context.findRenderObject();
        if (!_asksMenu(event) || box is! RenderBox) {
          return KeyEventResult.ignored;
        }
        widget.open(box.localToGlobal(Offset(24, box.size.height)));
        return KeyEventResult.handled;
      },
      child: DecoratedBox(
        position: DecorationPosition.foreground,
        decoration: _focused
            ? BoxDecoration(
                border: Border(
                    left: BorderSide(color: t.m.accentLine, width: 2)))
            : const BoxDecoration(),
        child: widget.child,
      ),
    );
  }
}
