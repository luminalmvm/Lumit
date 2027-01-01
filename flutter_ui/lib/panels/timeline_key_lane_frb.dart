
import 'package:flutter/gestures.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import '../l10n/strings.dart';
import '../state/copies.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeLayerKind;
import '../state/timecode.dart';
import '../state/staged_edit.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'key_block.dart';
import 'stagger.dart';
import 'timeline_extras_frb.dart';
import 'layer_fold_frb.dart';
import 'timeline_snap.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_bar_frb.dart';
import 'timeline_outline_frb.dart';
import 'timeline_key_block_frb.dart';
import '../shell/keyframe_dialogs_frb.dart' show showKeyframeSpeedFrb;
import 'graph_channels.dart' show GraphChannel, graphChannelUnit;
import 'graph_key_fields.dart' show showKeyValuesPopover;
import 'graph_clipboard.dart'
    show
        copySelectedEase,
        easeClipboard,
        graphKeyClipboard,
        pasteEaseOnSelection;
import 'graph_edits.dart';
import 'dynamic_ease.dart';
import 'easing_editor.dart' show dynamicShapeName;
import 'graph_maths.dart' show TangentMode, easyEase, rationalSeconds;
import 'package:lumit_flutter/state/group_clock.dart';

/// One keyed property's lane: its keyframes as diamonds, each draggable in
/// time.
///
/// With the magnet on, a drag lands on whole frames; with it off the key may
/// sit *between* frames (docs/07 §4.5) — the times are exact rationals either
/// way. The gesture holds its offset in Dart and commits once on release, so
/// a drag is one undo step; a move onto a neighbour is refused and the key
/// simply stays where it was.
class KeyLane extends StatefulWidget {
  /// The layer and row the lane stands for, where it has them. The Effect
  /// controls strip draws the same lane over a row's channels and has
  /// neither.
  final BridgeLayerEntry? entry;
  final LayerFoldRow? row;
  final String rowId;
  final List<BridgeKeyframe> keys;
  final List<BridgeKeyframe> summaryKeys;
  final TimelineAxis axis;
  final double fps;
  final int fpsNum;
  final int fpsDen;
  final bool magnet;

  /// How far this layer's bar has been moved by a drag in flight, in frames
  /// (§6.26) — [keyShiftOf]. Zero except while its own bar is being moved.
  final int barShift;

  final CompositionReference? on;
  final double ownShift;

  /// Everything on the Timeline this lane's keys may land on (docs/07 §4.5),
  /// gathered once for the panel and handed down — the list is the same for
  /// every lane, so building it per lane would be the same work many times.
  /// This lane's own keys are already left out of it.
  final List<SnapTarget> snapTargets;
  final List<SnapTarget> Function()? readSnapTargets;
  final Set<String> selectedKeys;

  /// The keys of this lane that other people in a shared project have
  /// selected, by index, with the colour of each person who has it. Ringed.
  /// The layer Timeline rings its lanes from one overlay instead and leaves
  /// this empty.
  final Map<int, List<Color>> others;

  /// The block stretch in flight. A key this gesture holds draws where
  /// the stretch puts it, so the diamonds travel with the box rather than
  /// waiting for the release — the same live reading a bar drag gives.
  final ValueNotifier<KeyStretch?> stretch;

  /// Click a diamond to select it — the second way into the key selection the
  /// F9 family and the easing buttons act on, beside the marquee. Additive
  /// (Shift, Ctrl) toggles one in or out of the catch.
  final void Function(int index, bool additive) onSelectKey;

  /// Right-click on one of this lane's diamonds, at the pointer in global
  /// coordinates.
  final void Function(int index, Offset position) onKeyMenu;

  /// The release of a key drag: write the whole selection where the gesture
  /// has carried it (6.24). The area does the writing, because the keys are on
  /// rows this lane does not have.
  final ValueChanged<KeyStretch> onMoveKeys;

  final void Function(KeyStretch moved)? onStageKeys;

  final ProjectReference? project;

  final List<List<String>> Function()? staggerUnits;
  final VoidCallback onChanged;

  final ClipLane? band;

  const KeyLane({
    this.band,
    super.key,
    this.entry,
    this.row,
    required this.rowId,
    required this.keys,
    this.summaryKeys = const [],
    required this.axis,
    required this.fps,
    required this.fpsNum,
    required this.fpsDen,
    required this.magnet,
    required this.barShift,
    this.on,
    this.ownShift = 0,
    required this.snapTargets,
    this.readSnapTargets,
    required this.selectedKeys,
    this.others = const {},
    required this.stretch,
    required this.onSelectKey,
    required this.onKeyMenu,
    required this.onMoveKeys,
    this.onStageKeys,
    this.project,
    this.staggerUnits,
    required this.onChanged,
  });

  @override
  State<KeyLane> createState() => _KeyLaneState();
}

/// Past this many keys a lane stops building a widget per key and takes the
/// hit-strip below instead. An imported After Effects camera arrives with a
/// baked key per frame — thousands per property — and a `Positioned` +
/// `MouseRegion` + `GestureDetector` per key made every rebuild, layout and
/// hit-test of the panel pay for all of them (the ~10 fps "camera twirled
/// open" report). Hand-keyed lanes stay under this and keep the per-key
/// widgets, whose keys the tests drive by name.
const int keyLaneSlotBudget = 64;

class _KeyLaneState extends State<KeyLane> with SingleTickerProviderStateMixin {
  late final _motion = AnimationController(vsync: this, value: 1);
  List<double> _lastFrames = const [];
  List<double> _before = const [];
  Set<int> _lastSelection = const {};
  Set<int> _beforeSelection = const {};
  String? _lastRow;
  int? _lastClipStart;
  bool _direct = false;

