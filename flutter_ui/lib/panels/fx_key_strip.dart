// The keyframe strip at the right of the Effect controls panel: a small
// timeline that spans just the selected layer, with a ruler, the playhead and
// one lane per parameter row, so a key can be seen and moved without leaving
// the panel.
//
// The strip is not one widget. Each row draws its own lane in a column the
// rows reserve at their right edge ([FxKeyLane], through `fxTwoColumnRow`),
// which is what keeps a lane exactly on its row through any scroll. The host
// ([FxKeyStripHost]) draws what runs across all of them: the ground, the
// ruler, the playhead and the divider, and holds the selection and the drag
// the lanes share. The lanes themselves are the Timeline's own [KeyLane], so
// a key is picked, dragged and dropped here exactly as it is there.
//
// In a panel too narrow for a column beside the rows the strip is stacked
// instead: the ruler runs the panel's width and each animated row carries its
// lane on a line of its own beneath it ([FxKeyStripScope.stackedLane]).
//
// The span the strip covers and the offset its keys are placed at are plain
// numbers handed to the host. A layer passes its in and out points and no
// offset; a clip inside a Sequence layer, whose keys are kept relative to the
// clip, would pass the clip's span and its start.

import '../state/comp_time.dart' show beatGridOf, markersOf;
import 'timeline_snap.dart';
import 'dart:collection' show UnmodifiableSetView;
import 'dart:math' show max;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart'
    show PointerDeviceKind, kPrimaryButton, kTouchSlop;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart'
    show CompositionReference;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart' show iconSize;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/dock.dart' show Panel;
import '../state/playhead_drag.dart';
import '../theme/theme.dart';
import 'timeline_extras_frb.dart' show addMarkerFrb, showRulerMenu;
import '../widgets/controls.dart';
import '../shell/keyframe_dialogs_frb.dart' show showKeyframeSpeedFrb;
import 'fx_section.dart';
import 'graph_clipboard.dart' show easeClipboard, keysWithCopiedEase;
import 'graph_edits.dart' show keyHandlesSplit;
import 'graph_maths.dart'
    show
        rationalSeconds, axisKeyIndex,
        easyEase,
        keyEaseOf,
        keyIdsAfter,
        keyWithEase,
        keyWithOneSpeed,
        keysApartInOrder,
        keysWithKeyOnCurve,
        keyframeAmong,
        rowKeysOf,
        withTangentMode;
import 'key_block.dart';
import 'layer_fold_frb.dart'
    show asOneUndoStep, laneKeyFrame, laneKeyFrames, timeOfSubframe;
import 'timeline_extras_frb.dart'
    show
        PlayheadMarker,
        TimelineAxis,
        rulerLabelOf,
        rulerLabelStepSeconds,
        rulerMinorStepSeconds,
        showMenuAt;
import 'timeline_key_block_frb.dart' show LaneKeysPainter;
import 'timeline_key_lane_frb.dart' show KeyLane, keyMenuRows, keyMenuWidth;
import 'timeline_metrics_frb.dart' show keyShapeOf, laneKeyHalf;
import 'package:lumit_flutter/state/group_clock.dart';

const double fxKeyStripMinWidth = 120;
const double fxKeyStripDefaultWidth = 220;

const double fxKeyStripRulerHeight = 20;

/// Below this panel width the strip no longer stands beside the rows: the
/// name column, a usable control column and the narrowest strip do not fit
/// side by side. It is stacked from here down, a lane under each animated
/// row.
const double fxKeyStripMinPanelWidth = 560;

const double fxKeyStripStackedLane = 16;

/// The strip's inset from the panel's right edge: the row padding every
/// section wears, and the card's margin and border under a round shape.
double fxKeyStripInset(LumitTheme t) =>
    10 + (t.tokens.cardRadius > 0 ? 7 : 0);

/// What one row told the host about its keys: the channels the lane draws the
/// lead of, and the write that commits all of them at once.
typedef _LaneEntry = ({
  List<BridgeScalar> scalars,
  ValueChanged<List<BridgeScalar>> onWrite,
});

/// The strip's geometry and shared state, carried down to every row.
///
/// [width] is how wide a lane is, zero while the strip is hidden. Beside the
/// rows it is also the column each row reserves. [stacked] says the lanes
/// are under their rows instead, the panel's width each, and [reveal] is how
/// far open the strip is, which a stacked lane takes as its height.
/// [spanStart] is the comp frame the strip's left edge stands on and
/// [axis] runs over the span's frames. [keyOffset] is added to every key's
/// own time before it is placed, so keys stored relative to something can be
/// shown on the comp's clock.
class FxKeyStripScope extends InheritedWidget {
  final double width;
  final bool stacked;
  final double reveal;
  final ValueListenable<int> playhead;
  final TimelineAxis axis;
  final int spanStart;
  final int keyOffset;
  final CompositionReference? on;
  final double fps;
  final int fpsNum;
  final int fpsDen;
  final ValueNotifier<Set<String>> selected;
  final ValueNotifier<KeyStretch?> stretch;
  final _FxKeyStripHostState _host;

  const FxKeyStripScope._({
    required this.width,
    required this.stacked,
    required this.reveal,
    required this.playhead,
    required this.axis,
    required this.spanStart,
    required this.keyOffset,
    required this.on,
    required this.fps,
    required this.fpsNum,
    required this.fpsDen,
    required this.selected,
    required this.stretch,
    required _FxKeyStripHostState host,
    required super.child,
  }) : _host = host;

  List<SnapTarget> _snapTargets(LumitUiState ui) {
    final comp = on ?? ui.selectedComp;
    final targets = snapTargetsOf(
      layers: ui.model.layers,
      compMarkers: comp == null ? const [] : markersOf(comp),
      keyRows: const [],
      playheadFrame: playhead.value,
      playhead: playhead,
      fps: fps,
      grid: comp == null ? null : beatGridOf(comp),
      frames: ui.model.durationFrames,
    );
    final frames = <double>{
      for (final lane in _host._lanes.values)
        for (final at in laneKeyFrames(rowKeysOf(lane.scalars), fps, on))
          at + shift,
    };
    return [
      for (final target in targets)
        if (target.frame >= spanStart && target.frame <= spanStart + axis.frames)
          SnapTarget(target.frame - spanStart, target.kind,
              clipId: target.clipId, layerId: target.layerId, markerId: target.markerId,
              minPerFrame: target.minPerFrame),
      for (final frame in frames) SnapTarget(frame, SnapKind.keyframe),
    ];
  }