  int? _dragging;
  int _slot = 0;
  double? _near;
  List<KeyPlace> _places = const [];
  final _keySnap = PlayheadSnap();
  List<SnapTarget>? _gestureTargets;

  /// Where each key draws, in lane pixels, for the frame being built — what
  /// the dense strip resolves a pointer against. In key order, which is
  /// x-sorted except while a stretch carries a subset; a drag in flight owns
  /// the pointer, so nothing resolves against the moved marks anyway.
  List<double> _xs = const [];

  /// The dense strip's hovered key, feeding the painter directly
  /// ([LaneKeysPainter.hoverOf]) so a hover crossing thousands of marks
  /// repaints one lane and rebuilds nothing.
  final ValueNotifier<int?> _hoverIx = ValueNotifier<int?>(null);

  /// The keys this drag is carrying, captured at its start (6.24) — the whole
  /// lane selection, which is spread across rows this lane cannot see.
  Set<String> _held = const {};

  /// The rows a stagger drag moves, grouped and in order, or null on a
  /// plain move.
  List<List<String>>? _units;

  /// Whether a modifier was down when the gesture began, so a release that
  /// turns out to have been a click toggles rather than replaces.
  bool _additive = false;
  bool _holds = false;

  /// Whether the start of the gesture already took the key into the selection.
  /// If it did, a release that turns out to have been a click must not act
  /// again: `Ctrl` would toggle straight back out the key the press just added.
  bool _pickedAtStart = false;

  /// Which of this lane's keys the pointer is over (§4.2, polish 26). The mark
  /// brightens halfway to `text_primary` — the pre-selection hint, saying "this
  /// is the one a click would take" — and says nothing else: the time and the
  /// value appear only once a drag starts (P1).
  int? _hovered;

  /// Pixels the gesture has moved. The frame offset is always derived from
  /// this running total rather than summed per event, for the same reason the
  /// bar drag does it: per-event rounding reads as mouse acceleration.
  double _deltaPx = 0;

  /// What the drag in flight last landed on, so the capture can be drawn. The
  /// spec requires the target to be indicated at the moment it takes the drag —
  /// without it a key that jumps reads as a fault rather than a service.
  SnapTarget? _caught;

  /// `Escape` while the button is down puts the key back and writes nothing
  /// (P3). The drag was staged in Dart and had written nothing yet, so the way
  /// out costs no undo step — it simply never becomes one.
  final DragEscape _escape = DragEscape();

  /// The lanes' horizontal scroll while a drag holds a key. Taking the pointer
  /// to either end of the lanes scrolls them, and whatever scrolls by is added
  /// to the key's travel, so it stays under the pointer.
  ScrollPosition? _hScroll;
  EdgeDraggingAutoScroller? _edgeScroll;
  double _scrolledFrom = 0;

  /// Around the pointer, in global coordinates. The lanes scroll once this
  /// reaches either end of them, so they start 20 pixels short of the end:
  /// a maximised window's right end is the screen's, and the pointer stops
  /// there.
  Rect _pointer = Rect.zero;

  /// Asked again after every step, as the pointer may be held still.
  void _scrollToPointer() => _edgeScroll?.startAutoScrollIfNecessary(_pointer);

  void _followScroll() {
    final p = _hScroll;
    if (p == null) return;
    setState(() => _deltaPx += p.pixels - _scrolledFrom);
    _scrolledFrom = p.pixels;
    _publish();
  }

  void _stopScroll() {
    _edgeScroll?.stopAutoScroll();
    _edgeScroll = null;
    _hScroll?.removeListener(_followScroll);
    _hScroll = null;
  }

  void _dragBy(DragUpdateDetails d) {
    setState(() => _deltaPx += d.delta.dx);
    _publish();
    final moved = widget.stretch.value;
    final stage = widget.onStageKeys;
    if (moved == null) {
      _tick.cancel();
    } else if (stage != null) {
      _tick.tick(widget.project, () => stage(moved));
    }
    _pointer = Rect.fromCenter(center: d.globalPosition, width: 40, height: 0);
    _scrollToPointer();
  }

  @override
  void dispose() {
    _stopScroll();
    _escape.dispose();
    _motion.dispose();
    _hoverIx.dispose();
    _tick.cancel();
    if (_dragging != null) {
      final stretch = widget.stretch;
      WidgetsBinding.instance
          .addPostFrameCallback((_) => stretch.value = null);
    }
    super.dispose();
  }

  final StagedEdit _tick = StagedEdit();

  /// The key nearest [dx], within the twelve-pixel grab the per-key slots
  /// give, or null on open ground. Binary search over [_xs].
  int? _nearestKey(double dx) {
    if (_xs.isEmpty) return null;
    var lo = 0;
    var hi = _xs.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (_xs[mid] < dx) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    int? best;
    var span = 6.0 + 1e-9;
    // The neighbour on each side of the insertion point; on a tie the later
    // key wins, which is what the stacked per-key slots answered too.
    for (final i in [lo - 1, lo]) {
      if (i < 0 || i >= _xs.length) continue;
      final d = (dx - _xs[i]).abs();
      if (d <= span) {
        span = d;
        best = i;
      }
    }
    return best;
  }

  double _reach(int place, int side) {
    var reach = 6.0;
    for (final x in _xs) {
      final half = (x - _xs[place]) * side / 2;
      if (half > 0 && half < reach) reach = half;
    }
    return reach;
  }

  int? _keyNear(double dx) => switch (_nearestKey(dx)) {
        final at? when at < _places.length => _places[at].index,
        _ => null,
      };

  void _beginKeyDrag(int place) {
    if (place >= _places.length) return;
    final i = _places[place].index;
    final keyboard = HardwareKeyboard.instance;
    // Read at the gesture's **start**, because the modifier decides what the
    // gesture means when it begins.
    _holds = staggerKeysHeld();
    _additive = keyboard.isShiftPressed ||
        keyboard.isControlPressed ||
        keyboard.isMetaPressed;
    // **A key already in the catch keeps the catch** (6.24) — the rule the
    // graph's own key drag follows, and the rule the key menu already
    // followed. A key *outside* the catch takes it, so a drag always carries
    // something that includes the key in hand.
    _pickedAtStart = !widget.selectedKeys.contains('${widget.rowId}#$i');
    if (_pickedAtStart) widget.onSelectKey(i, _additive);
    setState(() {
      _gestureTargets = widget.readSnapTargets?.call();
      _dragging = i;
      _slot = _places.take(place).where((p) => p.index == i).length;
      _near = clockIn(widget.on) == null ? null : _places[place].frame;
      _keySnap.begin(
          laneKeyFrame(widget.keys[i], widget.fps, widget.on, _near) +
              widget.barShift);
      _deltaPx = 0;
      // Captured now so the set cannot change underneath the drag, exactly as
      // the block stretch captures its own.
      _held = {...widget.selectedKeys};
      final units = staggerKeysHeld() ? widget.staggerUnits?.call() : null;
      _units = units != null && units.length > 1 ? units : null;
    });
    final scrollable = Scrollable.maybeOf(context, axis: Axis.horizontal);
    if (scrollable != null) {
      _edgeScroll = EdgeDraggingAutoScroller(scrollable,
          velocityScalar: 50, onScrollViewScrolled: _scrollToPointer);
      _hScroll = scrollable.position..addListener(_followScroll);
      _scrolledFrom = scrollable.position.pixels;
    }
    _escape.begin(_abandon);
  }

  /// Where key [i] draws — its own time, plus whichever gesture has hold of
  /// it: this lane's own drag, or the block stretch running across every lane.
  double _frameOf(int i) {
    // The bar's own travel first (§6.26): while its layer is being moved every
    // key on it draws that far along, which is where the release will leave
    // them. Nothing else here can be in flight at the same time — one pointer,
    // one gesture — so the shift simply moves the ground under all three
    // branches below.
    final near = widget.stretch.value?.near ?? _near;
    final base = laneKeyFrame(widget.keys[i], widget.fps, widget.on, near) +
        widget.barShift.toDouble();
    // A block stretch and a single key's drag cannot both be in flight — the
    // handle and the diamond are two gestures on one pointer — so the stretch
    // is answered first and answered whole.
    final held = widget.stretch.value;
    if (held != null && held.keys.contains('${widget.rowId}#$i')) {
      return held.frameOf(
        base,
        row: widget.rowId,
        whole: keysSnap(widget.magnet),
      );
    }
    return base;
  }

  /// Where the drag has taken the key it holds: the pointer's travel, held
  /// inside the axis and taken to the nearest target (docs/07 §4.5).
  ///
  /// The one key the hand is on decides the travel; [_publish] then applies
  /// that travel to the whole selection, so a run of keys keeps its shape
  /// rather than each of them finding its own target — the rule the graph's
  /// key drag has always followed.
  double _snappedFrame(int i) {
    final base = laneKeyFrame(widget.keys[i], widget.fps, widget.on, _near) +
        widget.barShift.toDouble();
    final perFrame = widget.axis.perFrame;
    final moved = perFrame <= 0 ? base : base + _deltaPx / perFrame;
    final clamped = moved.clamp(0.0, widget.axis.frames.toDouble());
    final own = {
      for (final frame in laneKeyFrames(widget.keys, widget.fps, widget.on))
        frame + widget.barShift,
    };
    final enabled = keysSnap(widget.magnet);
    _caught = _keySnap.update(
      frame: clamped,
      targets: _gestureTargets ?? widget.snapTargets,
      exclude: (target) => target.kind == SnapKind.keyframe && own.contains(target.frame),
      perFrame: perFrame,
      includePlayhead: true,
      wholeFrames: false,
      enabled: enabled,
    );
    if (_deltaPx.abs() < 0.5) {
      _caught = null;
      return base;
    }
    return _caught?.frame ?? (enabled ? clamped.roundToDouble() : clamped);
  }

  /// Tell every lane how far the gesture has carried the selection (6.24).
  ///
  /// Broadcast rather than kept here for the reason the block stretch is: the
  /// keys in hand sit on rows in another part of the tree, and a travel only
  /// this lane knew about would move one diamond while the rest of the
  /// selection sat still until the release put them somewhere they had not
  /// been seen to go.
  ///
  /// Nothing to say while the travel is zero, and so nothing published: a
  /// gesture that has not moved leaves every key reading its own time, which is
  /// what keeps a key already sitting between frames from being rounded onto
  /// one by a drag that went nowhere.
  void _publish() {
    final i = _dragging;
    if (i == null) return;
    final base = laneKeyFrame(widget.keys[i], widget.fps, widget.on, _near) +
        widget.barShift.toDouble();
    final by = _snappedFrame(i) - base;
    final units = _units;
    if (by == 0) {
      widget.stretch.value = null;
    } else if (units != null) {
      widget.stretch.value = KeyStretch.fan(
          keys: _held,
          byRow: staggerRows(units, widget.rowId, by),
          near: _near);
    } else {
      widget.stretch.value = KeyStretch.shift(keys: _held, by: by, near: _near);
    }
  }

  void _abandon() {
    _stopScroll();
    _tick.cancel();
    widget.stretch.value = null;
    if (!mounted) return;
    setState(() {
      _dragging = null;
      _near = null;
      _gestureTargets = null;
      _deltaPx = 0;
      _caught = null;
    });
  }