  /// The keys picked on [rowKey]'s lane, by index. None on a row whose axes
  /// are keyed apart, where an index doesn't mean the same key on each.
  Set<int> pickedOn(String rowKey) {
    final scalars = _host._lanes[rowKey]?.scalars ?? const <BridgeScalar>[];
    final count = rowKeysOf(scalars).length;
    if (scalars.any((s) =>
        s is BridgeScalar_Keyframed && s.field0.length != count)) {
      return const {};
    }
    return {
      for (final id in selected.value)
        if (id.startsWith('$rowKey#'))
          if (int.tryParse(id.substring(rowKey.length + 1)) case final i?) i,
    };
  }

  static FxKeyStripScope? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<FxKeyStripScope>();

  static bool quietNames(BuildContext context) =>
      maybeOf(context)?._host.widget.panel == Panel.properties;

  /// The column a row reserves for its lane: zero outside the strip, and
  /// zero while it is stacked, where a lane has a line of its own.
  static double widthOf(BuildContext context) {
    final scope = maybeOf(context);
    return scope == null || scope.stacked ? 0 : scope.width;
  }

  /// [lane] as the line a row carries beneath it while the strip is stacked,
  /// or null where the row has none to show: beside the rows, hidden, or a
  /// row that is not animated.
  static Widget? stackedLane(BuildContext context, Widget? lane) {
    final scope = maybeOf(context);
    if (scope == null || !scope.stacked || scope.width <= 0) return null;
    if (lane is! FxKeyLane) return null;
    final t = ThemeScope.of(context).theme;
    Widget strip() => Align(
      alignment: Alignment.centerRight,
      child: SizedBox(
        width: scope.width,
        height: fxKeyStripStackedLane * scope.reveal,
        child: ClipRect(
          child: Stack(
            children: [
              // A step down from the panel, so the line reads as time.
              Positioned.fill(
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: t.surface0,
                    border: Border(top: BorderSide(color: t.hairline)),
                  ),
                ),
              ),
              Positioned.fill(child: lane),
              // On a layer of its own and moved rather than laid out again, as
              // [PlayheadOverlay] is, so playing does not redraw the keys.
              Positioned.fill(
                child: IgnorePointer(
                  child: RepaintBoundary(
                    child: ValueListenableBuilder<int>(
                      valueListenable: scope.playhead,
                      builder: (context, frame, line) {
                        final rel = frame - scope.spanStart;
                        if (rel < 0 || rel > scope.axis.frames) {
                          return const SizedBox.shrink();
                        }
                        return Transform.translate(
                          offset: Offset(
                              (scope.axis.xOf(rel) - 0.5)
                                  .clamp(0.0, scope.width - 1),
                              0),
                          child: line,
                        );
                      },
                      child: Align(
                        alignment: Alignment.centerLeft,
                        child: SizedBox(
                          width: 1,
                          height: double.infinity,
                          child: ColoredBox(color: t.accent),
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
    if (lane.animated) return strip();
    return Builder(builder: (context) => FxLaneSummary.of(context).isEmpty
        ? const SizedBox.shrink()
        : strip());
  }

  int get shift => keyOffset - spanStart;

  @override
  bool updateShouldNotify(FxKeyStripScope old) =>
      width != old.width ||
      stacked != old.stacked ||
      reveal != old.reveal ||
      spanStart != old.spanStart ||
      keyOffset != old.keyOffset ||
      axis.frames != old.axis.frames ||
      fps != old.fps;
}

class FxKeyStripHost extends StatefulWidget {
  final int spanStart;
  final int spanFrames;

  /// Added to every key's time before it is placed. Zero for a layer's own
  /// keys.
  final int keyOffset;

  /// Lanes this wide and nothing else: no ruler, ground, playhead or divider,
  /// and no switch or remembered width. For a panel that lays the lanes under
  /// a ruler of its own, as the Timeline does over a node graph. Null for the
  /// Effect controls strip.
  final double? width;

  final CompositionReference? on;

  final Object? of;
  final Panel panel;
  final Widget child;

  const FxKeyStripHost({
    super.key,
    required this.spanStart,
    required this.spanFrames,
    this.keyOffset = 0,
    this.width,
    this.on,
    this.of,
    this.panel = Panel.effectControls,
    required this.child,
  });

  @override
  State<FxKeyStripHost> createState() => _FxKeyStripHostState();
}

class _FxKeyStripHostState extends State<FxKeyStripHost>
    with SingleTickerProviderStateMixin {
  /// The lanes on screen, by row key, so a Delete or a drag that reaches
  /// across rows can write each one through its own row.
  final Map<String, _LaneEntry> _lanes = {};

  /// The picked keys, as `rowKey#index`, and the view of them the lanes
  /// read. A view onto the live set rather than a copy, for the reason the
  /// Timeline keeps one: a key drag captures the selection the instant the
  /// pointer goes down, just after the press has added the key under it, and
  /// a copy taken at the last build would not hold it yet.
  final Set<String> _selection = {};
  late final ValueNotifier<Set<String>> _selected =
      ValueNotifier(UnmodifiableSetView(_selection));
  final ValueNotifier<KeyStretch?> _stretch = ValueNotifier(null);

  (int, int) get _span {
    final (start, frames) = (widget.spanStart, widget.spanFrames);
    final shown = clockIn(widget.on)
        ?.spansOrEdge(start.toDouble(), (start + frames).toDouble());
    if (shown == null) return (start, frames);
    final from = shown.first.from.floorNear;
    return (from, max(1, (shown.last.to - 1e-4).ceil() - from));
  }

  void _publish() => _selected.value = UnmodifiableSetView(_selection);

  /// How far open the strip is, 0 to 1. Runs on the theme's reveal.
  late final AnimationController _open = AnimationController(vsync: this);

  /// Holds the effect cards while the strip around them changes shape, so
  /// opening and closing it moves them rather than building them again.
  final GlobalKey _rowsKey = GlobalKey();

  double? _dragging;

  LumitUiState? _ui;
  bool Function()? _priorDeleteClaim;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (identical(ui, _ui)) return;
    _unbind();
    _ui = ui;
    _open.value = ui.workspace.fxKeyStrip ? 1 : 0;
    // Delete takes the picked keys while this panel is focused, chained in
    // front of the panel's own claim on its effects: a key is finer than the
    // effect it sits on, and nothing picked here falls through.
    _priorDeleteClaim = ui.deleteClaim;
    ui.deleteClaim = _deleteClaim;
  }

  @override
  void didUpdateWidget(FxKeyStripHost old) {
    super.didUpdateWidget(old);
    if (old.of != widget.of || old.on != widget.on) {
      _deselectAll();
      _stretch.value = null;
    }
  }

  void _unbind() {
    if (_ui?.deleteClaim == _deleteClaim) _ui!.deleteClaim = _priorDeleteClaim;
  }

  final _scrub = PlayheadScrub();

  @override
  void dispose() {
    _scrub.end();
    _unbind();
    _open.dispose();
    _selected.dispose();
    _stretch.dispose();
    super.dispose();
  }

  bool _deleteClaim() {
    final ui = _ui;
    if (!mounted ||
        ui == null ||
        ui.activePanel != widget.panel ||
        _selection.isEmpty) {
      return _priorDeleteClaim?.call() ?? false;
    }
    return _deleteSelected() || (_priorDeleteClaim?.call() ?? false);
  }

  void _register(String rowKey, _LaneEntry entry) => _lanes[rowKey] = entry;
  void _unregister(String rowKey, _LaneEntry entry) {
    if (_lanes[rowKey] == entry) _lanes.remove(rowKey);
  }

  void _carryPicks(
      String rowKey, List<BridgeScalar> was, List<BridgeScalar> now) {
    if (_selection.isEmpty) return;
    final picked = _byRow(_selection)[rowKey];
    if (picked == null) return;
    final before = rowKeysOf(was), after = rowKeysOf(now);
    if (before.length == after.length) return;
    _selection.removeAll([for (final i in picked) '$rowKey#$i']);
    for (final i in picked.where((i) => i < before.length)) {
      final at = after.indexWhere((k) => k.time == before[i].time);
      if (at >= 0) _selection.add('$rowKey#$at');
    }
  }

  /// One key picked: alone, or toggled in and out when [additive], as the
  /// Timeline's lanes do it.
  void _select(String id, bool additive) {
    if (additive) {
      if (!_selection.remove(id)) _selection.add(id);
    } else {
      _selection
        ..clear()
        ..add(id);
    }
    _publish();
  }

  void _deselectAll() {
    if (_selection.isEmpty) return;
    _selection.clear();
    _publish();
  }

  Map<String, Set<int>> _byRow(Iterable<String> ids) {
    final out = <String, Set<int>>{};
    for (final id in ids) {
      final cut = id.lastIndexOf('#');
      final index = cut < 0 ? null : int.tryParse(id.substring(cut + 1));
      if (index == null) continue;
      (out[id.substring(0, cut)] ??= {}).add(index);
    }
    return out;
  }

  /// A row's picked keys, as indices into one axis's own [keys].
  Set<int> _ownKeys(Set<int> picked, _LaneEntry lane, List<BridgeKeyframe> keys) {
    final rowKeys = rowKeysOf(lane.scalars);
    return {
      for (final i in picked)
        if (axisKeyIndex(rowKeys, i, keys) case final own?) own,
    };
  }

  /// The release of a lane key's drag: every key it carried written where it
  /// travelled, one undo step. Each row rewrites all of its channels, so a
  /// point's two axes move together, and a row where two keys would share a
  /// time is left as it was.
  void _moveKeys(KeyStretch moved) {
    final scope = _scopeValues;
    final rows = _byRow(moved.keys);
    final project = Provider.of<LumitState>(context, listen: false).project;
    asOneUndoStep(project, () {
      for (final row in rows.entries) {
        final lane = _lanes[row.key];
        if (lane == null) continue;
        BridgeRational landing(BridgeKeyframe key) => timeOfSubframe(
            moved.frameOf(laneKeyFrame(key, scope.fps, scope.on, moved.near),
                whole: true),
            scope.fpsNum,
            scope.fpsDen,
            scope.on);
        final next = <BridgeScalar>[];
        var ok = true;
        for (final scalar in lane.scalars) {
          if (scalar is! BridgeScalar_Keyframed) {
            next.add(scalar);
            continue;
          }
          final keys = scalar.field0;
          final own = _ownKeys(row.value, lane, keys);
          final retimed = keysApartInOrder([
            for (var i = 0; i < keys.length; i++)
              if (own.contains(i))
                BridgeKeyframe(
                  time: landing(keys[i]),
                  value: keys[i].value,
                  interpIn: keys[i].interpIn,
                  interpOut: keys[i].interpOut,
                )
              else
                keys[i],
          ]);
          if (retimed == null) {
            ok = false;
            break;
          }
          next.add(BridgeScalar.keyframed(retimed));
        }
        if (!ok) continue;
        final rowKeys = rowKeysOf(lane.scalars);
        final ids = keyIdsAfter(row.key, rowKeys, {
          for (final i in row.value)
            if (i < rowKeys.length) i: landing(rowKeys[i]),
        });
        final kept = {for (final id in _selection) ids[id] ?? id};
        lane.onWrite(next);
        _selection
          ..clear()
          ..addAll(kept);
        _publish();
      }
    });
  }

  /// Take the picked keys away, one undo step. A channel whose last key goes
  /// is left static at what that key held, as the graph's Delete leaves it.
  bool _deleteSelected() {
    final rows = _byRow(_selection);
    final project = Provider.of<LumitState>(context, listen: false).project;
    var changed = false;
    asOneUndoStep(project, () {
      for (final row in rows.entries) {
        final lane = _lanes[row.key];
        if (lane == null) continue;
        final next = <BridgeScalar>[];
        for (final scalar in lane.scalars) {
          if (scalar is! BridgeScalar_Keyframed) {
            next.add(scalar);
            continue;
          }
          final keys = scalar.field0;
          final own = _ownKeys(row.value, lane, keys);
          final rest = [
            for (var i = 0; i < keys.length; i++)
              if (!own.contains(i)) keys[i],
          ];
          if (rest.length == keys.length) {
            next.add(scalar);
            continue;
          }
          final last = keys[own.last].value;
          next.add(rest.isEmpty
              ? BridgeScalar.static_(last)
              : BridgeScalar.keyframed(rest));
        }
        lane.onWrite(next);
        changed = true;
      }
    });
    _selection.clear();
    _publish();
    return changed;
  }

  /// Plant a key on [rowKey] at comp frame [frame], holding what each channel
  /// already reads there, so nothing moves. Nothing on a frame already keyed.
  void _plantKey(String rowKey, int frame) {
    final lane = _lanes[rowKey];
    if (lane == null) return;
    final scope = _scopeValues;
    final time = timeOfSubframe(
        frame.toDouble(), scope.fpsNum, scope.fpsDen, scope.on);
    final next = <BridgeScalar>[];
    for (final scalar in lane.scalars) {
      if (scalar is BridgeScalar_Static && rowKey.contains('/lane/')) {
        next.add(BridgeScalar.keyframed([keyframeAmong(const [], time, scalar.field0)]));
        continue;
      }
      if (scalar is! BridgeScalar_Keyframed) {
        next.add(scalar);
        continue;
      }
      final keys = scalar.field0;
      if (keys.any((k) => laneKeyFrames([k], scope.fps, scope.on)
          .any((at) => at.round() == frame))) {
        return;
      }
      // Cut into the curve, so it keeps its course through the new key.
      final added = keysWithKeyOnCurve(keys, time);
      next.add(BridgeScalar.keyframed(added));
    }
    lane.onWrite(next);
  }

  /// The key's own menu, on a right-click: the one every key has, with the rows
  /// its lanes can answer. They hold keys and a write, not the curves the
  /// clipboard, Ease and Reverse work on.
  void _keyMenu(BuildContext context, String id, Offset position) {
    if (!_selection.contains(id)) _select(id, false);
    void interp(BridgeSideInterp side,
            {bool inSide = true, bool outSide = true}) =>
        _rewrite((keys, i) => BridgeKeyframe(
              time: keys[i].time,
              value: keys[i].value,
              interpIn: inSide ? side : keys[i].interpIn,
              interpOut: outSide ? side : keys[i].interpOut,
            ));
    final picked = _pickedKeys().toList();
    final ease = [
      for (final (keys, own) in picked)
        for (final i in own)
          if (!keyEaseOf(keys, i).isEmpty) keyEaseOf(keys, i),
    ].firstOrNull;
    showMenuAt<void>(
      context: context,
      position: position,
      width: keyMenuWidth,
      rows: (close) => keyMenuRows(
        close: () => close(null),
        keyPrefix: 'fx-key-menu',
        many: _selection.length > 1,
        onInterp: interp,
        onInterpOut: (side) => interp(side, inSide: false),
        onEaseIn: () => interp(easyEase, outSide: false),
        onEaseOut: () => interp(easyEase, inSide: false),
        onTangents: (mode) => _rewrite((keys, i) => BridgeKeyframe(
              time: keys[i].time,
              value: keys[i].value,
              interpIn: withTangentMode(keys[i].interpIn, mode),
              interpOut: withTangentMode(keys[i].interpOut, mode),
            )),
        onSpeed: () async {
          final asked = await showKeyframeSpeedFrb(
              context: context, ease: ease!, unit: null);
          if (asked == null || asked.isEmpty || !mounted) return;
          _rewrite((keys, i) => keyWithEase(keys, i, asked));
        },
        canSpeed: ease != null,
        onJoinHandles: () => _rewrite((keys, i) =>
            keyHandlesSplit(keys, i) ? keyWithOneSpeed(keys, i) : keys[i]),
        canJoinHandles: picked
            .any((row) => row.$2.any((i) => keyHandlesSplit(row.$1, i))),
        onCopyEase: () {
          if (picked.isEmpty) return;
          final (keys, own) = picked.first;
          easeClipboard = [
            for (final i in own.toList()..sort())
              (keys[i].interpIn, keys[i].interpOut),
          ];
        },
        onPasteEase: _pasteEase,
        onDelete: _deleteSelected,
      ),
    );
  }

  Iterable<(List<BridgeKeyframe>, Set<int>)> _pickedKeys() sync* {
    for (final row in _byRow(_selection).entries) {
      final lane = _lanes[row.key];
      if (lane == null) continue;
      for (final scalar in lane.scalars) {
        if (scalar case BridgeScalar_Keyframed(field0: final keys)) {
          final own = _ownKeys(row.value, lane, keys);
          if (own.isNotEmpty) yield (keys, own);
        }
      }
    }
  }

  void _writePicked(
      List<BridgeKeyframe> Function(List<BridgeKeyframe> keys, Set<int> own)
          write) {
    final project = Provider.of<LumitState>(context, listen: false).project;
    asOneUndoStep(project, () {
      for (final row in _byRow(_selection).entries) {
        final lane = _lanes[row.key];
        if (lane == null) continue;
        lane.onWrite([
          for (final scalar in lane.scalars)
            if (scalar case BridgeScalar_Keyframed(field0: final keys))
              BridgeScalar.keyframed(
                  write(keys, _ownKeys(row.value, lane, keys)))
            else
              scalar,
        ]);
      }
    });
  }

  void _rewrite(
          BridgeKeyframe Function(List<BridgeKeyframe> keys, int index) key) =>
      _writePicked((keys, own) => [
            for (var i = 0; i < keys.length; i++)
              own.contains(i) ? key(keys, i) : keys[i],
          ]);

  void _pasteEase() => _writePicked(
      (keys, own) => keysWithCopiedEase(keys, own.toList()..sort()));

  ({double fps, int fpsNum, int fpsDen, CompositionReference? on})
      get _scopeValues {
    final model = Provider.of<LumitUiState>(context, listen: false).model;
    final (num, den) = model.fpsExact;
    return (fps: model.fps, fpsNum: num, fpsDen: den, on: widget.on);
  }

  void _aim(bool open, ThemeScope scope) {
    final target = open ? 1.0 : 0.0;
    if (_open.value == target ||
        (_open.isAnimating && (_open.velocity > 0) == open)) {
      return;
    }
    final spec = scope.motion.reveal;
    if (spec.isStill) {
      _open.value = target;
      return;
    }
    _open.animateTo(target, duration: spec.duration, curve: spec.curve);
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final scope = ThemeScope.of(context);
    if (widget.width case final width?) {
      final (fpsNum, fpsDen) = ui.model.fpsExact;
      return FxKeyStripScope._(
        width: width,
        stacked: false,
        reveal: 1,
        playhead: ui.playheadFrame,
        axis: TimelineAxis(frames: _span.$2, width: width),
        spanStart: _span.$1,
        keyOffset: widget.keyOffset,
        on: widget.on,
        fps: ui.model.fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        selected: _selected,
        stretch: _stretch,
        host: this,
        child: widget.child,
      );
    }
    return ListenableBuilder(
      listenable: ui.workspace,
      builder: (context, _) => LayoutBuilder(
        builder: (context, constraints) {
          final ws = ui.workspace;
          final room = constraints.maxWidth;
          final stacked = room < fxKeyStripMinPanelWidth ||
              (widget.panel == Panel.effectControls && ws.audioWorkspace);
          _aim(ws.fxKeyStrip, scope);
          // The widest the strip may be: the name column and a usable
          // control column keep theirs.
          final most = (room - fxNameColumnWidth - 200 - 2 * fxKeyStripInset(scope.theme))
              .clamp(fxKeyStripMinWidth, double.infinity);
          final full = ((_dragging == null
                      ? ws.fxKeyStripWidth
                      : ws.fxKeyStripWidth - _dragging!)
                  .clamp(fxKeyStripMinWidth, most))
              .toDouble();
          return AnimatedBuilder(
            animation: _open,
            builder: (context, _) => stacked
                ? _stack(context, ui,
                    room - 2 * fxKeyStripInset(scope.theme), _open.value)
                : _strip(context, ui, full, _open.value),
          );
        },
      ),
    );
  }

  /// The strip stacked for a narrow panel: the ruler across the panel, and
  /// under it the rows, each animated one carrying its lane beneath it. The
  /// lanes keep their width while the strip opens, and grow in height.
  Widget _stack(
      BuildContext context, LumitUiState ui, double full, double open) {
    final t = ThemeScope.of(context).theme;
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    final fps = ui.model.fps;
    final width = open <= 0 ? 0.0 : full.clamp(0.0, double.infinity);
    final axis = TimelineAxis(frames: _span.$2, width: width);
    final rows = FxKeyStripScope._(
      width: width,
      stacked: true,
      reveal: open,
      playhead: ui.playheadFrame,
      axis: axis,
      spanStart: _span.$1,
      keyOffset: widget.keyOffset,
      on: widget.on,
      fps: fps,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
      selected: _selected,
      stretch: _stretch,
      host: this,
      child: widget.child,
    );
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (width > 0)
          SizedBox(
            height: fxKeyStripRulerHeight * open,
            child: ClipRect(
              child: Opacity(
                opacity: 0.9 + 0.1 * open,
                child: OverflowBox(
                  alignment: Alignment.topCenter,
                  maxHeight: fxKeyStripRulerHeight,
                  minHeight: fxKeyStripRulerHeight,
                  child: Padding(
                    padding:
                        EdgeInsets.symmetric(horizontal: fxKeyStripInset(t)),
                    child: Stack(
                      children: [
                        Positioned.fill(
                          child: _FxRuler(
                            axis: axis,
                            spanStart: _span.$1,
                            fps: fps,
                            scrub: _scrub,
                          ),
                        ),
                        Positioned.fill(
                          child: IgnorePointer(
                            child: _FxPlayhead(
                              playhead: ui.playheadFrame,
                              axis: axis,
                              spanStart: _span.$1,
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        Expanded(child: rows),
      ],
    );
  }

  Widget _strip(
      BuildContext context, LumitUiState ui, double full, double open) {
    final t = ThemeScope.of(context).theme;
    final width = full * open;
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    final fps = ui.model.fps;
    final axis = TimelineAxis(frames: _span.$2, width: width);
    final inset = fxKeyStripInset(t);
    final rulerHeight = fxKeyStripRulerHeight * open;
    final rows = KeyedSubtree(
      key: _rowsKey,
      child: FxKeyStripScope._(
        width: width,
        stacked: false,
        reveal: open,
        playhead: ui.playheadFrame,
        axis: axis,
        spanStart: _span.$1,
        keyOffset: widget.keyOffset,
        on: widget.on,
        fps: fps,
        fpsNum: fpsNum,
        fpsDen: fpsDen,
        selected: _selected,
        stretch: _stretch,
        host: this,
        child: widget.child,
      ),
    );
    if (width <= 0) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [Expanded(child: rows)],
      );
    }
    return Stack(
      children: [
        // The lane ground, behind the rows and flush with the panel's edge:
        // a step down from the panel so the column reads as a strip of time
        // rather than as more panel.
        Positioned(
          right: 0,
          top: rulerHeight,
          bottom: 0,
          width: width + inset,
          child: IgnorePointer(
            child: Opacity(
              opacity: 0.9 + 0.1 * open,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: t.surface0,
                  border: Border(left: BorderSide(color: t.hairline)),
                ),
              ),
            ),
          ),
        ),
        Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              height: rulerHeight,
              child: Opacity(
                opacity: 0.9 + 0.1 * open,
                child: Align(
                  alignment: Alignment.centerRight,
                  child: SizedBox(
                    width: width + inset,
                    height: fxKeyStripRulerHeight,
                    child: _FxRuler(
                      axis: axis,
                      spanStart: _span.$1,
                      fps: fps,
                      scrub: _scrub,
                    ),
                  ),
                ),
              ),
            ),
            Expanded(child: rows),
          ],
        ),
        Positioned(
          right: inset,
          top: 0,
          bottom: 0,
          width: width,
          child: IgnorePointer(
            child: Opacity(
              opacity: 0.9 + 0.1 * open,
              child: ClipRect(
                child: _FxPlayhead(
                  playhead: ui.playheadFrame,
                  axis: axis,
                  spanStart: _span.$1,
                ),
              ),
            ),
          ),
        ),
        Positioned(
          right: inset + width - _seamGrab / 2,
          top: 0,
          bottom: 0,
          width: _seamGrab,
          child: _Seam(
            dragging: _dragging != null,
            onDrag: (dx) => setState(() => _dragging = (_dragging ?? 0) + dx),
            onRelease: () {
              final moved = _dragging;
              setState(() => _dragging = null);
              if (moved == null || moved == 0) return;
              ui.workspace.setFxKeyStripWidth(full);
            },
          ),
        ),
      ],
    );
  }
}

const double _seamGrab = 7;

class _Seam extends StatelessWidget {
  final bool dragging;
  final ValueChanged<double> onDrag;
  final VoidCallback onRelease;

  const _Seam({
    required this.dragging,
    required this.onDrag,
    required this.onRelease,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return MouseRegion(
      cursor: SystemMouseCursors.resizeColumn,
      child: GestureDetector(
        supportedDevices: dragDevices,
        key: const ValueKey('fx-key-strip-seam'),
        behavior: HitTestBehavior.opaque,
        onHorizontalDragUpdate: (d) => onDrag(d.delta.dx),
        onHorizontalDragEnd: (_) => onRelease(),
        onHorizontalDragCancel: onRelease,
        child: HoverMark(
          cursor: SystemMouseCursors.resizeColumn,
          builder: (context, lit) => Stack(
            children: [
              if (dragging)
                Positioned(
                  left: _seamGrab / 2 - 0.5,
                  top: 0,
                  bottom: 0,
                  width: 1,
                  child: ColoredBox(color: t.m.drop),
                ),
              // The grip: a short bar in the ruler band, brighter under the
              // pointer, which is what says the hairline below it moves.
              Positioned(
                left: _seamGrab / 2 - 1,
                top: (fxKeyStripRulerHeight - 10) / 2,
                width: 2,
                height: 10,
                child: DecoratedBox(
                  decoration: BoxDecoration(
                    color: Color.lerp(t.hairlineStrong, t.textMuted, lit),
                    borderRadius: BorderRadius.circular(ShapeTokens.stadium),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// The strip's ruler: sparse labels on the comp's clock over the layer's own
/// span, and a scrub surface.
class _FxRuler extends StatelessWidget {
  final TimelineAxis axis;
  final int spanStart;
  final double fps;
  final PlayheadScrub scrub;

  const _FxRuler({
    required this.axis,
    required this.spanStart,
    required this.fps,
    required this.scrub,
  });

  int _frameAt(double x) =>
      spanStart + axis.frameAt(x).clamp(0, axis.frames < 0 ? 0 : axis.frames);

  void _menu(BuildContext context, TapUpDetails d) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final comp = ui.selectedComp;
    if (comp == null) return;
    showRulerMenu(
      context,
      comp: comp,
      at: d.globalPosition,
      frame: _frameAt(d.localPosition.dx),
      addMarker: (frame) async {
        addMarkerFrb(comp, frame: frame);
        ui.model.refresh();
      },
      setWork: (span) {
        comp.setWorkArea(span: span);
        ui.model.refresh();
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return GestureDetector(
      supportedDevices: dragDevices,
      key: const ValueKey('fx-key-strip-ruler'),
      behavior: HitTestBehavior.opaque,
      onTapDown: (d) => scrub.seek(ui, _frameAt(d.localPosition.dx), press: true),
      onHorizontalDragStart: (d) => scrub.seek(ui, _frameAt(d.localPosition.dx)),
      onHorizontalDragUpdate: (d) => scrub.seek(ui, _frameAt(d.localPosition.dx)),
      onHorizontalDragEnd: (_) => scrub.end(),
      onHorizontalDragCancel: scrub.end,
      onSecondaryTapUp: (d) => _menu(context, d),
      child: ClipRect(
        child: CustomPaint(
          painter: _FxRulerPainter(
            axis: axis,
            spanStart: spanStart,
            fps: fps,
            ground: t.surface0,
            hairline: t.hairline,
            tick: t.hairlineStrong,
            label: t.mono.copyWith(fontSize: 9, color: t.textMuted),
          ),
        ),
      ),
    );
  }
}

class _FxRulerPainter extends CustomPainter {
  final TimelineAxis axis;
  final int spanStart;
  final double fps;
  final Color ground;
  final Color hairline;
  final Color tick;
  final TextStyle label;

  const _FxRulerPainter({
    required this.axis,
    required this.spanStart,
    required this.fps,
    required this.ground,
    required this.hairline,
    required this.tick,
    required this.label,
  });

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = ground);
    final edge = Paint()
      ..color = hairline
      ..strokeWidth = 1;
    canvas.drawLine(Offset(0.5, 0), Offset(0.5, size.height), edge);
    canvas.drawLine(Offset(0, size.height - 0.5),
        Offset(size.width, size.height - 0.5), edge);
    if (axis.frames <= 0 || fps <= 0 || axis.perFrame <= 0) return;
    final pxPerSec = axis.perFrame * fps;
    final step = rulerLabelStepSeconds(pixelsPerSecond: pxPerSec);
    final minor = rulerMinorStepSeconds(
        pixelsPerSecond: pxPerSec, labelStep: step, fps: fps);
    final start = spanStart / fps;
    final end = (spanStart + axis.frames) / fps;
    final quiet = Paint()
      ..color = hairline
      ..strokeWidth = 1;
    final strong = Paint()
      ..color = tick
      ..strokeWidth = 1;
    double xOf(double seconds) => axis.xOf(seconds * fps - spanStart);
    // Ticks on the comp's own clock, so a layer starting at 2.3 s is
    // labelled 03s where that second falls on it, not 00s at its edge.
    if (minor < step) {
      for (var s = (start / minor).ceil() * minor; s <= end; s += minor) {
        final x = xOf(s);
        canvas.drawLine(Offset(x, size.height - 4), Offset(x, size.height), quiet);
      }
    }
    for (var s = (start / step).ceil() * step; s <= end; s += step) {
      final x = xOf(s);
      canvas.drawLine(Offset(x, size.height - 7), Offset(x, size.height), strong);
      final text = TextPainter(
        text: TextSpan(text: rulerLabelOf(s), style: label),
        textDirection: TextDirection.ltr,
      )..layout();
      final fits = x + 3 + text.width <= size.width;
      text.paint(canvas, Offset(fits ? x + 3 : x - 3 - text.width, 1));
    }
  }

  @override
  bool shouldRepaint(_FxRulerPainter old) =>
      old.spanStart != spanStart ||
      old.fps != fps ||
      old.ground != ground ||
      old.hairline != hairline ||
      old.tick != tick ||
      old.label != label ||
      old.axis.frames != axis.frames ||
      old.axis.width != axis.width;
}

/// The playhead over the strip, following the frame on its own layer. Beyond
/// the span it stands at the edge it is past, dimmed, with a mark pointing
/// the way it went.
class _FxPlayhead extends StatelessWidget {
  final ValueListenable<int> playhead;
  final TimelineAxis axis;
  final int spanStart;

  const _FxPlayhead({
    required this.playhead,
    required this.axis,
    required this.spanStart,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final half = PlayheadMarker.halfWidthOf(t);
    final head = PlayheadMarker.headHeightOf(t);
    return RepaintBoundary(
      child: ValueListenableBuilder<int>(
        valueListenable: playhead,
        builder: (context, frame, child) {
          final rel = frame - spanStart;
          final beyond = rel < 0 ? -1 : (rel > axis.frames ? 1 : 0);
          final x = axis.xOf(rel.clamp(0, axis.frames));
          return Stack(
            children: [
              Positioned(
                left: x - half,
                top: 0,
                bottom: 0,
                child: Opacity(opacity: beyond == 0 ? 1 : 0.45, child: child),
              ),
              if (beyond != 0)
                Positioned(
                  left: beyond < 0 ? x + half + 1 : x - half - 7,
                  top: (head - 6) / 2,
                  child: CustomPaint(
                    size: const Size(6, 6),
                    painter: _BeyondPainter(colour: t.accent, left: beyond < 0),
                  ),
                ),
            ],
          );
        },
        child: const PlayheadMarker(),
      ),
    );
  }
}

class _BeyondPainter extends CustomPainter {
  final Color colour;
  final bool left;
  const _BeyondPainter({required this.colour, required this.left});

  @override
  void paint(Canvas canvas, Size size) {
    final path = left
        ? (Path()
          ..moveTo(size.width, 0)
          ..lineTo(0, size.height / 2)
          ..lineTo(size.width, size.height)
          ..close())
        : (Path()
          ..moveTo(0, 0)
          ..lineTo(size.width, size.height / 2)
          ..lineTo(0, size.height)
          ..close());
    canvas.drawPath(path, Paint()..color = colour);
  }

  @override
  bool shouldRepaint(_BeyondPainter old) =>
      old.colour != colour || old.left != left;
}

/// One row's lane in the strip: the Timeline's own [KeyLane] over the row's
/// keys, and the ground under it. Nothing at all outside the strip.
///
/// A row hands over the same channels and write its stopwatch uses, so a key
/// moved here is committed by the row exactly as a key added there is.
class FxKeyLane extends StatefulWidget {
  final String rowKey;
  final List<BridgeScalar> scalars;
  final ValueChanged<List<BridgeScalar>> onWrite;

  const FxKeyLane({
    super.key,
    required this.rowKey,
    required this.scalars,
    required this.onWrite,
  });

  bool get animated => rowKeysOf(scalars).isNotEmpty;

  @override
  State<FxKeyLane> createState() => _FxKeyLaneState();
}

class _FxKeyLaneState extends State<FxKeyLane>
    with AutomaticKeepAliveClientMixin {
  @override
  bool get wantKeepAlive => widget.animated;

  _LaneEntry? _entry;
  _FxKeyStripHostState? _host;

  Offset? _down;
  int _downButtons = 0;

  @override
  void didUpdateWidget(FxKeyLane oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.animated != widget.animated) updateKeepAlive();
    if (oldWidget.rowKey != widget.rowKey) {
      _detach(oldWidget.rowKey);
      _down = null;
    }
  }

  void _detach(String key) {
    final old = _entry;
    if (old != null) _host?._unregister(key, old);
    _entry = null;
    _host = null;
  }

  void _tell(FxKeyStripScope scope) {
    final old = _entry;
    if (old != null) {
      _host?._carryPicks(widget.rowKey, old.scalars, widget.scalars);
      _host?._unregister(widget.rowKey, old);
    }
    _entry = (scalars: widget.scalars, onWrite: widget.onWrite);
    _host = scope._host;
    _host!._register(widget.rowKey, _entry!);
  }

  @override
  void dispose() {
    _detach(widget.rowKey);
    super.dispose();
  }

  List<BridgeKeyframe> get _keys => rowKeysOf(widget.scalars);

  /// A click on the lane's ground: `Ctrl` plants a key on an animated row at
  /// that frame, a plain click lets everything go, as the Timeline's ground
  /// does.
  void _tapGround(FxKeyStripScope scope, Offset local) {
    final keyboard = HardwareKeyboard.instance;
    if (!keyboard.isControlPressed && !keyboard.isMetaPressed) {
      scope._host._deselectAll();
      return;
    }
    if (_keys.isEmpty && !widget.rowKey.contains('/lane/')) return;
    final frame = scope.axis.frameAt(local.dx).clamp(0, scope.axis.frames) +
        scope.spanStart -
        scope.keyOffset;
    scope._host._plantKey(widget.rowKey, frame);
  }

  /// The key under [dx], within the grab a lane's own slots give, or null.
  int? _keyAt(FxKeyStripScope scope, double dx) {
    final keys = _keys;
    int? best;
    var span = 6.0 + 1e-9;
    for (var i = 0; i < keys.length; i++) {
      final near = scope.axis.frameAtExact(dx) - scope.shift;
      final d = (scope.axis.xOf(
                  laneKeyFrame(keys[i], scope.fps, scope.on, near) +
                      scope.shift) -
              dx)
          .abs();
      if (d <= span) {
        span = d;
        best = i;
      }
    }
    return best;
  }

  /// A click on a key picks it. In the Timeline the diamond's own drag
  /// recogniser takes the click, being alone in the arena; here the panel's
  /// list and its ground both hold recognisers, and a drag that never moved
  /// loses to them on release. So the click is read off the pointer itself,
  /// and a press that travelled is left to the drag.
  void _clicked(FxKeyStripScope scope, PointerUpEvent e) {
    final down = _down;
    _down = null;
    if (down == null || _downButtons != kPrimaryButton) return;
    final slop = e.kind == PointerDeviceKind.mouse ? 4.0 : kTouchSlop;
    if ((e.localPosition - down).distance >= slop) return;
    final i = _keyAt(scope, down.dx);
    if (i == null) return;
    final keyboard = HardwareKeyboard.instance;
    scope._host._select(
        '${widget.rowKey}#$i',
        keyboard.isShiftPressed ||
            keyboard.isControlPressed ||
            keyboard.isMetaPressed);
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final scope = FxKeyStripScope.maybeOf(context);
    if (scope == null || scope.width <= 0) return const SizedBox.shrink();
    _tell(scope);
    final keys = _keys;
    final summary = FxLaneSummary.of(context);
    return ValueListenableBuilder<Set<String>>(
      valueListenable: scope.selected,
      builder: (context, selected, _) => Stack(
        children: [
          Positioned.fill(
            child: GestureDetector(
              key: ValueKey<String>('fx-lane-${widget.rowKey}'),
              behavior: HitTestBehavior.opaque,
              onTapUp: (d) => _tapGround(scope, d.localPosition),
            ),
          ),
          if (keys.isNotEmpty || summary.isNotEmpty)
            Positioned.fill(
              child: Listener(
                onPointerDown: (e) {
                  _down = e.localPosition;
                  _downButtons = e.buttons;
                },
                onPointerUp: (e) => _clicked(scope, e),
                onPointerCancel: (_) => _down = null,
                child: KeyLane(
                rowId: widget.rowKey,
                keys: keys,
                summaryKeys: summary,
                axis: scope.axis,
                fps: scope.fps,
                fpsNum: scope.fpsNum,
                fpsDen: scope.fpsDen,
                magnet: true,
                barShift: scope.shift,
                on: scope.on,
                snapTargets: const [],
                readSnapTargets: () => scope._snapTargets(
                    Provider.of<LumitUiState>(context, listen: false)),

                selectedKeys: selected,
                stretch: scope.stretch,
                onSelectKey: (i, additive) =>
                    scope._host._select('${widget.rowKey}#$i', additive),
                onKeyMenu: (i, at) =>
                    scope._host._keyMenu(context, '${widget.rowKey}#$i', at),
                onMoveKeys: scope._host._moveKeys,
                onChanged: () {},
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class FxLaneSummary extends InheritedWidget {
  final List<BridgeKeyframe> keys;
  const FxLaneSummary({super.key, required this.keys, required super.child});

  static List<BridgeKeyframe> of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<FxLaneSummary>()?.keys ?? const [];

  @override
  bool updateShouldNotify(FxLaneSummary old) => keys != old.keys;
}

/// An effect heading's lane: every key the effect carries, as the small
/// marks a shut layer's row draws in the Timeline. A statement, not a target.
class FxKeySummaryLane extends StatelessWidget {
  final List<BridgeKeyframe> keys;
  const FxKeySummaryLane({super.key, required this.keys});

  @override
  Widget build(BuildContext context) {
    final scope = FxKeyStripScope.maybeOf(context);
    if (scope == null || scope.width <= 0 || keys.isEmpty) {
      return const SizedBox.shrink();
    }
    final t = ThemeScope.of(context).theme;
    final clock = clockIn(scope.on);
    final places = [
      for (final (i, k) in keys.indexed)
        if (clock == null)
          KeyPlace.at(i, laneKeyFrame(k, scope.fps))
        else
          ...keyPlacesOf(i, clock, rationalSeconds(k.time) * scope.fps),
    ];
    return CustomPaint(
      painter: LaneKeysPainter(
        frames: [for (final p in places) p.frame + scope.shift],
        selected: const {},
        axis: scope.axis,
        colour: t.animated,
        chosen: t.textPrimary,
        half: laneKeyHalf / 2,
        corner: t.m.keyCorner / 2,
        shapes: [for (final p in places) keyShapeOf(keys[p.index])],
      ),
    );
  }
}

class FxKeyStripToggle extends StatelessWidget {
  const FxKeyStripToggle({super.key});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ws = Provider.of<LumitUiState>(context, listen: false).workspace;
    return ListenableBuilder(
      listenable: ws,
      builder: (context, _) => LumitTooltip(
        message: ws.fxKeyStrip ? l10n.tipHideKeyStrip : l10n.tipShowKeyStrip,
        child: HouseButton(
          key: const ValueKey('fx-key-strip-toggle'),
          frameless: true,
          small: true,
          padding: const EdgeInsets.symmetric(horizontal: 3, vertical: 2),
          onPressed: () => ws.setFxKeyStrip(!ws.fxKeyStrip),
          child: ToggleGlyph(LumitIcons.addKey,
              on: ws.fxKeyStrip,
              size: iconSize,
              colour: ws.fxKeyStrip ? t.textPrimary : t.textMuted),
        ),
      ),
    );
  }
}