  /// The release: every key the gesture held written where it has been seen to
  /// travel, as one undo step (6.24).
  ///
  /// **A gesture that never moved was a click**, and a click on a key selects
  /// exactly that key. The two are told apart here rather than by a second
  /// recogniser because the diamond has only one, deliberately: a tap
  /// recogniser beside the drag would make the drag wait out the slop, and the
  /// pixels it waited through are frames the key would never travel.
  void _commit(int index) {
    _stopScroll();
    final moved = widget.stretch.value;
    if (moved != null) _direct = true;
    final wasClick = _deltaPx == 0;
    widget.stretch.value = null;
    setState(() {
      _dragging = null;
      _near = null;
      _gestureTargets = null;
      _deltaPx = 0;
      _caught = null;
    });
    if (wasClick) {
      _tick.cancel();
      if (_holds) {
        if (_pickedAtStart) widget.onSelectKey(index, false);
        KeyHoldScope.toggleIn(context);
        return;
      }
      if (!_pickedAtStart) widget.onSelectKey(index, _additive);
      return;
    }
    // A drag that stayed inside the frame it started on writes nothing — there
    // is no travel to apply, and an undo step for it would undo nothing.
    if (moved != null) widget.onMoveKeys(moved);
    _tick.cancel();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    // Rebuilt while a block stretch runs, so this lane's keys travel with the
    // box. Listening rather than reading once: the stretch is written
    // by a handle in another part of the tree, and a lane that only read it at
    // build time would show the box moving over keys that had not.
    return ValueListenableBuilder<KeyStretch?>(
      valueListenable: widget.stretch,
      builder: (context, _, __) => _lane(context, t),
    );
  }

  List<KeyPlace> _placesNow({required bool sorted}) {
    final clock = clockIn(widget.on);
    if (clock == null) {
      return [
        for (var i = 0; i < widget.keys.length; i++) KeyPlace.at(i, _frameOf(i)),
      ];
    }
    final held = widget.stretch.value;
    final out = <KeyPlace>[
      for (final (i, key) in widget.keys.indexed)
        ...keyPlacesOf(
            i,
            clock,
            held != null && held.keys.contains('${widget.rowId}#$i')
                ? clock.ownAt(_frameOf(i))
                : rationalSeconds(key.time) * widget.fps + widget.ownShift),
    ];
    final dragging = _dragging;
    if (dragging != null) {
      final now = out.where((p) => p.index == dragging).length;
      for (var nth = now; nth <= _slot; nth++) {
        out.add(KeyPlace(dragging, _frameOf(dragging), _frameOf(dragging),
            shown: true, nth: nth));
      }
    }
    if (sorted) out.sort((a, b) => a.frame.compareTo(b.frame));
    return out;
  }

  Widget _lane(BuildContext context, LumitTheme t) {
    // Worked out once for the build: [_frameOf] is where the snap is decided
    // and where [_caught] is set, so asking it twice per key would answer the
    // same question twice and leave the indicator depending on which of the
    // two calls ran last.
    final dense = widget.keys.length > keyLaneSlotBudget;
    final places = _places = _placesNow(sorted: dense);
    final frames = [for (final p in places) p.frame];
    _xs = [for (final f in frames) widget.axis.xOf(f)];
    final caught = _caught;
    final dragging = _dragging;
    final selected = {
      if (widget.selectedKeys.isNotEmpty)
        for (final (i,p) in places.indexed)
          if (widget.selectedKeys.contains('${widget.rowId}#${p.index}')) i,
    };
    final direct = dense || dragging != null || widget.stretch.value != null || widget.barShift != 0;
    final spec = ThemeScope.of(context).motion.makeWay;
    final start = widget.band?.clip.startFrame;
    final animate = !direct && !_direct && !spec.isStill &&
        _lastRow == widget.rowId && _lastClipStart == start;
    _lastClipStart = start;
    if (!animate) {
      if (_motion.isAnimating) _motion.value = 1;
    } else if (!listEquals(frames, _lastFrames) || !setEquals(selected, _lastSelection)) {
      _before = _lastFrames;
      _beforeSelection = _lastSelection;
      _motion.duration = spec.duration;
      _motion.forward(from: 0);
    }
    _lastRow = widget.rowId;
    _lastFrames = dense ? const [] : frames;
    _lastSelection = selected;
    _direct = direct;
    final band = widget.band;
    final height = t.density.laneRow / (band?.count ?? 1);
    final top = (band?.slot ?? 0) * height;
    final tint = band == null ? null : switch (shownClipLabel(band.clip)) {
      final label? => t.labelColour(label),
      null => widget.entry?.info.kind == BridgeLayerKind.audio
          ? timelineAudioTint(t, band.label) : t.labelColour(band.label),
    };
    final owned = band == null ? null : switch (clockIn(widget.on)) {
      final clock? => () {
          final spans = clock.spansOrEdge(
              band.clip.startFrame.toDouble(), band.clip.endFrame.toDouble());
          return (spans.first.from, spans.last.to);
        }(),
      null => (band.clip.startFrame.toDouble(), band.clip.endFrame.toDouble()),
    };
    Widget hint(Widget child) => band == null ? child : LumitTooltip(
      message: '${shownClipName(band.clip)} · ${timecodeOfRate(owned!.$1.floorNear, widget.fpsNum, widget.fpsDen)}',
      maxWidth: 320,
      child: child,
    );
    // **Every child of this Stack carries a key**, and the keys stay the same
    // whether or not a snap has been caught.
    //
    // A child appearing part-way down an unkeyed list makes Flutter pair each
    // new child with the *old* child in that slot, so the diamonds' gesture
    // detectors would be torn down and rebuilt mid-gesture, and a recogniser
    // destroyed while it holds a pointer ends its drag.
    return Stack(
      children: [
        if (widget.summaryKeys.isNotEmpty)
          Positioned.fill(
            key: const ValueKey<String>('tl-lane-summary'),
            top: top,
            bottom: t.density.laneRow - top - height,
            child: KeySummary(
              keys: widget.summaryKeys,
              fps: widget.fps,
              shift: widget.barShift,
              axis: widget.axis,
            ),
          ),
        Positioned.fill(
          key: const ValueKey<String>('tl-lane-diamonds'),
          top: top,
          bottom: t.density.laneRow - top - height,
          child: CustomPaint(
            painter: LaneKeysPainter(
              frames: frames,
              ownership: owned == null || tint == null ? null : (
                start: owned.$1 + widget.barShift,
                end: owned.$2 + widget.barShift,
                tint: tint,
              ),
              half: height < 12 ? height * 0.39 : laneKeyHalf,
              selected: selected,
              motion: _motion.isAnimating ? _motion : null,
              before: _before,
              beforeSelection: _beforeSelection,
              axis: widget.axis,
              colour: t.animated,
              chosen: t.textPrimary,
              corner: t.m.keyCorner.clamp(0.0, height * 0.14),
              hovered: dense ? null : _hovered,
              hoverOf: dense ? _hoverIx : null,
              // The same size and the same shapes in both modes: a key says
              // its interpolation wherever it is drawn, and says it at the
              // size it is aimed at.
              shapes: [for (final p in places) keyShapeOf(widget.keys[p.index])],
                unseen: {for(final (i,p) in places.indexed) if(!p.shown) i},
              rings: [
                if (widget.others.isNotEmpty)
                  for (final (at, p) in places.indexed)
                    for (final (inside, colour)
                        in (widget.others[p.index] ?? const <Color>[]).indexed)
                      (at, colour, inside),
              ],
            ),
          ),
        ),
        if (caught != null)
          Positioned(
            key: const ValueKey<String>('tl-lane-snap-caught'),
            left: widget.axis.xOf(caught.frame) - 0.5,
            top: 0,
            bottom: 0,
            width: 1,
            child: IgnorePointer(
              child: ColoredBox(color: t.m.accentLine),
            ),
          ),
        if (dense)
          // One widget for the whole lane past the slot budget: the strip's
          // render object claims only the pixels a per-key slot would have
          // (twelve around each mark, so the marquee keeps the ground), and the
          // handlers resolve which key from the pointer.
          Positioned.fill(
            key: ValueKey<String>('tl-key-strip-${widget.rowId}'),
            top: top,
            bottom: t.density.laneRow - top - height,
            child: hint(MouseRegion(
              hitTestBehavior: HitTestBehavior.deferToChild,
              cursor: SystemMouseCursors.resizeLeftRight,
              onHover: (d) => _hoverIx.value = _nearestKey(d.localPosition.dx),
              onExit: (_) => _hoverIx.value = null,
              child: GestureDetector(
                dragStartBehavior: DragStartBehavior.down,
                behavior: HitTestBehavior.deferToChild,
                supportedDevices: dragDevices,
                onSecondaryTapUp: (d) {
                  final i = _keyNear(d.localPosition.dx);
                  if (i != null) widget.onKeyMenu(i, d.globalPosition);
                },
                onHorizontalDragStart: (d) {
                  final i = _nearestKey(d.localPosition.dx);
                  if (i != null) _beginKeyDrag(i);
                },
                onHorizontalDragUpdate: (d) {
                  if (!_escape.running || _dragging == null) return;
                  _dragBy(d);
                },
                onHorizontalDragEnd: (_) {
                  final i = _dragging;
                  if (_escape.end() && i != null) _commit(i);
                },
                onHorizontalDragCancel: () {
                  _escape.end();
                  _abandon();
                },
                child: _KeyStripHit(xs: _xs),
              ),
            )),
          )
        else
          for (final (i, p) in places.indexed)
            Positioned(
              key: ValueKey<String>('tl-key-slot-${widget.rowId}#${p.name}'),
              left: _xs[i] - _reach(i, -1),
              top: top,
              width: _reach(i, -1) + _reach(i, 1),
              height: height,
              child: hint(MouseRegion(
                cursor: SystemMouseCursors.resizeLeftRight,
                // The grab slot is the hover target too: what brightens is
                // exactly what a press would take (P5).
                onEnter: (_) => setState(() => _hovered = i),
                onExit: (_) => setState(() {
                  if (_hovered == i) _hovered = null;
                }),
                child: GestureDetector(
                  key: ValueKey<String>('tl-key-${widget.rowId}#${p.name}'),
                  behavior: HitTestBehavior.opaque,
                  // Touching a diamond selects it, and a drag is a touch that
                  // went somewhere — so the drag's own start is where selection
                  // belongs. This recognizer is alone in the arena, which means
                  // it wins on release even when the pointer never moved: one
                  // callback covers the click and the drag, and no second
                  // recognizer competes for the sub-pixel-per-frame movements a
                  // lane drag is made of.
                  supportedDevices: dragDevices,
                  onSecondaryTapUp: (d) =>
                      widget.onKeyMenu(p.index, d.globalPosition),
                  dragStartBehavior: DragStartBehavior.down,
                  onHorizontalDragStart: (_) => _beginKeyDrag(i),
                  // Ignored once `Escape` has taken the drag: the pointer keeps
                  // travelling after it, and a key that started following again
                  // would make the way out look like a stutter.
                  onHorizontalDragUpdate: (d) {
                    if (!_escape.running) return;
                    _dragBy(d);
                  },
                  onHorizontalDragEnd: (_) {
                    if (_escape.end()) _commit(p.index);
                  },
                  onHorizontalDragCancel: () {
                    _escape.end();
                    _abandon();
                  },
                ),
              )),
            ),
        // The live readout, while the pointer is down: what frame the key has
        // reached and what it holds there (§4.2). Last in the stack so it is
        // over the diamonds, and gone the moment the drag ends — nothing at
        // rest (P1).
        if (dragging != null && dragging < widget.keys.length)
          _dragHint(_frameOf(dragging), widget.keys[dragging].value),
      ],
    );
  }

  /// The `f<frame> · <value>` pill beside the key being dragged.
  ///
  /// The value is the one this lane's own keys carry — a multi-axis row reads
  /// the first axis keyed there (`laneKeysOf`) — so the readout
  /// costs nothing but a lookup: a sampled row value would cross the bridge on
  /// every pointer move.
  Widget _dragHint(double frame, double value) {
    final x = widget.axis.xOf(frame);
    // Beside the key, or on its other side where the axis has run out: a
    // readout clipped by the edge is no readout.
    const pill = 72.0;
    final left = x + 8 + pill > widget.axis.width ? x - 8 - pill : x + 8;
    return Positioned(
      key: const ValueKey<String>('tl-key-drag-hint'),
      left: left,
      top: 1,
      child: HintPill(
        text: l10n.timelineKeyDragHint(frame.round(), keysNumberText(value)),
      ),
    );
  }
}

/// The dense lane's hit surface: a paintless box that claims only the pixels
/// within a key slot's reach (six either side of a mark), so the marquee and
/// the ground click keep everything between the keys — exactly the ground the
/// per-key slots left uncovered.
class _KeyStripHit extends LeafRenderObjectWidget {
  /// Key positions in lane pixels, in key order (x-sorted at rest; see
  /// [_KeyLaneState._xs]).
  final List<double> xs;

  const _KeyStripHit({required this.xs});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderKeyStripHit(xs);

  @override
  void updateRenderObject(
          BuildContext context, covariant _RenderKeyStripHit renderObject) =>
      renderObject.xs = xs;
}

class _RenderKeyStripHit extends RenderBox {
  List<double> xs;

  _RenderKeyStripHit(this.xs);

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) {
    if (!size.contains(position)) return false;
    // The nearest key by bisection; within six pixels the strip answers the
    // hit, elsewhere the pointer falls through to the ground below.
    var lo = 0;
    var hi = xs.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (xs[mid] < position.dx) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    final near = (lo < xs.length && (xs[lo] - position.dx).abs() <= 6.0) ||
        (lo > 0 && (position.dx - xs[lo - 1]).abs() <= 6.0);
    if (!near) return false;
    result.add(BoxHitTestEntry(this, position));
    return true;
  }
}

/// Where the row seams fall, in the painter's own coordinates — one entry per
/// hairline, each already **snapped to a whole pixel**.
///
/// **Why the snapping is the whole point.** Both halves of the Timeline draw
/// their seams with the same painter, but the lane side draws inside the
/// scrolled content (so its seams land on multiples of the row height, whole
/// numbers) while the outline side draws on an overlay pinned to the panel and
/// carries the scroll in [phase] instead. A scroll offset is very rarely a
/// whole number, and a 1px line drawn at, say, y = 21.8 is painted as two
/// neighbouring rows of grey rather than one row of hairline.
///
/// Rounding each seam to the nearest whole pixel first, and *then* offsetting
/// by the half-pixel a 1px stroke needs to sit inside one row of pixels rather
/// than straddle two, gives both halves the identical crisp line.
///
/// [moves] are the stretches a layer drag has slid, as (top, bottom, shift)
/// ([LayerDragState.seamMoves]). A seam is the foot of the row above it, so
/// it goes wherever that row has gone. [lifted] is the card in hand, which
/// the seams stand clear of wherever they are.
List<double> rowSeamOffsets({
  required List<double> stops,
  required double height,
  double phase = 0,
  double origin = 0,
  List<(double, double, double)> moves = const [],
  (double, double)? lifted,
}) {
  final ys = <double>[];
  for (final base in stops) {
    var y = base;
    for (final m in moves) {
      if (base > m.$1 + 0.5 && base < m.$2 + 0.5) {
        y += m.$3;
        break;
      }
    }
    if (lifted != null && y > lifted.$1 + 0.5 && y < lifted.$2 - 0.5) continue;
    y += phase;
    if (y < 0) continue;
    if (y > height) {
      if (moves.isEmpty) break;
      continue;
    }
    // Rounded **where the seam will be seen**, not where it is drawn.
    // [origin] is the painter's own top edge in the panel's pixels — the
    // negated scroll offset for a painter riding the scrolled content, zero
    // for one pinned to the panel. Both halves of the Timeline then put a
    // seam on the same physical pixel for any offset: the lane side used to
    // round in content space, so a fractional scroll offset — which is what
    // clamping to a fractional maxScrollExtent after a panel-height drag
    // leaves behind — slid its lines up to half a pixel off the outline's
    // (owner, 2026-08-31: "the divider lines ... not match up").
    ys.add((y + origin).roundToDouble() - origin - 0.5);
  }
  return ys;
}

/// The lane area's row seams: one hairline per row, the full width of the
/// area.
///
/// Drawn as one overlay rather than given to each row as a border because a
/// decorated box absorbs pointers — a border per row would quietly eat the
/// keyframe marquee under it — and because the bars fill their whole row, so
/// the seam has to land on top of them to be seen at all.
class RowDividerPainter extends CustomPainter {
  final List<double> stops;
  final Color colour;

  /// How far the first seam sits above the top edge — the outline's overlay
  /// is pinned to the panel rather than to the scrolled rows, so it carries
  /// the scroll offset here instead.
  final double phase;

  /// Where this painter's top edge sits in the panel's own pixels
  /// ([rowSeamOffsets]'s rounding anchor): the negated scroll offset for the
  /// lane side's content-riding overlay, zero for the outline's pinned one.
  final double origin;

  /// The stretches a layer drag has slid and the card it has in hand
  /// ([rowSeamOffsets]), so the seams travel with the rows that step aside.
  final List<(double, double, double)> moves;
  final (double, double)? lifted;

  const RowDividerPainter({
    required this.stops,
    required this.colour,
    this.phase = 0,
    this.origin = 0,
    this.moves = const [],
    this.lifted,
  });

  @override
  void paint(Canvas canvas, Size size) {
    if (stops.isEmpty || colour.a == 0) return;
    final paint = Paint()
      ..color = colour
      ..strokeWidth = 1;
    for (final y in rowSeamOffsets(
        stops: stops,
        height: size.height,
        phase: phase,
        origin: origin,
        moves: moves,
        lifted: lifted)) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), paint);
    }
  }

  @override
  bool shouldRepaint(RowDividerPainter old) =>
      old.colour != colour ||
      old.phase != phase ||
      old.origin != origin ||
      old.lifted != lifted ||
      !listEquals(old.stops, stops) ||
      !listEquals(old.moves, moves);

  /// Never absorbs a pointer: a background painter's default would eat the
  /// gestures on the rows below it.
  @override
  bool? hitTest(Offset position) => false;
}

const double keyMenuWidth = 218;

List<Widget> dynamicEaseMenuRows({
  required String keyPrefix,
  required VoidCallback close,
  required ValueChanged<BridgeDynamicSide> onPick,
  bool? ticked,
  (BridgeDynamicKind?, BridgeEaseDirection?) current = (null, null),
}) =>
    [
      for (final (kind, label) in [
        (BridgeDynamicKind.bounce, l10n.easingBounceMenu),
        (BridgeDynamicKind.elastic, l10n.easingElasticMenu),
        (BridgeDynamicKind.back, l10n.easingBackMenu),
      ])
        SubmenuRow(
          key: ValueKey<String>('$keyPrefix-dynamic-${kind.name}'),
          selected: current.$1 == kind,
          closeParent: close,
          submenu: (dismiss) => FloatSurface(
            width: 140,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final direction in BridgeEaseDirection.values)
                  MenuRow(
                    key: ValueKey<String>(
                        '$keyPrefix-dynamic-${kind.name}-${direction.name}'),
                    selected: current == (kind, direction),
                    onPressed: () {
                      dismiss();
                      onPick(defaultDynamicSide(kind, direction));
                    },
                    child: Text(dynamicShapeName(kind, direction)),
                  ),
              ],
            ),
          ),
          child: MenuLabel(label, ticked: ticked),
        ),
    ];

Widget menuPicker<T>({
  required Key key,
  required String label,
  required List<Widget> Function(void Function(T?) close) rows,
  required ValueChanged<T> onPicked,
}) =>
    Builder(key: key, builder: (context) {
      final t = ThemeScope.of(context).theme;
      return dropdownButton(
        t: t,
        dense: false,
        face: dropdownFace(t, label),
        onPressed: () async {
          final box = context.findRenderObject();
          if (box is! RenderBox) return;
          final picked = await showMenuAt<T>(
            context: context,
            position: box.localToGlobal(Offset(0, box.size.height + 2)),
            rows: rows,
          );
          if (picked != null) onPicked(picked);
        },
      );
    });

/// The rows of a key's right-click menu, on every surface that draws keys, so
/// one key reads the same wherever it is clicked. How it eases first, then what
/// shapes it, then the clipboard, with Delete last. A surface hands in what it
/// can do, and a row it has no callback for stays out. The rest grey out while
/// they have nothing to act on: [many] is whether several keys are picked.
List<Widget> keyMenuRows({
  required VoidCallback close,
  required ValueChanged<BridgeSideInterp> onInterp,
  required ValueChanged<BridgeSideInterp> onInterpOut,
  required VoidCallback onEaseIn,
  required VoidCallback onEaseOut,
  required ValueChanged<TangentMode> onTangents,
  VoidCallback? onValue,
  VoidCallback? onEase,
  required VoidCallback onSpeed,
  required bool canSpeed,
  required VoidCallback onJoinHandles,
  required bool canJoinHandles,
  VoidCallback? onReverse,
  VoidCallback? onFlip,
  VoidCallback? onCopy,
  VoidCallback? onPaste,
  required VoidCallback onCopyEase,
  required VoidCallback onPasteEase,
  List<Widget> Function(VoidCallback close)? onSelect,
  required VoidCallback onDelete,
  required bool many,
  String keyPrefix = 'key-menu',
}) {
  Widget row(String name, String label, VoidCallback? run, {String? action}) =>
      MenuRow(
        key: ValueKey<String>('$keyPrefix-$name'),
        enabled: run != null,
        onPressed: () {
          close();
          run?.call();
        },
        child: MenuLabel(label, action: action, enabled: run != null),
      );
  return [
    row('linear', l10n.easeLinear,
        () => onInterp(const BridgeSideInterp.linear())),
    row('ease', l10n.easeEasy, () => onInterp(easyEase), action: 'graph.ease'),
    row('ease-in', l10n.keyEasyEaseIn, onEaseIn, action: 'graph.ease.in'),
    row('ease-out', l10n.keyEasyEaseOut, onEaseOut, action: 'graph.ease.out'),
    row('hold', l10n.easeHold, () => onInterp(const BridgeSideInterp.hold()),
        action: 'keyframe.hold.toggle'),
    ...dynamicEaseMenuRows(
        keyPrefix: keyPrefix,
        close: close,
        onPick: (side) => onInterpOut(BridgeSideInterp.dynamic_(side))),
    SubmenuRow(
      key: ValueKey<String>('$keyPrefix-tangents'),
      closeParent: close,
      submenu: (dismiss) => FloatSurface(
        width: 120,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (mode, name) in [
              (TangentMode.auto, l10n.graphTangentAuto),
              (TangentMode.clamp, l10n.graphTangentClamp),
              (TangentMode.free, l10n.graphTangentFree),
            ])
              MenuRow(
                key: ValueKey<String>('$keyPrefix-tangent-${mode.name}'),
                onPressed: () {
                  dismiss();
                  onTangents(mode);
                },
                child: Text(name),
              ),
          ],
        ),
      ),
      child: Text(l10n.keyMenuTangents),
    ),
    const MenuDivider(),
    if (onValue != null) row('value', l10n.keyMenuEditValue, onValue),
    if (onEase != null) row('shape', l10n.keyMenuEase, onEase),
    row('speed', l10n.menuKeyframeSpeed, canSpeed ? onSpeed : null,
        action: 'keyframe.speed'),
    row('join', l10n.keyMenuJoinHandles, canJoinHandles ? onJoinHandles : null),
    if (onReverse != null)
      row('reverse', l10n.easingReverse, many ? onReverse : null,
          action: 'graph.reverse'),
    if (onFlip != null)
      row('flip', l10n.graphFlipValues, onFlip, action: 'graph.flip'),
    const MenuDivider(),
    if (onCopy != null) row('copy', l10n.menuCopy, onCopy, action: 'edit.copy'),
    if (onPaste != null)
      row('paste', l10n.menuPaste, graphKeyClipboard.isEmpty ? null : onPaste,
          action: 'edit.paste'),
    row('copy-ease', l10n.keyMenuCopyEase, onCopyEase),
    row('paste-ease', l10n.keyMenuPasteEase,
        easeClipboard.isEmpty ? null : onPasteEase),
    const MenuDivider(),
    if (onSelect != null) ...[
      SubmenuRow(
        key: ValueKey<String>('$keyPrefix-select'),
        closeParent: close,
        submenu: (dismiss) => FloatSurface(
          width: 190,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: onSelect(dismiss),
          ),
        ),
        child: Text(l10n.keyMenuSelect),
      ),
      const MenuDivider(),
    ],
    row('delete', many ? l10n.deleteKeys : l10n.deleteKey, onDelete,
        action: 'edit.delete.selection'),
  ];
}

/// [keyMenuRows] for a surface that holds its keys as curves: every shaping row
/// runs on the [channels] the [picked] keys sit on. Both are asked again at the
/// moment a row runs, because a channel is a snapshot. [count] is the keys as
/// the surface counts them, where a lane's one mark can be several curves' keys.
List<Widget> channelKeyMenuRows(
  BuildContext context, {
  required VoidCallback close,
  required List<GraphChannel> Function() channels,
  required Set<String> Function(List<GraphChannel>) picked,
  required int count,
  required ProjectReference? project,
  required double fps,
  required int fpsNum,
  required int fpsDen,
  required Offset at,
  required String clicked,
  VoidCallback? onEase,
  VoidCallback? onSpeed,
  VoidCallback? onCopy,
  VoidCallback? onPaste,
  VoidCallback? onFlip,
  double? reverseAbout,
  List<Widget> Function(VoidCallback close)? onSelect,
  required VoidCallback onDelete,
  String keyPrefix = 'key-menu',
}) {
  void edit(
      void Function(List<GraphChannel> channels, Set<String> keys) write) {
    final now = channels();
    write(now, picked(now));
  }

  void interp(BridgeSideInterp side, {bool inSide = true, bool outSide = true}) =>
      edit((c, keys) => applyInterpToSelection(
          channels: c,
          selectedKeys: keys,
          side: side,
          inSide: inSide,
          outSide: outSide));

  final now = channels();
  final keys = picked(now);
  final values =
      pickedValues(channels: now, selectedKeys: keys, path: clicked);
  return keyMenuRows(
    close: close,
    keyPrefix: keyPrefix,
    many: count > 1,
    onInterp: interp,
    onInterpOut: (side) => interp(side, inSide: false),
    onEaseIn: () => interp(easyEase, outSide: false),
    onEaseOut: () => interp(easyEase, inSide: false),
    onTangents: (mode) => edit((c, keys) => applyTangentModeToSelection(
        channels: c, selectedKeys: keys, mode: mode)),
    onValue: values.isEmpty
        ? null
        : () => showKeyValuesPopover(
              context: context,
              position: at,
              rows: [
                for (final (:channel, :value) in values)
                  (
                    label: channel.label.split(' · ').last,
                    value: value,
                    unit: graphChannelUnit(channel),
                  ),
              ],
              onApply: (i, value) => edit((c, keys) => asOneUndoStep(
                  project,
                  () => applyValueToSelection(
                      channels: c,
                      selectedKeys: keys,
                      role: channelRole(values[i].channel),
                      value: value))),
            ),
    onEase: onEase,
    onSpeed: onSpeed ??
        () async {
          final first = firstPickedEase(channels: now, selectedKeys: keys);
          if (first == null) return;
          final asked = await showKeyframeSpeedFrb(
              context: context, ease: first.ease, unit: first.unit);
          if (asked == null || asked.isEmpty) return;
          edit((c, keys) => applyKeyEaseToSelection(
              channels: c, selectedKeys: keys, ease: asked));
        },
    canSpeed: firstPickedEase(channels: now, selectedKeys: keys) != null,
    onJoinHandles: () => edit((c, keys) =>
        joinHandlesOnSelection(channels: c, selectedKeys: keys)),
    canJoinHandles: anyHandlesSplit(channels: now, selectedKeys: keys),
    onReverse: () => edit((c, keys) => asOneUndoStep(
        project,
        () => reverseSelection(
            channels: c,
            selectedKeys: keys,
            fps: fps,
            fpsNum: fpsNum,
            fpsDen: fpsDen,
            about: reverseAbout))),
    onFlip: onFlip,
    onCopy: onCopy,
    onPaste: onPaste,
    onCopyEase: () {
      final c = channels();
      copySelectedEase(channels: c, selectedKeys: picked(c));
    },
    onPasteEase: () {
      final c = channels();
      pasteEaseOnSelection(
          project: project, channels: c, selectedKeys: picked(c));
    },
    onSelect: onSelect,
    onDelete: onDelete,
  );
}
