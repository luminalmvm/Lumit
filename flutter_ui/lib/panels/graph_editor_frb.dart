// The graph editor: the selected properties' animation as curves you shape,
// After Effects style (docs/07 §5).
//
// One full-height pane over the Timeline's own time axis — same ruler, same
// zoom, same horizontal scroll — with every selected property drawn as its own
// coloured curve (a two-axis property like Position contributes one curve per
// axis). Keyframes draw with interpolation-coded glyphs; selected keys show
// their bezier tangent handles, draggable per side, with `Alt` breaking and
// re-joining the two sides. The **value** lens plots value against time; the
// **speed** lens plots dv/dt, where a key is one point with an influence handle
// each side, or an in half and an out half where its two sides are apart. The
// **acceleration** lens plots how fast that speed changes, with the same points;
// their height is set through the influence.
//
// **Zero bridge calls to draw**: the curves are evaluated by the Dart
// port of the engine's own cubic (graph_maths.dart, pinned together by
// docs/impl/keyframe-eval.md), and every scalar rides in on the comp read
// model. The bridge is only crossed when a gesture commits — one write per
// channel, batched per layer, so a drag stays one undo step per property.

import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/state/property_changes.dart';
import 'package:lumit_flutter/state/staged_edit.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/os_keys.dart';
import '../state/keymap.dart';
import '../state/group_clock.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import '../widgets/marquee.dart';
import '../widgets/share_marks.dart';
import '../widgets/swipe_zoom.dart';
import 'graph_maths.dart';
import '../state/comp_time.dart' show holdSample;
import 'key_block.dart';
import 'key_warp.dart';
import 'layer_fold_frb.dart';
import 'transform_rows_frb.dart' show placementDefault;
import 'timeline_extras_frb.dart';
import 'stagger.dart' show KeyHoldScope, staggerKeysHeld;
import 'timeline_key_lane_frb.dart'
    show channelKeyMenuRows, dynamicEaseMenuRows, keyMenuWidth;
import 'timeline_snap.dart';
import 'viewer_snap.dart' show snapViewerDrag;
import 'viewer_tool_cursor.dart' show paintAnchorMark;
import 'graph_channels.dart';
import 'graph_samples.dart';
import 'graph_clipboard.dart';
import 'graph_edits.dart';
import 'graph_key_fields.dart';
import 'graph_lens_guides.dart';
import 'graph_painters.dart';
import 'effect_param_row_frb.dart' show defaultEffectValue;
import 'graph_curve_list.dart';
import 'key_ease_fields.dart';
import 'retime_commands.dart'
    show askToRamp, canFreezeAt, freezeAtPlayhead, resetKeys, retimeTargets;
import '../shell/keyframe_dialogs_frb.dart' show showKeyframeSpeedFrb;

export 'graph_channels.dart';
export 'graph_clipboard.dart';
export 'graph_edits.dart';
export 'graph_key_fields.dart';
export 'graph_painters.dart';

part 'graph_box.dart';
part 'graph_menus.dart';

/// How wide a keyframe's grab target is, and a tangent handle's. Both are
/// bigger than the glyph they carry: these are small marks that must be
/// caught first time, and a miss on a handle is worse than a miss on empty
/// pane — it drops the key's selection and takes the handles away with it.
const double _keyGrab = 16;
const double _handleGrab = 18;

/// How wide a key's glyph is drawn, and how wide a **selected** one is: one
/// size step larger, the drawing's 7 in a 6 world (§6.2). The target around it
/// does not change with the selection — a mark that grew its own catch would
/// move the pointer's meaning under a still hand.
const double _keyGlyph = 10;
const double _selectedKeyGlyph = 12;
const double _halfGrows = 1.3;

const double _listClearance = 32;

class GraphEditorFrb extends StatefulWidget {
  final CompositionReference comp;
  final List<GraphChannel> channels;
  final TimelineAxis axis;

  /// The Timeline's horizontal scroll controller, so the value axis can be
  /// pinned to the viewport rather than to the start of time. Optional: a test
  /// that builds the pane alone has no scroll view around it.
  final ScrollController? hScroll;
  final int frames;
  final double fps;
  final int fpsNum;
  final int fpsDen;
  final bool magnet;

  /// The Timeline's shared snap targets (docs/07 §4.5). A key drag on this
  /// pane reaches for the same landmarks a lane key's does. Empty leaves it
  /// snapping to whole frames alone, which is what a pane built on its own in
  /// a test wants.
  final List<SnapTarget> snapTargets;

  final GraphLens lens;

  /// The playhead. Set, the acceleration graph reads each curve's number at
  /// it in the corner. Null leaves the corner empty, as a pane built alone in
  /// a test.
  final ValueListenable<int>? playhead;

  /// Auto-fit: the vertical range follows the curves (docs/07 §5.3). Off, the
  /// range is the user's — the wheel pans it and the value-zoom wheel zooms it.
  final bool autoFit;

  final VoidCallback? onAutoFitOff;

  /// Whether the Pen tool is armed on the toolbar (docs/07 §1.7).
  ///
  /// With it in hand a single click on the curve plants a key — the same thing
  /// the Pen does to a path, done to a curve. A click on a key only selects it
  /// (`Alt`-click lifts it), so the Pen left armed for the Viewer never
  /// deletes a key by accident. Everything it offers
  /// is reachable without it (double-click, `Ctrl`-click, `Alt`-click), so
  /// nobody has to hold a tool to edit a curve.
  final bool penArmed;

  /// The strip's Break handles toggle. On, a handle drag moves its own side
  /// and leaves the other where it was, with no modifier held.
  final bool breakHandles;

  /// Settings ▸ Timeline ▸ Editing ▸ *Retime opens to speed*.
  ///
  /// On, a **Retime** channel's speed view becomes the Vegas envelope: one
  /// point per key whose height is the playback speed in per cent,
  /// straight lines between them, and the frames after a dragged point
  /// re-integrated. Off — and for every channel that is not a Retime, in
  /// either mode — the speed view is the ordinary two-sided derivative graph
  /// with its in and out dots. Nothing about the value view changes either way.
  final bool vegas;

  /// The selected keys, as `channelId#index` — owned by the Timeline panel so
  /// the bottom bar and the shortcuts act on the same set.
  final Set<String> selectedKeys;

  /// The keys the other people in a shared project have selected, as
  /// `channelId#index`, with the colour of each person who holds it. Each
  /// is drawn with a ring in that colour, one outside the other when it is
  /// several people. Empty outside a shared project.
  final Map<String, List<int>> otherKeys;

  /// The picked property paths, when the graph also shows curves that are
  /// not picked. Those draw dashed, and a click on one calls [onPick] with
  /// its path. Null draws every curve solid.
  final Set<String>? picked;
  final ValueChanged<String>? onPick;
  final VoidCallback onSelectionChanged;

  /// `Ctrl`/`Shift` wheels go to the panel: time zoom about the pointer and
  /// horizontal scroll are the Timeline's own, shared with the lane view.
  final void Function(PointerScrollEvent event, double contentX) onWheelTime;
  final ValueChanged<double> onSwipeStart;
  final ValueChanged<double> onSwipeZoom;

  /// A middle-button drag across time, as in Blender: [onPanTime] scrolls the
  /// Timeline by that many pixels, and [onZoomTime] (`Ctrl` held) zooms it by
  /// a factor about the content x where the drag began — given on the first
  /// call of a drag, null after — until [onZoomTimeEnd].
  final ValueChanged<double>? onPanTime;
  final void Function(double factor, double? anchorX)? onZoomTime;
  final VoidCallback? onZoomTimeEnd;

  /// What the pane's menus reach for that the Timeline holds: the lens and whose
  /// curves are drawn, the framing, the magnet, the key clipboard and the Ease
  /// popover. Null leaves the row disabled, as in a test that builds it alone.
  final GraphScope scope;
  final ValueChanged<GraphLens>? onLens;
  final ValueChanged<GraphScope>? onScope;
  final VoidCallback? onToggleAutoFit;
  final VoidCallback? onToggleMagnet;
  final VoidCallback? onToggleBreakHandles;
  final VoidCallback? onFrame;
  final VoidCallback? onFrameAll;
  final VoidCallback? onCopyKeys;
  final VoidCallback? onPasteKeys;
  final ValueChanged<Offset>? onOpenEase;

  const GraphEditorFrb({
    super.key,
    required this.comp,
    required this.channels,
    required this.axis,
    this.hScroll,
    required this.frames,
    required this.fps,
    required this.fpsNum,
    required this.fpsDen,
    required this.magnet,
    this.snapTargets = const [],
    required this.lens,
    this.playhead,
    required this.autoFit,
    this.onAutoFitOff,
    this.vegas = false,
    this.penArmed = false,
    this.breakHandles = false,
    required this.selectedKeys,
    this.otherKeys = const {},
    this.picked,
    this.onPick,
    required this.onSelectionChanged,
    required this.onWheelTime,
    required this.onSwipeStart,
    required this.onSwipeZoom,
    this.onPanTime,
    this.onZoomTime,
    this.onZoomTimeEnd,
    this.scope = GraphScope.selected,
    this.onLens,
    this.onScope,
    this.onToggleAutoFit,
    this.onToggleMagnet,
    this.onToggleBreakHandles,
    this.onFrame,
    this.onFrameAll,
    this.onCopyKeys,
    this.onPasteKeys,
    this.onOpenEase,
  });

  @override
  State<GraphEditorFrb> createState() => GraphEditorFrbState();
}

/// A middle-button drag on the pane: a pan, or with `Ctrl` a zoom.
class _MiddleDrag {
  final bool zoom;

  final Offset start;

  bool anchorSent = false;

  /// Whether the values have started to follow, and the travel up or down
  /// until they do.
  bool values = false;
  double travel = 0;

  double anchorValue = 0;

  _MiddleDrag({required this.zoom, required this.start});
}

/// A key drag in flight. The gesture's travel is kept **raw**, and the
/// `Shift` constraint is applied where it is read rather than where it is
/// accumulated — so the axis can change as the pointer moves, and letting
/// `Shift` go mid-drag restores the full travel instead of losing whatever
/// was suppressed while it was held.
class _KeyDrag {
  final String grabbedId;

  double rawDx = 0;
  double rawDy = 0;

  _KeyDrag(this.grabbedId);
  final snap = PlayheadSnap();
  final movingFrames = <double>{};
  final occupied = <(List<double>, Set<int>)>[];

  bool collides(double travel) => occupied.any((row) =>
      row.$1.any((at) => row.$2.contains(((at + travel) * 1e6).round())));

  /// Which way a `Shift`-constrained drag is going: whichever axis the
  /// pointer has travelled further along **in pixels**.
  ///
  /// Pixels, not values: the two axes carry different units at different
  /// zooms — seconds against source-seconds, or per cent — so comparing the
  /// numbers themselves would make the constraint depend on how far the graph
  /// happens to be zoomed rather than on the gesture the hand made.
  bool get _horizontal => rawDx.abs() >= rawDy.abs();

  double get dxPx =>
      !HardwareKeyboard.instance.isShiftPressed || _horizontal ? rawDx : 0;
  double get dyPx =>
      !HardwareKeyboard.instance.isShiftPressed || !_horizontal ? rawDy : 0;
}

/// Where a gesture in flight puts a selected key: given the channel it is on
/// and the frame and value it rests at, the frame and value it should be
/// **drawn** at and, on release, written to.
///
/// One shape for every move on this pane, so that the preview and the commit
/// cannot drift apart: the shown keys are built from it ([_withMove]) and so
/// are the edits ([_editsFor]). A key drag adds the same delta to every key;
/// the transform box scales each key by its distance from an anchor; both are
/// the same function seen from different ends.
typedef _KeyMove = (double frame, double value) Function(
    GraphChannel channel, double frame, double value);

class _HandleDrag {
  final GraphChannel channel;
  final int index;
  final bool isOut;

  /// Whether the other side follows: joined by default, `Alt` at drag start
  /// flips it — held apart if they were together, re-joined if they were
  /// apart. False at once when the other side has no span to reach into.
  final bool mirrored;
  double speed;
  double influence;

  /// The partner side's provisional easing while the drag runs, so the curve
  /// and both handles move together rather than the other side jumping on
  /// release.
  double partnerSpeed;
  double partnerInfluence;

  BridgeKeyframe? turned;

  /// The influence the side had when the gesture began. The acceleration lens
  /// moves nothing else, so a side still at it has nothing to write.
  final double startInfluence;

  /// How long the partner handle was **on screen**, in pixels, when the drag
  /// began. A joined partner keeps that pixel length however the dragged side
  /// swings: a handle's *value* length is meaningless to the eye — what the
  /// user sees is its length in the panel, and it must not appear to grow
  /// when the pair rotates toward vertical.
  final double partnerLenPx;

  /// Speed lens only: this is a keyframe dot rather than an influence handle
  /// — it drags the key's time sideways and that side's speed vertically.
  final bool dotOnly;
  final bool holdsFrame;
  bool wasApart = false;

  /// The vertical range and pane height the gesture is running under — frozen
  /// with it, so the commit can record the handles' lengths against the same
  /// scale it drew them at.
  final (double, double) range;
  final double height;

  final Offset startPx;

  /// The same side of every other selected key. Each travels as far from its
  /// own start as this one has from its, so one drag shapes the whole
  /// selection by the same amount.
  final List<_HandleDrag> followers = [];

  Iterable<_HandleDrag> get all => [this, ...followers];

  double rawDx = 0;

  /// The pointer's vertical travel in pixels, and the speed the dot sat at
  /// when the gesture began. Together they let `Shift` hold the speed exactly
  /// where it started while the key moves in time.
  double rawDy = 0;
  double startSpeed;

  /// An envelope point's drag: the speed the pointer's travel asks for before
  /// the every-frame guide takes it, where the pointer last was, and whether
  /// `Ctrl` had the last move at a tenth of the pointer's rate.
  double asked = 0;
  double? lastY;
  bool fine = false;

  /// Which way a `Shift`-constrained dot drag is going: whichever axis the
  /// pointer has travelled further along in **pixels**, so the choice follows
  /// the gesture rather than the zoom (see [_KeyDrag]).
  bool get _horizontal => rawDx.abs() >= rawDy.abs();

  bool get _constrained => HardwareKeyboard.instance.isShiftPressed;

  double get dxPx =>
      _constrained && !_horizontal || holdsFrame && rawDx.abs() < 1.5 * _keyGrab
          ? 0
          : rawDx;

  double get shownSpeed => _constrained && _horizontal ? startSpeed : speed;

  _HandleDrag({
    required this.channel,
    required this.index,
    required this.isOut,
    required this.mirrored,
    required this.speed,
    required this.influence,
    required this.partnerSpeed,
    required this.partnerInfluence,
    required this.partnerLenPx,
    required this.range,
    required this.height,
    required this.startPx,
    this.dotOnly = false,
    this.holdsFrame = false,
  })  : startInfluence = influence,
        startSpeed = speed;
}

/// A `Shift` drag on the curve between two keys, as in After Effects: moving
/// sideways slides the steep middle of the ease along with the pointer. The
/// first key's out influence grows as the second key's in influence shrinks,
/// and both keep their speed.
class _CentreDrag {
  final GraphChannel channel;

  final int index;
  final double outSpeed, inSpeed, outFrom, inFrom;

  final double spanPx;
  double rawDx = 0;

  _CentreDrag({
    required this.channel,
    required this.index,
    required this.outSpeed,
    required this.inSpeed,
    required this.outFrom,
    required this.inFrom,
    required this.spanPx,
  });

  double get outInfluence =>
      (outFrom + rawDx / spanPx).clamp(minTangentReach, 1.0).toDouble();
  double get inInfluence =>
      (inFrom - rawDx / spanPx).clamp(minTangentReach, 1.0).toDouble();

  List<BridgeKeyframe> applied(List<BridgeKeyframe> keys) {
    BridgeSideInterp side(double speed, double influence) =>
        BridgeSideInterp.bezier(
            BridgeBezierSide(speed: speed, influence: influence));
    return [
      for (var i = 0; i < keys.length; i++)
        if (i == index || i == index + 1)
          BridgeKeyframe(
            time: keys[i].time,
            value: keys[i].value,
            interpIn:
                i == index ? keys[i].interpIn : side(inSpeed, inInfluence),
            interpOut:
                i == index ? side(outSpeed, outInfluence) : keys[i].interpOut,
          )
        else
          keys[i],
    ];
  }
}

class GraphEditorFrbState extends State<GraphEditorFrb> {
  _KeyDrag? _keyDrag;

  _CentreDrag? _centreDrag;

  _BoxDrag? _boxDrag;
  _BoxPivot? _pivot;
  Offset _pivotAt = Offset.zero;

  Set<String> _moveMates = const {};

  final GlobalKey _curveList = GlobalKey();
  final ValueNotifier<bool> _nearCurveList = ValueNotifier(false);

  /// `Escape` abandons the drag in flight and writes nothing (P3, §8's gap
  /// 19): the box scale, the key drag and the handle drag alike, on the one
  /// shared mechanism the lanes already use.
  final DragEscape _escape = DragEscape();

  /// When a key was last clicked, and which one — for spotting the
  /// double-click that opens the numeric fields (§6.2's numeric entry).
  ///
  /// Counted with [DoubleTap] rather than by registering `onDoubleTap` beside
  /// the key's own tap, for the reason the pane's own double-click is counted
  /// this way: a double-tap recogniser makes Flutter hold every *single* tap
  /// back until its timer expires, so selecting a key — the commonest thing
  /// anyone does here — would gain a visible delay.
  final _keyTap = DoubleTap();
  String? _keyTapId;

  final _preview = PropertyPreview();
  final _groupPreview = StagedEdit();
  late final _samples = GraphSamples(() {
    if (mounted) setState(() {});
  });

  @override
  void initState() {
    super.initState();
    _ui = Provider.of<LumitUiState>(context, listen: false);
    rowValueDrag.addListener(_rowDragChanged);
    hiddenCurves.addListener(_rowDragChanged);
    widget.hScroll?.addListener(_scrolled);
  }

  @override
  void didUpdateWidget(GraphEditorFrb oldWidget) {
    super.didUpdateWidget(oldWidget);
    _shownMemo = null;
    _probeRates();
    if (oldWidget.hScroll != widget.hScroll) {
      oldWidget.hScroll?.removeListener(_scrolled);
      widget.hScroll?.addListener(_scrolled);
    }
  }

  (double, double)? _keyWindow;

  bool get _needsLayout {
    if (!mounted) return false;
    final visible = _visibleSeconds;
    final held = _keyWindow;
    if (visible != null &&
        (held == null || visible.$1 < held.$1 || visible.$2 > held.$2)) {
      return true;
    }
    return _fitIsStale;
  }

  void _coverKeys(double width) {
    if (widget.hScroll == null) {
      _keyWindow = null;
      return;
    }
    final left = _viewportLeft;
    final span = _scrollLaidOut
        ? _viewportWidth(width)
        : math.min(MediaQuery.sizeOf(context).width, width);
    final pad = math.max(_keyGrab, span * .25);
    _keyWindow = (widget.axis.frameAtExact(left - pad)/widget.fps, widget.axis.frameAtExact(left + span + pad)/widget.fps);
  }

  Iterable<int> _keyIndices(GraphChannel channel) sync* {
    final keys = channel.keys;
    if (keys.isEmpty) return;
    final window = clockIn(channel.on) == null ? _keyWindow : null;
    final first =
        window == null ? 0 : math.max(0, keyIndexAt(keys, window.$1) - 1);
    final end = window == null
        ? keys.length
        : math.min(keys.length, keyIndexAt(keys, window.$2, after: true) + 1);
    for (var i = first; i < end; i++) {
      yield i;
    }
    if (first == 0 && end == keys.length) return;
    if (_keyDrag != null || _boxDrag != null) {
      final prefix = '${channel.id}#';
      for (final id in widget.selectedKeys) {
        if (!id.startsWith(prefix)) continue;
        final i = int.tryParse(id.substring(prefix.length));
        if (i != null && (i < first || i >= end) && i >= 0 && i < keys.length) {
          yield i;
        }
      }
    }
    final drag = _handleDrag;
    if (drag != null &&
        drag.channel.id == channel.id &&
        drag.index < keys.length &&
        (drag.index < first || drag.index >= end)) {
      yield drag.index;
    }
  }

  bool get _fitIsStale {
    if (!mounted || !widget.autoFit || _frozen != null) return false;
    final (lo, hi) = _fitRange();
    final (wasLo, wasHi) = _lastRange;
    final slack = 1e-9 * (1 + (wasHi - wasLo).abs());
    return (lo - wasLo).abs() > slack || (hi - wasHi).abs() > slack;
  }

  /// Auto-fit frames what is on screen, so a scroll that changes what that
  /// is reframes it. Scrolling moves the pane without rebuilding it.
  void _scrolled() {
    if (SchedulerBinding.instance.schedulerPhase ==
        SchedulerPhase.persistentCallbacks) {
      return _refitAfterFrame();
    }
    if (_needsLayout) setState(() {});
  }

  bool _refitQueued = false;

  /// Look again once the frame is laid out. A zoom moves the scroll position
  /// during layout, after this pane has framed itself on where it was, so a
  /// build can't see the view it is about to be shown in.
  void _refitAfterFrame() {
    if (_refitQueued || (!widget.autoFit && widget.hScroll == null)) return;
    _refitQueued = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _refitQueued = false;
      if (_needsLayout) setState(() {});
    });
  }

  void _rowDragChanged() {
    if (mounted) setState(() {});
  }

  /// The speed at which each Retime channel's footage shows every one of its
  /// frames once, by footage item, where the footage runs faster than the comp.
  /// A null entry is footage already asked about.
  final Map<String, double?> _everyFrame = {};
  (int?, double)? _ratesFor;

  void _probeRates() {
    final key = (
      Provider.of<LumitState?>(context, listen: false)?.itemsRevision,
      widget.fps
    );
    if (key != _ratesFor) {
      _ratesFor = key;
      _everyFrame.clear();
    }
    for (final channel in _channels) {
      if (!channel.retime || channel.groupRetime != null) continue;
      final source = channel.entry.info.source;
      if (source is! ItemReference_Footage) continue;
      final id = source.field0.internalid.toString();
      if (_everyFrame.containsKey(id)) continue;
      _everyFrame[id] = null;
      source.field0.mediaInfo().then((info) {
        if (!mounted || info == null || info.fpsNum <= 0 || info.fpsDen <= 0) {
          return;
        }
        final speed = everyFrameSpeed(widget.fps, info.fpsNum / info.fpsDen);
        if (speed != null) setState(() => _everyFrame[id] = speed);
      });
    }
  }

  /// Where [channel]'s every-frame guide stands, in per cent, or null when it
  /// draws none: not an envelope, or footage no faster than the comp.
  double? _guideOf(GraphChannel channel) =>
      (isEnvelope(channel) ? channel.clip?.everyFrameSpeed : null) ?? switch ((isEnvelope(channel) && channel.groupRetime == null, channel.entry.info.source)) {
        (true, ItemReference_Footage(:final field0)) =>
          _everyFrame[field0.internalid.toString()],
        _ => null,
      };

  // Every drag in the graph begins and ends with a `setState` here, so
  // this hears them all. The properties on show are in this person's hand
  // while one is under way, which the others in a shared project are told.
  // One that someone else is changing is not dragged.
  bool _publishedLive = false;
  late final LumitUiState _ui;

  @override
  void setState(VoidCallback fn) {
    _shownMemo = null;
    super.setState(fn);
    if (_publishedLive &&
        _keyDrag == null &&
        _boxDrag == null &&
        _handleDrag == null) {
      _publishedLive = false;
      Provider.of<LumitUiState>(context, listen: false).liveTransforms.value =
          const {};
    }
    final rows = _keyDrag == null && _boxDrag == null && _handleDrag == null
        ? const <String>[]
        : {
            for (final channel in _channels)
              if (!_dashed(channel)) channel.path
          }.toList();
    if (rows.isNotEmpty &&
        !rows.every(valuesInHand.value.contains) &&
        heldByOthers(rows)) {
      return _abandonDrag();
    }
    sayInHand(this, rows);
  }

  @override
  void dispose() {
    sayInHand(this, const []);
    rowValueDrag.removeListener(_rowDragChanged);
    hiddenCurves.removeListener(_rowDragChanged);
    _nearCurveList.dispose();
    widget.hScroll?.removeListener(_scrolled);
    _endPreview();
    _escape.dispose();
    _samples.clear();
    if (_publishedLive) {
      final live = _ui.liveTransforms;
      WidgetsBinding.instance
          .addPostFrameCallback((_) => live.value = const {});
    }
    super.dispose();
  }

  String? _litCurve;

  final _paneTap = DoubleTap();
  _HandleDrag? _handleDrag;

  /// The vertical range on screen while a gesture is in flight — held still
  /// so the curve being dragged does not re-frame itself under the pointer.
  (double, double)? _frozen;

  final Map<GraphLens, (double, double)> _manual = {};

  (double, double) _lastRange = (0, 1);
  Size _paneSize = Size.zero;

  /// How long each tangent handle was last drawn, in pixels, by channel, key
  /// time and side.
  ///
  /// **Why this is remembered rather than measured.** A handle's length on
  /// screen comes from its reach in *time*, and a tangent swung near vertical
  /// has almost none — its length there is carried almost entirely by its
  /// speed instead. Measuring the length back out of a stored ease is exact in
  /// theory and lossy in practice at that extreme, so a partner mirrored while
  /// near-vertical could come back a different length than it went in. Keeping
  /// the number means a handle is the length you last left it, and swinging
  /// the pair out to vertical and back returns it unchanged.
  ///
  /// Keyed by the keyframe's *time*, not its index, so it belongs to the key
  /// rather than to a position in a list; a key moved in time simply falls
  /// back to its measured length, which is right there anyway. The scales it
  /// was measured under ride along, because a pixel length means nothing after
  /// the view has zoomed or re-framed — a remembered number read under a
  /// different scale is quietly discarded rather than shrinking the handle.
  final Map<String, ({double lenPx, double xScale, double yScale})>
      _handleLenPx = {};

  String _handleLenKey(GraphChannel channel, BridgeKeyframe key, bool isOut) =>
      '${channel.id}#${key.time.num}/${key.time.den}-${isOut ? 'out' : 'in'}';

  /// Pixels per second, and pixels per unit of value, as the pane stands.
  (double, double) _scales((double, double) range, double height) {
    final span =
        (range.$2 - range.$1).abs() < 1e-12 ? 1.0 : range.$2 - range.$1;
    return (
      widget.axis.perFrame * (widget.fps <= 0 ? 1 : widget.fps),
      height / span,
    );
  }

  double _measuredLength(GraphChannel channel, int index, bool isOut,
      (double, double) range, double height) {
    final keys = channel.keys;
    final key = keys[index];
    final end = _sideEndpoint(keys, index, isOut);
    final at = _at(channel, key);
    final keyPx = Offset(
        widget.axis.xOf(at), _yOf(key.value, range, height));
    return (Offset(_xOfSeconds(channel, end.time, at),
                _yOf(end.value, range, height)) -
            keyPx)
        .distance;
  }

  /// A side's length on screen: the one remembered for it if it was taken
  /// under the scales in force now, else the one its stored ease draws it at.
  double _handleLength(GraphChannel channel, int index, bool isOut,
      (double, double) range, double height) {
    final held =
        _handleLenPx[_handleLenKey(channel, channel.keys[index], isOut)];
    final (xScale, yScale) = _scales(range, height);
    if (held != null &&
        (held.xScale - xScale).abs() < 1e-6 * (1 + xScale.abs()) &&
        (held.yScale - yScale).abs() < 1e-6 * (1 + yScale.abs())) {
      return held.lenPx;
    }
    return _measuredLength(channel, index, isOut, range, height);
  }

  void _rememberLength(GraphChannel channel, BridgeKeyframe key, bool isOut,
      double lenPx, (double, double) range, double height) {
    final (xScale, yScale) = _scales(range, height);
    _handleLenPx[_handleLenKey(channel, key, isOut)] =
        (lenPx: lenPx, xScale: xScale, yScale: yScale);
  }

  /// Re-frame the curves now (`F`, docs/07 §5.3): in manual mode the fitted
  /// range becomes the manual one; in auto mode the next build fits anyway.
  void fitNow() => setState(() => _manual.remove(widget.lens));

  GraphLensGuidesPainter _guidesPainter(
          LumitTheme t, (double, double) range, double paneWidth) =>
      GraphLensGuidesPainter(
        channels: widget.channels,
        shownKeys: [
          for (final c in widget.channels) _shownKeys(c, painting: true)
        ],
        envelope: [for (final c in widget.channels) isEnvelope(c)],
        lens: widget.lens,
        axis: widget.axis,
        fps: widget.fps,
        range: range,
        palette: t.curve,
        viewportLeft: _viewportLeft,
        viewportWidth: _viewportWidth(paneWidth),
      );

  /// The stretch of time a fit should show, in seconds: the selected keys, or
  /// every key when fewer than two moments are picked. Null when there is no
  /// stretch to show. With auto-fit off the values are framed on it here,
  /// since nothing else will.
  (double, double)? fitSelection({bool everything = false}) {
    final picked = <double>{}, all = <double>{};
    for (final c in _channels) {
      for (var i = 0; i < c.keys.length; i++) {
        final t = _at(c, c.keys[i]) / (widget.fps <= 0 ? 1 : widget.fps);
        all.add(t);
        if (widget.selectedKeys.contains('${c.id}#$i')) picked.add(t);
      }
    }
    final one = picked.length == 1 && !everything;
    final times = picked.isNotEmpty && !everything ? picked : all;
    if (times.length < 2 && !one) return null;
    var t0 = times.first, t1 = times.first;
    for (final t in times) {
      if (t < t0) t0 = t;
      if (t > t1) t1 = t;
    }
    if (one) {
      t0 -= 0.5;
      t1 += 0.5;
    }
    if (!widget.autoFit) {
      setState(() => _manual[widget.lens] = _fitRange((t0, t1)));
    }
    return (t0, t1);
  }

  void deleteSelectedKeys() => _deleteSelection();

  double? get pivotFrame => _pivotNow?.frame;

  /// Turns the selected keyframes upside down about the box's pivot, or its
  /// middle.
  void flipValues() {
    final box = _boxOf(_range(), _paneSize.height);
    if (box == null) return;
    final warp = KeyWarp(
      atValue: _pivotNow?.value ?? (box.low + box.high) / 2,
      value: -1,
    );
    _moveMates = rowMatesOf(widget.channels, widget.selectedKeys);
    _landWarp(_editsFor(_warpMove(warp), warp: warp));
  }

  void panBy(Offset delta) {
    final c = widget.hScroll;
    if (c != null && c.hasClients) {
      c.jumpTo((c.offset - delta.dx).clamp(0.0, c.position.maxScrollExtent));
    }
    if (widget.autoFit || _paneSize.height <= 0) return;
    final (lo, hi) = _manual[widget.lens] ??= _lastRange;
    final shift = delta.dy / _paneSize.height * (hi - lo);
    setState(() => _manual[widget.lens] = (lo + shift, hi + shift));
  }

  List<GraphChannel> get _channels {
    final hidden = hiddenCurves.value;
    if (hidden.isEmpty) return widget.channels;
    return [
      for (final c in widget.channels)
        if (!hidden.contains(c.id)) c,
    ];
  }

  bool get _anyHidden =>
      widget.channels.any((c) => hiddenCurves.value.contains(c.id));

  /// A typed or flattened handle is a new length, so the one remembered from
  /// its last drag no longer describes it.
  void _forgetHandleLengths(GraphChannel channel, int index) {
    final key = channel.keys[index];
    _handleLenPx
      ..remove(_handleLenKey(channel, key, true))
      ..remove(_handleLenKey(channel, key, false));
  }

  List<List<BridgeKeyframe>> get _channelKeys =>
      [for (final c in _channels) c.keys];

  /// The stretch of time actually on screen, in seconds — or null when the pane
  /// is not inside a scroll view (a test builds it alone) and everything is.
  (double, double)? get _visibleSeconds {
    final c = widget.hScroll;
    if (!_scrollLaidOut) return null;
    final width = c!.position.viewportDimension;
    if (width <= 0) return null;
    final fps = widget.fps <= 0 ? 1.0 : widget.fps;
    return (
      widget.axis.frameAtExact(c.offset) / fps,
      widget.axis.frameAtExact(c.offset + width) / fps
    );
  }

  /// Each channel's keys as the fit should see them: **only the ones on
  /// screen**, plus what the curve reads at each edge of the view.
  ///
  /// Auto-fit frames the curves, and "the curves" means the part of them you
  /// are looking at.
  ///
  /// The edge samples are what stop a span *between* two keys from framing on
  /// nothing: zoomed between them there is no key in view at all, and the
  /// value there is the whole of what the view shows.
  List<List<BridgeKeyframe>> _channelKeysWithin((double, double)? window) {
    if (window == null) return _channelKeys;
    final (t0, t1) = window;
    return [
      for (final channel in _channels)
        () {
          final keys = channel.keys;
          if (keys.isEmpty) return keys;
          final on = channel.on;
          if (clockIn(on) case final clock?) {
            final (from, to) = (t0 * widget.fps, t1 * widget.fps);
            final shown = [
              for (final k in keys)
                if (channel
                    .placesOf(k, widget.fps)
                    .any((p) => p.until >= from && p.frame <= to))
                  k,
            ];
            if (channel.followsRetime || channel.needsSamples) return shown;
            return [
              ...shown,
              for (final f in [
                from,
                to,
                for (final run in clock.runs)
                  if (run.from > from && run.from < to) run.from,
              ])
                BridgeKeyframe(
                  time: timeOfSubframe(f, widget.fpsNum, widget.fpsDen, on),
                  value: evaluateKeys(keys, channel.secondsAt(f, widget.fps)),
                  interpIn: const BridgeSideInterp.linear(),
                  interpOut: const BridgeSideInterp.linear(),
                ),
            ]..sort((a, b) =>
                rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
          }
          final first = keyIndexAt(keys, t0);
          final end = keyIndexAt(keys, t1, after: true);
          final shown = keys.sublist(first, end);
          if (channel.followsRetime || channel.needsSamples) return shown;
          BridgeKeyframe edge(double t) => BridgeKeyframe(
                time: timeOfSubframe(
                    t * widget.fps, widget.fpsNum, widget.fpsDen),
                value: evaluateKeys(keys, t),
                interpIn: const BridgeSideInterp.linear(),
                interpOut: const BridgeSideInterp.linear(),
              );
          return [
            if (shown.isEmpty || rationalSeconds(shown.first.time) > t0)
              edge(t0),
            ...shown,
            if (shown.isEmpty || rationalSeconds(shown.last.time) < t1)
              edge(t1),
          ];
        }(),
    ];
  }

  /// What the axis numbers are in, where every curve agrees and the unit is
  /// short enough to sit in the gutter beside them. Distances go without.
  String get _axisUnit {
    if (_channels.isEmpty || widget.lens == GraphLens.acceleration) return '';
    if (_channels.every(isEnvelope)) return l10n.unitSymbolPercent;
    if (widget.lens != GraphLens.value) return '';
    final unit = graphChannelUnit(_channels.first);
    if (unit == null || unit == l10n.unitSymbolPx) return '';
    return _channels.every((c) => graphChannelUnit(c) == unit) ? unit : '';
  }

  /// Which reading [channel] draws in. Everything follows the view's lens
  /// except a mask's **shape**, which has no value to plot and so
  /// draws its rate of change in the value lens.
  GraphLens lensOf(GraphChannel channel) =>
      channel.isPath && widget.lens == GraphLens.value
          ? GraphLens.speed
          : widget.lens;

  bool isEnvelope(GraphChannel channel) =>
      widget.vegas && channel.retime && widget.lens == GraphLens.speed;

  bool get _anyEnvelope => _channels.any(isEnvelope);

  bool _dashed(GraphChannel channel) =>
      !(widget.picked?.contains(channel.path) ?? true);

  (double, double) _fitRange([(double, double)? window]) {
    window ??= _visibleSeconds;
    final keys = _channelKeysWithin(window);
    (double, double)? within(GraphChannel channel) => window == null
        ? null
        : ownSecondsOf(channel, window.$1, window.$2, widget.fps);
    Iterable<double> samples() => _channels.expand((channel) =>
        _samples.values(channel, lensOf(channel), within(channel)));
    (double, double)? own;
    for (final channel in _channels) {
      if (within(channel) case (final from, final to)) {
        own = own == null
            ? (from, to)
            : (math.min(own.$1, from), math.max(own.$2, to));
      }
    }
    // Only shapes on screen means only speeds on screen.
    final allPaths = _channels.isNotEmpty && _channels.every((c) => c.isPath);
    if (widget.lens == GraphLens.value && !allPaths) {
      return fitValueRange(
        keys,
        [
          for (final c in _channels)
            if (c.isStatic) c.staticValue,
          ...samples(),
        ],
      );
    }
    if (widget.lens == GraphLens.acceleration) {
      return fitAccelerationRange(_channelKeys, samples: samples(), window: own);
    }
    if (!_anyEnvelope) return fitSpeedRange(keys, samples: samples(), window: own);
    // An envelope brings its own floor and ceiling (100% down to −25%), which
    // the ordinary speed fit has no business inventing. Any other channel
    // selected alongside is framed as before and the two ranges are unioned —
    // the speed view has always put unlike units on one axis (px/s beside
    // %/s), so this is not a new compromise, just a wider one.
    final envelope = fitEnvelopeRange([
      for (final c in _channels)
        if (isEnvelope(c)) c.keys
    ]);
    final others = [
      for (final c in _channels)
        if (!isEnvelope(c)) c.keys
    ];
    if (others.isEmpty) return envelope;
    final rest = fitSpeedRange(others);
    return (
      envelope.$1 < rest.$1 ? envelope.$1 : rest.$1,
      envelope.$2 > rest.$2 ? envelope.$2 : rest.$2,
    );
  }

  /// Whether the Timeline's scroll view has measured itself yet. The graph can
  /// come up in the same frame as the view it sits in, as it does when the
  /// Speed graph command opens it, and then there is nothing to read until
  /// layout.
  bool get _scrollLaidOut {
    final c = widget.hScroll;
    return c != null &&
        c.hasClients &&
        c.position.hasPixels &&
        c.position.hasViewportDimension;
  }

  /// The Timeline's horizontal scroll offset, or zero before the view has been
  /// laid out (and in tests, which build the pane on its own).
  double get _viewportLeft => _scrollLaidOut ? widget.hScroll!.offset : 0;

  /// How wide that viewport is. Falls back to the pane's own width for a test
  /// that builds the pane with no scroll view around it — where the canvas
  /// *is* the viewport.
  double _viewportWidth(double paneWidth) =>
      _scrollLaidOut ? widget.hScroll!.position.viewportDimension : paneWidth;

  (double, double) _range() {
    final frozen = _frozen;
    if (frozen != null) return frozen;
    if (!widget.autoFit) {
      return _manual[widget.lens] ??= _fitRange();
    }
    return _fitRange();
  }

  double _yOf(double v, (double, double) range, double height) {
    final (lo, hi) = range;
    final span = (hi - lo).abs() < 1e-12 ? 1.0 : hi - lo;
    return height - (v - lo) / span * height;
  }

  double _valueAt(double y, (double, double) range, double height) {
    final (lo, hi) = range;
    final span = (hi - lo).abs() < 1e-12 ? 1.0 : hi - lo;
    return lo + (height - y) / (height <= 0 ? 1 : height) * span;
  }

  final _envelopes = Expando<(List<double>, List<double>)>();

  double _envelopeSpeed(List<BridgeKeyframe> keys, int index, bool isOut) {
    final (speeds, arrivals) =
        _envelopes[keys] ??= (envelopeSpeeds(keys), envelopeArrivals(keys));
    return (isOut ? speeds : arrivals)[index];
  }

  bool _apart(GraphChannel channel, int index) {
    final keys = channel.keys;
    if (index <= 0 || index + 1 >= keys.length) return false;
    final drag = _handleDrag;
    if (drag != null &&
        !drag.mirrored &&
        drag.dotOnly &&
        drag.index == index &&
        drag.channel.id == channel.id &&
        _hasOther(channel, index, drag.isOut)) {
      return true;
    }
    return !_together(channel, index);
  }

  bool _together(GraphChannel channel, int index) => isEnvelope(channel)
      ? _envelopeSpeed(channel.keys, index, true) ==
          _envelopeSpeed(channel.keys, index, false)
      : sidesLevel(channel.keys, index,
          acceleration: widget.lens == GraphLens.acceleration);

  /// A key's y in the current lens: its value, one side's speed, or — as an
  /// envelope point — its playback speed in per cent.
  double _keyY(
      GraphChannel channel, int index, (double, double) range, double height,
      {required bool isOut, List<BridgeKeyframe>? preview}) {
    // Through [_shownKeys], never the document's keys, in every lens: the
    // drag previews — a row drag's published value, a handle's provisional
    // sides — live in the shown list, and the diamond has to sit on the curve
    // that is actually being drawn.
    final shown = preview ?? _shownKeys(channel);
    if (index >= shown.length) return 0;
    if (lensOf(channel) == GraphLens.value) {
      return _yOf(shown[index].value, range, height);
    }
    if (isEnvelope(channel)) {
      return _yOf(_envelopeSpeed(shown, index, isOut), range, height);
    }
    if (widget.lens == GraphLens.acceleration) {
      return _yOf(
          sideAccelerationAtKey(shown, index, isOut: isOut), range, height);
    }
    return _yOf(sideSpeedAtKey(shown, index, isOut: isOut), range, height);
  }

  void _wheel(PointerScrollEvent event) {
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    final zoomValues = keymap.wheelHeld(BridgeWheelAction.zoomValues);
    if (keymap.wheelHeld(BridgeWheelAction.zoomTime) ||
        keymap.wheelHeld(BridgeWheelAction.scrollSideways)) {
      widget.onWheelTime(event, event.localPosition.dx);
      if (!zoomValues) return;
    }
    if (zoomValues) {
      _zoomValues(
          event.localPosition.dy, wheelDelta(event) < 0 ? 1 / 1.2 : 1.2);
      return;
    }
    if (_paneSize.height <= 0 || widget.autoFit) return;
    final (lo, hi) = _manual[widget.lens] ??= _lastRange;
    final span = hi - lo;
    // Wheel down moves the *content* up, as scrolling does everywhere: the
    // window onto the values travels the other way to the wheel.
    final pan = -event.scrollDelta.dy / _paneSize.height * span;
    setState(() => _manual[widget.lens] = _sane((lo + pan, hi + pan)));
  }

  void _zoomValues(double y, double factor) {
    if (_paneSize.height <= 0) return;
    // The vertical axis is the user's only once auto-fit is off, and zooming
    // the values is what turns it off.
    if (widget.autoFit) {
      _manual[widget.lens] = _lastRange;
      widget.onAutoFitOff?.call();
    }
    final range = _manual[widget.lens] ??= _lastRange;
    final (lo, hi) = range;
    // Zoom about the pointer: the value under the cursor stays put. The
    // anchor is clamped to the pane, because the pointer signal is reported
    // against a listener that is taller than the graph — an anchor from
    // outside it zooms about a value nowhere near the curve, which is how a
    // few ticks turned into a range of millions.
    final at = _valueAt(
        y.clamp(0.0, _paneSize.height), range, _paneSize.height);
    setState(() => _manual[widget.lens] =
        _sane((at - (at - lo) * factor, at + (hi - at) * factor)));
  }

  double? _swipeValuesAt;

  void _swipeStart(Offset at) {
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    if (keymap.swipeHeld(BridgeWheelAction.zoomTime)) {
      _swipeValuesAt = null;
      widget.onSwipeStart(at.dx);
    } else {
      _swipeValuesAt = at.dy;
    }
  }

  void _swipeZoom(double dy) {
    if (_swipeValuesAt case final y?) {
      _zoomValues(y, 1 / swipeZoomFactor(dy));
    } else {
      widget.onSwipeZoom(dy);
    }
  }

  _MiddleDrag? _middle;

  /// Blender's drag-zoom rate: each pixel takes 1% off either end of the view
  /// (`view2d_ops.cc`, `zoomfac` 0.01), so 2% of its width.
  static const double _zoomPerPixel = 0.02;

  void _middleDown(PointerDownEvent event) {
    if (event.buttons != kMiddleMouseButton) return;
    _middle = _MiddleDrag(
      zoom: ctrlHeld(),
      start: event.localPosition,
    );
  }

  /// A middle-button drag moves the view with the pointer, `Shift` held or
  /// not; with `Ctrl` it zooms instead, about where the drag began: right and
  /// up zoom in, left and down out, each axis by its own travel. The values
  /// follow once the pointer has gone a few pixels up or down, since moving
  /// them turns auto fit off and a sideways drag should not do that by a
  /// tremor.
  void _middleMove(PointerMoveEvent event) {
    final drag = _middle;
    if (!mounted ||
        drag == null ||
        event.buttons & kMiddleMouseButton == 0) {
      return;
    }
    final d = event.delta;
    if (d.dx != 0) {
      if (drag.zoom) {
        widget.onZoomTime?.call(math.exp(d.dx * _zoomPerPixel),
            drag.anchorSent ? null : drag.start.dx);
        drag.anchorSent = true;
      } else {
        widget.onPanTime?.call(-d.dx);
      }
    }
    final height = _paneSize.height;
    if (height <= 0 || d.dy == 0) return;
    // The first time the values move they take the whole travel, so none of
    // the drag is lost to the threshold.
    var dy = d.dy;
    if (!drag.values) {
      drag.travel += d.dy;
      dy = drag.travel;
      if (drag.travel.abs() < 4) return;
      drag.values = true;
      if (widget.autoFit) {
        _manual[widget.lens] = _lastRange;
        widget.onAutoFitOff?.call();
      }
      final range = _manual[widget.lens] ??= _lastRange;
      drag.anchorValue =
          _valueAt(drag.start.dy.clamp(0.0, height), range, height);
    }
    final (lo, hi) = _manual[widget.lens] ??= _lastRange;
    if (drag.zoom) {
      final at = drag.anchorValue;
      final factor = math.exp(dy * _zoomPerPixel);
      setState(() => _manual[widget.lens] =
          _sane((at - (at - lo) * factor, at + (hi - at) * factor)));
    } else {
      final by = dy / height * (hi - lo);
      setState(() => _manual[widget.lens] = _sane((lo + by, hi + by)));
    }
  }

  void _middleUp(PointerEvent event) {
    final drag = _middle;
    if (drag == null) return;
    _middle = null;
    if (drag.zoom && drag.anchorSent) widget.onZoomTimeEnd?.call();
  }

  /// A vertical range the pane can actually draw: finite, the right way up, and
  /// within a thousandfold of the range auto-fit would choose.
  ///
  /// **Why there has to be a floor and a ceiling.** Alt+wheel multiplies the
  /// span by 1.2 a tick, so half a second of scrolling is a range hundreds of
  /// times the curve and a few seconds is millions. Nothing refuses it, and
  /// nothing about the pane then looks broken — it looks *dead*: the curve is
  /// far outside the window, a pan of one wheel notch moves it by a fraction of
  /// a span nobody can see, and only another Alt+wheel — being multiplicative —
  /// can climb back.
  (double, double) _sane((double, double) range) {
    final fit = _fitRange();
    final reference = (fit.$2 - fit.$1).abs();
    final limit = reference.isFinite && reference > 1e-9 ? reference : 1.0;
    var (lo, hi) = range;
    if (!lo.isFinite || !hi.isFinite || hi <= lo) return fit;
    final span = (hi - lo).clamp(limit / 1000, limit * 1000);
    final middle = (lo + hi) / 2;
    return (middle - span / 2, middle + span / 2);
  }

  bool get _addToSelection =>
      HardwareKeyboard.instance.isShiftPressed ||
      ctrlHeld();

  void _selectKey(String id, {bool toggle = false}) {
    if (toggle && widget.selectedKeys.contains(id)) {
      widget.selectedKeys.remove(id);
    } else if (_addToSelection) {
      widget.selectedKeys.add(id);
    } else {
      widget.selectedKeys
        ..clear()
        ..add(id);
    }
    widget.onSelectionChanged();
  }

  Iterable<String> _keysIn(Rect rect, (double, double) range, double height) sync* {
    for (final channel in _channels) {
      final keys = channel.keys;
      final preview = _shownKeys(channel);
      final clocked = clockIn(channel.on) != null;
      final first = clocked ? 0 : keyIndexAt(keys, _secondsOfX(channel,rect.left));
      final end = clocked ? keys.length : keyIndexAt(keys, _secondsOfX(channel,rect.right), after:true);
      for (var i = first; i < end; i++) {
        final hit = channel.placesOf(keys[i], widget.fps).any((place) {
          final x = widget.axis.xOf(place.frame);
          return rect.contains(Offset(x, _keyY(channel, i, range, height, isOut: true, preview: preview))) ||
            widget.lens != GraphLens.value && rect.contains(Offset(x, _keyY(channel, i, range, height, isOut: false, preview: preview)));
        });
        if (hit) yield '${channel.id}#$i';
      }
    }
  }

  void _tapPane(Offset local, (double, double) range, double height) {
    final hit = widget.penArmed ? null : _curveAt(local, range, height, within: 6);
    if (ctrlHeld() && hit != null && _dashed(hit)) {
      widget.onPick?.call(hit.path);
      return;
    }
    if (ctrlHeld() || widget.penArmed) {
      _addKeyAt(local, range, height);
      return;
    }
    // The second click of a double-click plants a key on the curve.
    //
    // Counted with [DoubleTap] rather than an `onDoubleTap` beside the pane's
    // own gesture, because the pane reports taps through `onTapUp`, which
    // claims the gesture arena the moment the first tap lifts — a double-tap
    // recogniser next to it never gets to form, so the gesture simply never
    // fired. Timestamps do the same job with none of the arena's opinions.
    if (_paneTap.tap(at: local, slop: _keyGrab)) {
      _addKeyAt(local, range, height);
      return;
    }
    if (hit != null && _dashed(hit)) {
      widget.onPick?.call(hit.path);
      return;
    }
    if (widget.selectedKeys.isEmpty) return;
    widget.selectedKeys.clear();
    widget.onSelectionChanged();
  }

  /// The curve nearest the pointer vertically, within [within] pixels —
  /// measured in whichever reading is on screen, so the speed view picks by
  /// the speed curve the user is actually looking at.
  GraphChannel? _curveAt(Offset local, (double, double) range, double height,
      {double within = 12}) {
    GraphChannel? nearest;
    var best = within;
    for (final channel in _channels) {
      final keys = channel.keys;
      final seconds = _secondsOfX(channel, local.dx);
      // An envelope draws nothing past its own ends, so nothing is there to hit.
      if (isEnvelope(channel) &&
          keys.isNotEmpty &&
          (seconds < rationalSeconds(keys.first.time) ||
              seconds > rationalSeconds(keys.last.time))) {
        continue;
      }
      final read = _samples.curve(channel, keys, lensOf(channel),
          envelope: isEnvelope(channel));
      if (read == null) continue;
      final drawn = read(seconds);
      final d = (_yOf(drawn, range, height) - local.dy).abs();
      if (d < best) {
        best = d;
        nearest = channel;
      }
    }
    return nearest;
  }

  /// Plant a key on the curve under the pointer, without changing its shape.
  ///
  /// Works in **either lens**: the key's value is the curve's own value at
  /// that moment, so the picture does not move — adding a point is a place to
  /// grab, not an edit. In the Vegas envelope the new point also takes the
  /// speed the envelope already reads there, so the straight line it sits on
  /// stays straight.
  void _addKeyAt(Offset local, (double, double) range, double height) {
    final frame = widget.magnet
        ? widget.axis.frameAt(local.dx).toDouble()
        : widget.axis.frameAtExact(local.dx);
    final channel = _curveAt(local, range, height);
    if (channel != null) _plantAtFrame(channel, frame);
  }

  void _plantAtFrame(GraphChannel channel, double frame) {
    final keys = channel.keys;
    if (channel.keyedAt(frame, widget.fps)) return;
    final time =
        timeOfSubframe(frame, widget.fpsNum, widget.fpsDen, channel.on);

    // An envelope keeps its shape by construction: give the new point the
    // speed the line already has there and re-integrate through it.
    if (isEnvelope(channel) && keys.length >= 2) {
      commitChannelEdits({
        channel: BridgeScalar.keyframed(envelopeWithPoint(keys, time)),
      });
      return;
    }

    // On a curve the span is cut in two where the key goes, so the curve
    // keeps its course through the new key instead of being bent by it.
    final planted = plantKeyOnChannels(
        channels: [channel],
        row: widget.channels,
        frame: frame,
        fps: widget.fps,
        fpsNum: widget.fpsNum,
        fpsDen: widget.fpsDen,
        animateStatic: true);
    if (!planted) return;
    final seconds = channel.secondsAt(frame, widget.fps);
    final at = keys.where((k) => rationalSeconds(k.time) < seconds).length;
    widget.selectedKeys
      ..clear()
      ..add('${channel.id}#$at');
    widget.onSelectionChanged();
    widget.onPick?.call(channel.path);
  }

  /// Take one key off [channel], keeping every other key exactly as it is.
  ///
  /// The counterpart of [_addKeyAt]: `Alt`-click or double-click a key, or
  /// click one with the Pen armed. A channel's last key is refused rather than
  /// leaving a keyframed property with nothing in it.
  void _removeKey(GraphChannel channel, int index) {
    final keys = channel.keys;
    if (index < 0 || index >= keys.length) return;
    if ((channel.rowKeys ?? keys).length <= 1) return;
    final row = {
      for (final c in widget.channels)
        if (c.path == channel.path) c.id,
    };
    widget.selectedKeys.removeWhere(
        (id) => row.contains(id.substring(0, id.lastIndexOf('#'))));
    deleteKeysFromChannels(
        channels: widget.channels,
        selectedKeys: {'${channel.id}#$index'},
        isEnvelope: isEnvelope);
    widget.onSelectionChanged();
  }

  void _startKeyDrag(String id) {
    if (!widget.selectedKeys.contains(id)) _selectKey(id);
    setState(() {
      _moveMates = rowMatesOf(widget.channels, widget.selectedKeys);
      final drag = _KeyDrag(id);
      drag.snap.begin(_grabbedFrame(drag));
      for (final channel in _channels) {
        final moving = <double>[];
        final fixed = <int>{};
        for (final (i, key) in channel.keys.indexed) {
          final shown = laneKeyFrames([key], widget.fps, channel.on);
          if (widget.selectedKeys.contains('${channel.id}#$i') || _moveMates.contains('${channel.id}#$i')) {
            moving.add(_at(channel, key));
            drag.movingFrames.addAll(shown);
          } else {
            fixed.addAll(shown.map((at) => (at * 1e6).round()));
          }
        }
        if (moving.isNotEmpty && fixed.isNotEmpty) {
          drag.occupied.add((moving, fixed));
        }
      }
      _keyDrag = drag;
      _frozen = _range();
    });
    _escape.begin(_abandonDrag);
  }

  /// Put the pane back where the gesture found it and write nothing — what
  /// `Escape` does to any drag in flight (P3).
  ///
  /// The provisional geometry *is* the drag object, so dropping it is the
  /// whole revert: the curve, the glyphs, the handles and the box all derive
  /// from [_shownKeys], which reads the document again the moment there is no
  /// move to fold in.
  void _abandonDrag() {
    _endPreview();
    if (!mounted) return;
    setState(() {
      _keyDrag = null;
      _boxDrag = null;
      _handleDrag = null;
      _centreDrag = null;
      _frozen = null;
    });
  }

  bool _claimCentre(Offset local, (double, double) range, double height) {
    if (!HardwareKeyboard.instance.isShiftPressed) return false;
    final channel = _curveAt(local, range, height, within: 6);
    if (channel == null ||
        channel.isStatic ||
        isEnvelope(channel) ||
        _dashed(channel)) {
      return false;
    }
    final keys = channel.keys;
    final at = _secondsOfX(channel, local.dx);
    final i = keys.lastIndexWhere((k) => rationalSeconds(k.time) <= at);
    if (i < 0 || i + 1 >= keys.length) return false;
    if (keys[i].interpOut is BridgeSideInterp_Hold ||
        keys[i].interpOut is BridgeSideInterp_Dynamic) {
      return false;
    }
    final near = widget.axis.frameAtExact(local.dx);
    final spanPx =
        _xOfSeconds(channel, rationalSeconds(keys[i + 1].time), near) -
            _xOfSeconds(channel, rationalSeconds(keys[i].time), near);
    if (spanPx < 1) return false;
    widget.selectedKeys
      ..clear()
      ..add('${channel.id}#$i')
      ..add('${channel.id}#${i + 1}');
    widget.onSelectionChanged();
    setState(() {
      _centreDrag = _CentreDrag(
        channel: channel,
        index: i,
        outSpeed: sideSpeedAtKey(keys, i, isOut: true),
        inSpeed: sideSpeedAtKey(keys, i + 1, isOut: false),
        outFrom: sideInfluence(keys[i].interpOut),
        inFrom: sideInfluence(keys[i + 1].interpIn),
        spanPx: spanPx,
      );
      _frozen = _range();
    });
    _escape.begin(_abandonDrag);
    return true;
  }

  void _moveCentre(Offset delta) {
    final drag = _centreDrag;
    if (drag == null || !_escape.running) return;
    setState(() => drag.rawDx += delta.dx);
    _previewDrag({
      drag.channel: BridgeScalar.keyframed(drag.applied(drag.channel.keys))
    });
  }

  void _commitCentreDrag() {
    final drag = _centreDrag;
    final commit = _escape.end();
    setState(() {
      _centreDrag = null;
      _frozen = null;
    });
    _endPreview();
    if (!commit || drag == null || drag.rawDx == 0) return;
    final keys = drag.channel.keys;
    _handleLenPx
      ..remove(_handleLenKey(drag.channel, keys[drag.index], true))
      ..remove(_handleLenKey(drag.channel, keys[drag.index + 1], false));
    commitChannelEdits(
        {drag.channel: BridgeScalar.keyframed(drag.applied(keys))});
  }

  void _commitKeyDrag((double, double) range, double height) {
    final drag = _keyDrag;
    final commit = _escape.end();
    setState(() {
      _keyDrag = null;
      _frozen = null;
    });
    // The commit is the last word on this gesture: a preview tick still held
    // would put the provisional picture back on top of it.
    _endPreview();
    if (!commit || drag == null || (drag.dxPx == 0 && drag.dyPx == 0)) return;
    final (edits, newSelection) = _keyDragEdits(drag, range, height);
    if (edits.isEmpty) return;
    commitChannelEdits(edits);
    widget.selectedKeys
      ..clear()
      ..addAll(newSelection);
    widget.onSelectionChanged();
  }

  void _keepPicked(GraphChannel channel, List<BridgeKeyframe> now,
      BridgeRational from, BridgeRational to) {
    final picked = [
      for (final (i, key) in channel.keys.indexed)
        if (widget.selectedKeys.remove('${channel.id}#$i'))
          key.time == from ? to : key.time,
    ];
    if (picked.isEmpty) return;
    widget.selectedKeys.addAll([
      for (final (i, key) in now.indexed)
        if (picked.contains(key.time)) '${channel.id}#$i',
    ]);
    widget.onSelectionChanged();
  }

  (Map<GraphChannel, BridgeScalar>, Set<String>) _keyDragEdits(
          _KeyDrag drag, (double, double) range, double height) =>
      _editsFor(_keyDragMove(drag, range, height));

  /// Where the **grabbed** key sits in the document, or null when the drag's
  /// id no longer names a key (a channel list rebuilt under it).
  double? _grabbedFrame(_KeyDrag drag) {
    final cut = drag.grabbedId.lastIndexOf('#');
    if (cut < 0) return null;
    final id = drag.grabbedId.substring(0, cut);
    final index = int.tryParse(drag.grabbedId.substring(cut + 1));
    if (index == null) return null;
    for (final channel in _channels) {
      if (channel.id != id) continue;
      if (index < 0 || index >= channel.keys.length) return null;
      return _at(channel, channel.keys[index]);
    }
    return null;
  }

  /// A key drag's sideways travel, taken to the nearest **time landmark**
  /// while the magnet is on (§4.5): markers (beat markers among them), the
  /// playhead, the work-area edges, layer ends and edit points — but **not
  /// other keyframes**, which are everywhere on this pane and would make every
  /// drag sticky against the very things it is rearranging.
  ///
  /// Decided from the grabbed key alone and then applied to the whole
  /// selection, so a run of keys keeps its shape rather than each key finding
  /// its own target. `Ctrl` suspends it, as everywhere else.
  ///
  /// Pure, so the preview, the commit and the capture indicator all read one
  /// answer — which is why it can be called from `build`.
  ({double frames, SnapTarget? caught}) _snappedKeyTravel(_KeyDrag drag) {
    final perFrame = widget.axis.perFrame;
    final raw = perFrame <= 0 ? 0.0 : drag.dxPx / perFrame;
    final base = _grabbedFrame(drag);
    if (base == null) return (frames: raw, caught: null);
    final caught = drag.snap.update(
      frame: base + raw,
      targets: widget.snapTargets,
      exclude: (s) => (s.kind == SnapKind.keyframe &&
          drag.movingFrames.contains(s.frame)) || drag.collides(s.frame - base),
      perFrame: perFrame,
      includePlayhead: true,
      wholeFrames: false,
      enabled: widget.magnet && !snapSuspended(controlPressed: ctrlHeld()),
    );
    if (drag.dxPx.abs() < 0.5) return (frames: 0, caught: null);
    if (caught == null) return (frames: raw, caught: null);
    return (frames: caught.frame - base, caught: caught);
  }

  /// A key drag's move: the same delta on every selected key — sideways in
  /// frames, and (in the value lens) up or down in the units of whichever
  /// range that key's own curve is drawn against.
  _KeyMove _keyDragMove(_KeyDrag drag, (double, double) range, double height) {
    final dFrames = _snappedKeyTravel(drag).frames;
    return (channel, frame, value) {
      final own = range;
      final span = (own.$2 - own.$1).abs() < 1e-12 ? 1.0 : own.$2 - own.$1;
      final dValue =
          widget.lens == GraphLens.value && height > 0 && !channel.isPath
              ? -drag.dyPx / height * span
              : 0.0;
      var moved = (frame + dFrames).clamp(0.0, widget.frames.toDouble());
      if (widget.magnet && !snapSuspended(controlPressed: ctrlHeld()) && dFrames != 0) {
        moved = moved.roundToDouble();
      }
      return (moved, value + dValue);
    };
  }

  /// What [move] would write, and the selection it would leave: every selected
  /// key put where the gesture puts it, per channel. Read twice — once per
  /// preview tick and once by the release — so the picture during the drag is
  /// made of exactly the values the commit will write.
  (Map<GraphChannel, BridgeScalar>, Set<String>) _editsFor(_KeyMove move,
      {KeyWarp? warp}) {
    final edits = <GraphChannel, BridgeScalar>{};
    final newSelection = <String>{};
    final refused = <String>{};
    final picked = <GraphChannel, Set<int>>{};
    for (final channel in widget.channels) {
      final (:keys, picked: movedIdx, :moving) =
          keysToMove(channel, widget.selectedKeys, _moveMates);
      if (moving.isEmpty) continue;
      picked[channel] = movedIdx;

      // Every key with its (possibly moved) frame; a moved key may cross an
      // unmoved one — the list re-sorts, exactly as AE lets keys pass each
      // other — but two keys may not share a frame, which refuses the channel.
      final placed = <(double seconds, BridgeKeyframe key, bool moved)>[];
      var retimed = movedIdx.isNotEmpty;
      for (var i = 0; i < keys.length; i++) {
        final base = _at(channel, keys[i]);
        final held = (rationalSeconds(keys[i].time), keys[i], false);
        if (!moving.contains(i)) {
          placed.add(held);
          continue;
        }
        final mate = !movedIdx.contains(i);
        final (frame, value) = move(channel, base, keys[i].value);
        final slope = warp == null ? 1.0 : slopeOn(channel.on, base);
        if (mate && frame == base) {
          placed.add(held);
          continue;
        }
        if (mate) retimed = true;
        final time = frame == base
            ? keys[i].time
            : timeOfSubframe(
                frame, widget.fpsNum, widget.fpsDen, channel.on);
        placed.add((
          rationalSeconds(time),
          BridgeKeyframe(
            time: time,
            value: mate ? keys[i].value : value,
            interpIn: _warped(warp, keys[i].interpIn,
                timeOnly: mate || channel.isPath, slope: slope),
            interpOut: _warped(warp, keys[i].interpOut,
                timeOnly: mate || channel.isPath, slope: slope),
          ),
          !mate,
        ));
      }
      if (!retimed) continue;
      final moved = [for (final p in placed) p.$2];
      placed.sort((a, b) => a.$1.compareTo(b.$1));
      var collides = false;
      for (var i = 0; i + 1 < placed.length; i++) {
        if ((placed[i].$1 - placed[i + 1].$1).abs() < 1e-9) collides = true;
      }
      if (collides) {
        // The gesture stops at the wall: this channel keeps what it had, and
        // its keys stay selected where they were.
        if (channel.rowKeys != null) refused.add(channel.path);
        for (final i in movedIdx) {
          newSelection.add('${channel.id}#$i');
        }
        continue;
      }
      edits[channel] = BridgeScalar.keyframed([for (final p in placed) p.$2]);
      edits.addAll(linkedHalvesFollowing(channel, keys, moved,
          turned: _warpedHalf(warp, {
            for (final i in moving) rationalSeconds(keys[i].time),
          })));
      for (var i = 0; i < placed.length; i++) {
        if (placed[i].$3) newSelection.add('${channel.id}#$i');
      }
    }
    for (final channel in [...edits.keys]) {
      if (!refused.contains(channel.path)) continue;
      edits.remove(channel);
      newSelection.removeWhere((id) => id.startsWith('${channel.id}#'));
      for (final i in picked[channel] ?? const <int>{}) {
        newSelection.add('${channel.id}#$i');
      }
    }
    return (edits, newSelection);
  }

  void _endPreview() {
    _preview.cancel();
    _groupPreview.cancel();
  }

  void _previewDrag(Map<GraphChannel, BridgeScalar> edits) {
    if (edits.isEmpty) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (liveTransformOf(edits) case (final id, final transform)) {
      final time = ui.timeOn(edits.keys.first.entry.layer, widget.comp);
      for (final s in withLinkedPartners(edits).values) {
        if (s is BridgeScalar_Keyframed) {
          holdSample(s, time, evaluateScalar(s, rationalSeconds(time)));
        }
      }
      ui.liveTransforms.value = {id: transform};
      _publishedLive = true;
    }
    if (edits.keys.any((channel) => channel.groupRetime != null)) {
      _groupPreview.tick(ProjectReference(internalid: widget.comp.internalproject),
          () => commitChannelEdits(edits));
      return;
    }
    _preview.request(() => previewChannelEdits(
          session: _preview,
          comp: widget.comp,
          edits: edits,
          frame: ui.playheadFrame.value,
          scale: ui.viewerScale,
        ));
  }

  Offset _keyPoint(
      GraphChannel channel, int index, (double, double) range, double height,
      {required bool isOut, double? near, List<BridgeKeyframe>? preview}) {
    // ONE list for both coordinates. A row drag on a frame with no key shows
    // a curve one key longer than the document's, and reading x from the
    // document while y read the preview drew every diamond past the insertion
    // with one key's x and another's y — glyphs floating off the curve until
    // release. The same list the glyph loop iterates, so the index can
    // never cross lists.
    final shown = preview ?? _shownKeys(channel);
    if (index >= shown.length) return Offset.zero;
    final key = shown[index];
    // The gesture's travel is already in [shown] — folded in by [_withMove]
    // so that the handles and the curve move with the glyph rather than after
    // it — so there is nothing to add here.
    final x = widget.axis.xOf(_at(channel,key,near));
    var y = _keyY(channel, index, range, height, isOut: isOut, preview: shown);
    // A speed-lens dot in flight: the side being dragged sits at the speed the
    // pointer is asking for.
    //
    // **Its sideways travel is not added here**: `_keysWithDotTimeMove` has
    // already put the key at its new frame in [shown].
    // An acceleration dot needs none of this: its height comes off the shaped
    // keys in [shown], which is where the influence reached in the end.
    final dot = _handleDrag;
    if (dot != null &&
        dot.dotOnly &&
        widget.lens != GraphLens.acceleration &&
        dot.channel.id == channel.id &&
        dot.index == index &&
        (dot.isOut == isOut ||
            dot.mirrored ||
            isEnvelope(channel) && !_hasOther(channel, index, dot.isOut))) {
      y = _yOf(dot.shownSpeed, range, height);
    }
    return Offset(x, y);
  }

  /// Where the box stands: the selected keys' extent on screen, the gesture in
  /// flight already folded in, with the frames its badge counts.
  ///
  /// Null unless there is a block to draw — **two or more** selected keys in
  /// the **value** lens. One key is a key: it has its own drag and its own
  /// readout pill, and a box round it would say "0 f". The speed lens draws a
  /// key as two dots with a speed each, which is a different reading and not a
  /// value extent to scale.
  BridgeKeyframe? _neighbour(
          List<BridgeKeyframe> keys, int index, bool isOut) =>
      isOut
          ? (index + 1 < keys.length ? keys[index + 1] : null)
          : (index > 0 ? keys[index - 1] : null);

  /// Whether a side's handle is on the pane: its own key is selected, or the
  /// key it faces is, so the span either side of a selected key can be shaped
  /// from both ends.
  bool _showsHandle(GraphChannel channel, int index, bool isOut) =>
      widget.selectedKeys.contains('${channel.id}#$index') ||
      widget.selectedKeys
          .contains('${channel.id}#${isOut ? index + 1 : index - 1}');

  double? _near;
  (String, int)? _grabbed;

  double _lift = 0;

  double _at(GraphChannel channel, BridgeKeyframe key, [double? near]) =>
      laneKeyFrame(key, widget.fps, channel.on, near ?? _near);

  double _xOfSeconds(GraphChannel channel, double t, [double? near]) =>
      widget.axis.xOf(clockIn(channel.on)
              ?.compAt(t * widget.fps, near: near ?? _near) ??
          t * widget.fps);

  double _secondsOfX(GraphChannel channel, double x) =>
      channel.secondsAt(widget.axis.frameAtExact(x), widget.fps);

  (double, double) _boundsOf(
      GraphChannel channel, List<BridgeKeyframe> keys, int index) {
    final gap = widget.magnet ? 1.0 : 0.01;
    final frame = _at(channel, keys[index]);
    final sides = [
      if (index > 0) _at(channel, keys[index - 1], frame),
      if (index + 1 < keys.length) _at(channel, keys[index + 1], frame),
    ];
    var lower = 0.0;
    var upper = widget.frames.toDouble();
    for (final at in sides) {
      if (at < frame) lower = math.max(lower, at + gap);
      if (at > frame) upper = math.min(upper, at - gap);
    }
    return upper < lower ? (frame, frame) : (lower, upper);
  }

  /// A side's handle endpoint in (seconds, value) whatever its interpolation —
  /// a bezier side's own, or where a linear side's *would* be. Used to measure
  /// the partner's on-screen length before a drag starts.
  ({double time, double value}) _sideEndpoint(
      List<BridgeKeyframe> keys, int index, bool isOut) {
    final key = keys[index];
    final nb = _neighbour(keys, index, isOut);
    final side = isOut ? key.interpOut : key.interpIn;
    return handleEndpoint(
      keyTime: rationalSeconds(key.time),
      keyValue: key.value,
      neighbourTime:
          nb == null ? rationalSeconds(key.time) : rationalSeconds(nb.time),
      isOut: isOut,
      speed: sideSpeedAtKey(keys, index, isOut: isOut),
      influence: sideInfluence(side),
    );
  }

  void _startHandleDrag(GraphChannel channel, int index, bool isOut,
      bool dotOnly, (double, double) range, double height) {
    final drag = _handleDragOf(channel, index, isOut, dotOnly, range, height);
    // A handle on a selected key takes the same handle of every other selected
    // key with it. A speed dot moves its key as well, so it goes alone.
    if (!dotOnly && widget.selectedKeys.contains('${channel.id}#$index')) {
      for (final c in _channels) {
        for (var i = 0; i < c.keys.length; i++) {
          if (c.id == channel.id && i == index) continue;
          if (!widget.selectedKeys.contains('${c.id}#$i')) continue;
          if (_handleEndpointFor(c, c.keys, i, isOut) == null) continue;
          drag.followers.add(_handleDragOf(c, i, isOut, false, range, height));
        }
      }
    }
    // An envelope point is dragged in per cent, which is what its axis reads.
    if (isEnvelope(channel)) {
      drag.speed = drag.asked =
          drag.startSpeed = _envelopeSpeed(channel.keys, index, isOut);
      drag.partnerSpeed = _envelopeSpeed(channel.keys, index, !isOut);
    }
    for (final d in drag.all) {
      if (!dotOnly && isEnvelope(d.channel)) {
        d.speed = envelopeHandleSpeed(d.channel.keys, d.index, isOut: isOut);
      }
    }
    setState(() {
      _handleDrag = drag;
      _frozen = _range();
    });
    _escape.begin(_abandonDrag);
  }

  _HandleDrag _handleDragOf(GraphChannel channel, int index, bool isOut,
      bool dotOnly, (double, double) range, double height) {
    final keys = channel.keys;
    final key = keys[index];
    final side = isOut ? key.interpOut : key.interpIn;
    final other = isOut ? key.interpIn : key.interpOut;
    // Joined when both sides have a tangent and it moves at the same speed;
    // the keymap's modifier (`Alt` as shipped) held as the drag begins flips
    // it — break them apart, or join them back. A side with no span on the other flank has nothing to join to.
    // A pair of automatic sides is joined by construction: the neighbours give
    // both of them the same aim.
    bool eased(BridgeSideInterp s) =>
        s is BridgeSideInterp_Bezier || s is BridgeSideInterp_Auto;
    final hasOther = _hasOther(channel, index, isOut);
    final joined = widget.lens == GraphLens.value
        ? eased(side) &&
            eased(other) &&
            sameSpeed(sideSpeedAtKey(keys, index, isOut: isOut),
                sideSpeedAtKey(keys, index, isOut: !isOut))
        : hasOther &&
            _together(channel, index) &&
            (dotOnly ||
                !isEnvelope(channel) ||
                (envelopeHandleSlope(keys, index, isOut: true) -
                            envelopeHandleSlope(keys, index, isOut: false))
                        .abs() <
                    0.5);
    final alt = Provider.of<LumitUiState>(context, listen: false)
        .keymap
        .breakHandlesHeld;
    final speed = sideSpeedAtKey(keys, index, isOut: isOut);
    final end = _handleEndpointFor(channel, keys, index, isOut);
    final mirrored = hasOther &&
        !spanIsDynamic(keys, index, isOut: !isOut) &&
        !widget.breakHandles &&
        (alt ? !joined : joined);

    return _HandleDrag(
      channel: channel,
      index: index,
      isOut: isOut,
      mirrored: mirrored,
      speed: speed,
      influence: sideInfluence(side),
      partnerSpeed: sideSpeedAtKey(keys, index, isOut: !isOut),
      partnerInfluence: sideInfluence(other),
      partnerLenPx: _handleLength(channel, index, !isOut, range, height),
      range: range,
      height: height,
      startPx: end == null
          ? Offset.zero
          : Offset(_xOfSeconds(channel, end.$1, _at(channel, key)),
              _yOf(end.$2, range, height)),
      dotOnly: dotOnly,
      holdsFrame: dotOnly && hasOther && !mirrored,
    );
  }

  void _aimHandle(
      _HandleDrag drag, Offset local, (double, double) range, double height,
      {double dx = 0, double dy = 0}) {
    final keys = drag.channel.keys;
    final key = keys[drag.index];
    final nb = _neighbour(keys, drag.index, drag.isOut);
    final keyTime = rationalSeconds(key.time);
    final pointerTime = _secondsOfX(drag.channel, local.dx);
    final pointerValue = _valueAt(local.dy, range, height);

    void reachFor(double least, double most) {
      if (nb == null) return;
      final dt = (rationalSeconds(nb.time) - keyTime).abs();
      if (dt <= 1e-9) return;
      drag.influence =
          ((drag.isOut ? pointerTime - keyTime : keyTime - pointerTime) / dt)
              .clamp(least, most)
              .toDouble();
    }

    // Within a few pixels of the half it was parted from, a half lands level
    // with it, and the two are one point again.
    double levelled(double asked, double other, double perPixel) {
      if (drag.mirrored || !_hasOther(drag.channel, drag.index, drag.isOut)) {
        return asked;
      }
      final level = (asked - other).abs() <= envelopeSnapReach * perPixel;
      drag.wasApart |= !level;
      return level && drag.wasApart && widget.magnet && !ctrlHeld()
          ? other
          : asked;
    }

    setState(() {
      final span =
          (range.$2 - range.$1).abs() < 1e-12 ? 1.0 : range.$2 - range.$1;
      final perPixel = span / (height <= 0 ? 1 : height);
      if (isEnvelope(drag.channel)) {
        // A handle sets how far the point's speed reaches and which way the
        // curve leaves it, never the speed. `Shift` keeps it level.
        if (!drag.dotOnly) {
          reachFor(0, 1);
          final level = _envelopeSpeed(keys, drag.index, drag.isOut);
          drag.speed = HardwareKeyboard.instance.isShiftPressed ||
                  widget.magnet &&
                      !ctrlHeld() &&
                      (pointerValue - level).abs() <=
                          envelopeSnapReach * perPixel
              ? level
              : pointerValue.clamp(-10000.0, 10000.0);
          return;
        }
        // An envelope point: its height is the playback speed in per cent,
        // and it carries the key sideways like any speed dot.
        //
        // By the pointer's travel and not its place, so `Ctrl` can make the
        // travel worth a tenth, the value well's own fine rung, and be pressed
        // or let go mid-drag without the point jumping. A fine drag is too
        // exact to want the every-frame guide's pull, and `Ctrl` is what lets
        // go of a snap everywhere else here.
        final fine = ctrlHeld();
        drag.asked -=
            (local.dy - (drag.lastY ?? local.dy)) * perPixel * (fine ? 0.1 : 1);
        drag.lastY = local.dy;
        drag.fine = fine;
        final at = levelled(drag.asked, drag.partnerSpeed, perPixel);
        drag.speed = fine || at == drag.partnerSpeed
            ? at
            : snapEnvelopeSpeed(
                at, _guideOf(drag.channel), envelopeSnapReach * perPixel);
        drag.rawDx += dx;
        drag.rawDy += dy;
        return;
      }
      if (widget.lens == GraphLens.acceleration) {
        // The acceleration lens: a dot's height is how fast the speed changes
        // as the curve leaves, or reaches, its key. `Shift` keeps it while the
        // key moves in time.
        if (!drag.dotOnly) {
          reachFor(1e-3, 1);
          return;
        }
        drag.rawDx += dx;
        drag.rawDy += dy;
        drag.turned = drag.rawDy == 0 || drag._constrained && drag._horizontal
            ? null
            : keyWithAcceleration(
                keys,
                drag.index,
                levelled(
                    pointerValue,
                    sideAccelerationAtKey(keys, drag.index,
                        isOut: !drag.isOut),
                    perPixel),
                isOut: drag.mirrored ? null : drag.isOut);
        return;
      }
      if (widget.lens == GraphLens.speed) {
        // The speed lens: a dot's height IS its speed and its sideways travel
        // moves the keyframe in time; an influence handle's reach sets the
        // influence. The other side follows for as long as the two are one.
        drag.speed = levelled(pointerValue, drag.partnerSpeed, perPixel);
        if (drag.mirrored) drag.partnerSpeed = drag.speed;
        if (drag.dotOnly) {
          drag.rawDx += dx;
          drag.rawDy += dy;
        } else {
          reachFor(minTangentReach, maxInfluence);
        }
        return;
      }

      if (nb == null) return;
      // `Shift` lays the handle flat: the value is held at the key's
      // own, so the tangent leaves it horizontally — the ease-out-to-nothing
      // every editor spells this way. A joined partner is mirrored from the
      // dragged side, so it comes flat with it and the pair reads as one
      // straight line through the key.
      final flat = HardwareKeyboard.instance.isShiftPressed;
      final r = handleFromDrag(
        keyTime: keyTime,
        keyValue: key.value,
        neighbourTime: rationalSeconds(nb.time),
        isOut: drag.isOut,
        dragTime: pointerTime,
        dragValue: flat ? key.value : pointerValue,
      );
      drag.speed = r.speed;
      drag.influence = r.influence;
      _mirrorPartner(drag, key, r.speed, r.influence, range, height);
    });
  }

  void _updateHandleDrag(Offset local, (double, double) range, double height,
      {double dx = 0, double dy = 0}) {
    final drag = _handleDrag;
    if (drag == null) return;
    _aimHandle(drag, local, range, height, dx: dx, dy: dy);
    for (final f in drag.followers) {
      _aimHandle(f, f.startPx + (local - drag.startPx), range, height);
    }
    // The shaped curve, exactly as the release will commit it: an ease
    // or an envelope point changes which source moment every frame between two
    // keys reads, so it is as much a picture edit as moving the key itself.
    //
    // **Only where the picture can actually differ** (owner: a handle
    // drag cost calls by the hundred per second wherever it was made). An ease
    // changes the values *between* two keys and nothing outside them, so with
    // the playhead outside that span every one of those renders came back with
    // the frame already on screen. A key drag is not like this — it moves the
    // key, so the span it changes moves with the pointer — which is why the
    // guard sits here rather than inside [_previewDrag].
    _previewDrag({
      for (final d in drag.all)
        if (_handleDragShowsAtPlayhead(d))
          d.channel: BridgeScalar.keyframed(_shownKeys(d.channel)),
    });
  }

  /// Whether the frame on screen is one this handle drag can change: the span
  /// between the dragged key and its neighbour, widened to the partner's span
  /// when the two sides are joined and so swing together.
  ///
  /// An envelope point is the exception and always answers true: dragging one
  /// re-integrates every frame after it, so the change is not bounded
  /// by a span at all.
  bool _handleDragShowsAtPlayhead(_HandleDrag drag) {
    if (isEnvelope(drag.channel) || drag.dotOnly) return true;
    final keys = drag.channel.keys;
    if (drag.index < 0 || drag.index >= keys.length) return true;
    final key = keys[drag.index];
    var lo = rationalSeconds(key.time);
    var hi = lo;
    for (final isOut in drag.mirrored ? const [true, false] : [drag.isOut]) {
      final nb = _neighbour(keys, drag.index, isOut);
      if (nb == null) continue;
      final at = rationalSeconds(nb.time);
      if (at < lo) lo = at;
      if (at > hi) hi = at;
    }
    if (hi <= lo) return false;
    final playhead = drag.channel.secondsAt(
        Provider.of<LumitUiState>(context, listen: false)
            .playheadFrame
            .value
            .toDouble(),
        widget.fps);
    return playhead >= lo && playhead <= hi;
  }

  /// Swing the joined partner opposite the dragged handle, keeping the pixel
  /// length it had when the gesture began.
  ///
  /// The whole calculation is in **screen** space: the two handles read as one
  /// straight line through the key, and staying straight means being opposite
  /// *as drawn* — the value axis and the time axis have different units and
  /// their own zooms, so mirroring in value space would bend the line and
  /// stretch the partner as the pair swings toward vertical.
  void _mirrorPartner(_HandleDrag drag, BridgeKeyframe key, double speed,
      double influence, (double, double) range, double height) {
    if (!drag.mirrored) return;
    final keys = drag.channel.keys;
    final partnerNb = _neighbour(keys, drag.index, !drag.isOut);
    if (partnerNb == null) return;
    final keyTime = rationalSeconds(key.time);
    final nb = _neighbour(keys, drag.index, drag.isOut);
    if (nb == null) return;

    // Where the dragged handle actually ended up (its reach is clamped to
    // [maxInfluence] of the span), so the partner is opposite what is drawn,
    // not opposite the raw pointer.
    final e = handleEndpoint(
      keyTime: keyTime,
      keyValue: key.value,
      neighbourTime: rationalSeconds(nb.time),
      isOut: drag.isOut,
      speed: speed,
      influence: influence,
    );
    final at = _at(drag.channel, key);
    final keyPx = Offset(widget.axis.xOf(at), _yOf(key.value, range, height));
    final direction = Offset(_xOfSeconds(drag.channel, e.time, at),
            _yOf(e.value, range, height)) -
        keyPx;
    final length = direction.distance;
    if (length < 1e-6) return;
    // The partner keeps the pixel length it began the gesture with, whatever
    // the pair's angle: what the eye reads is length on screen, and a handle
    // that grew as the tangent swung would be the thing this exists to avoid.
    final partnerPx = keyPx - direction / length * drag.partnerLenPx;

    final pr = handleFromDrag(
      keyTime: keyTime,
      keyValue: key.value,
      neighbourTime: rationalSeconds(partnerNb.time),
      isOut: !drag.isOut,
      dragTime: _secondsOfX(drag.channel, partnerPx.dx),
      dragValue: _valueAt(partnerPx.dy, range, height),
    );
    drag.partnerSpeed = pr.speed;
    drag.partnerInfluence = pr.influence;
  }

  void _commitHandleDrag() {
    final drag = _handleDrag;
    final commit = _escape.end();
    setState(() {
      _handleDrag = null;
      _frozen = null;
    });
    if (!commit || drag == null) return;
    // As in [_commitKeyDrag]: the write is the last word, so no held preview
    // tick may land after it.
    _endPreview();
    if (widget.lens == GraphLens.acceleration &&
        drag.influence == drag.startInfluence &&
        drag.turned == null &&
        drag.dxPx == 0) {
      return;
    }
    final id = '${drag.channel.id}#${drag.index}';
    if (drag.dotOnly && !widget.selectedKeys.contains(id)) _selectKey(id);
    final shown = _keysWithHandleDrags(drag, drag.channel);

    // Both sides keep the length they were left at: the dragged one wherever
    // the pointer put it, the partner exactly the length it started with. Held
    // against the scale they were drawn under, so a later zoom re-measures
    // rather than shrinking them.
    if (widget.lens == GraphLens.value && !drag.dotOnly) {
      for (final d in drag.all) {
        final keys = _keysWithHandleDrags(drag, d.channel);
        final key = keys[d.index];
        final at = _at(d.channel, key);
        final keyPx = Offset(
            widget.axis.xOf(at), _yOf(key.value, d.range, d.height));
        final end = _sideEndpoint(keys, d.index, d.isOut);
        _rememberLength(
          d.channel,
          key,
          d.isOut,
          (Offset(_xOfSeconds(d.channel, end.time, at),
                      _yOf(end.value, d.range, d.height)) -
                  keyPx)
              .distance,
          d.range,
          d.height,
        );
        if (d.mirrored) {
          _rememberLength(
              d.channel, key, !d.isOut, d.partnerLenPx, d.range, d.height);
        }
      }
    }

    // A speed-lens dot also carries the key sideways: commit the move with the
    // same rules a key drag follows — whole frames with the magnet on, and no
    // two keys sharing a frame.
    if (drag.dotOnly && drag.dxPx != 0) {
      final moved = _keysWithDotTimeMove(drag, shown);
      final was = {for (final k in shown) rationalSeconds(k.time)};
      BridgeRational? to;
      for (final k in moved ?? const <BridgeKeyframe>[]) {
        if (!was.contains(rationalSeconds(k.time))) to = k.time;
      }
      final mates = moved == null
          ? null
          : to == null
              ? const <GraphChannel, BridgeScalar>{}
              : rowMatesRetimed(
                  widget.channels, drag.channel, shown[drag.index].time, to);
      if (moved == null || mates == null) {
        commitChannelEdits({drag.channel: BridgeScalar.keyframed(shown)});
        return;
      }
      final landed = to;
      commitChannelEdits({
        drag.channel: BridgeScalar.keyframed(moved),
        ...mates,
        if (landed != null)
          ...linkedHalvesFollowing(drag.channel, drag.channel.keys, [
            for (var i = 0; i < shown.length; i++)
              i == drag.index
                  ? moved.firstWhere((k) => k.time == landed)
                  : shown[i],
          ]),
      });
      if (landed != null) {
        final from = shown[drag.index].time;
        _keepPicked(drag.channel, moved, from, landed);
        for (final MapEntry(key: mate, :value) in mates.entries) {
          _keepPicked(mate, keysOf(value), from, landed);
        }
      }
      return;
    }
    commitChannelEdits({
      for (final d in drag.all)
        d.channel:
            BridgeScalar.keyframed(_keysWithHandleDrags(drag, d.channel)),
    });
  }

  List<BridgeKeyframe> _keysWithHandleDrags(
      _HandleDrag drag, GraphChannel channel) {
    var keys = channel.keys;
    for (final d in drag.all) {
      if (d.channel.id == channel.id) keys = _keysWithHandleDrag(d, keys);
    }
    return keys;
  }

  /// [keys] with a speed-lens dot's sideways travel applied to its keyframe,
  /// or null when the move would land on a neighbour.
  List<BridgeKeyframe>? _keysWithDotTimeMove(
      _HandleDrag drag, List<BridgeKeyframe> keys) {
    final perFrame = widget.axis.perFrame;
    if (perFrame <= 0) return null;
    final base = _at(drag.channel, keys[drag.index]);
    var frame =
        (base + drag.dxPx / perFrame).clamp(0.0, widget.frames.toDouble());
    if (widget.magnet) frame = frame.roundToDouble();
    if ((frame - base).abs() < 1e-9) return null;
    final at = timeOfSubframe(
        frame, widget.fpsNum, widget.fpsDen, drag.channel.on);
    for (var i = 0; i < keys.length; i++) {
      if (i != drag.index && _same(keys[i].time, at)) return null;
    }
    // An **envelope** point keeps its speed and re-integrates. A key's stored
    // tangent is a speed; its span's chord is an average. Move a key in time
    // and the chord changes while the tangent stays put, so a span that was
    // straight stops being straight and the graph starts describing playback
    // the points do not say. Everywhere else a key keeps its value and its
    // easing, which is what moving a keyframe has always meant.
    if (isEnvelope(drag.channel)) {
      return moveEnvelopePoint(keys, drag.index, at);
    }
    final moved = [
      for (var i = 0; i < keys.length; i++)
        if (i == drag.index)
          BridgeKeyframe(
            time: at,
            value: keys[i].value,
            interpIn: keys[i].interpIn,
            interpOut: keys[i].interpOut,
          )
        else
          keys[i],
    ]..sort(
        (a, b) => rationalSeconds(a.time).compareTo(rationalSeconds(b.time)));
    if (widget.lens == GraphLens.acceleration && drag.mirrored) {
      final to = moved.indexWhere((k) => k.time == at);
      final joined = !keyHasTwoSides(moved, to)
          ? null
          : keyWithAcceleration(moved, to,
              sideAccelerationAtKey(keys, drag.index, isOut: true));
      if (joined != null) {
        moved[to] = joined;
        if (!sidesTogether(moved, to, acceleration: true)) {
          moved[to] = keyWithOneAcceleration(moved, to) ?? joined;
        }
      }
    }
    return moved;
  }

  bool _hasOther(GraphChannel channel, int index, bool isOut) {
    final keys = channel.keys;
    if (_neighbour(keys, index, !isOut) == null) return false;
    if (widget.lens == GraphLens.value) return true;
    return isEnvelope(channel)
        ? index > 0 &&
            index + 1 < keys.length &&
            envelopeCurves(keys)[index - 1] != SpeedCurve.hold
        : keyHasTwoSides(keys, index);
  }

  /// [keys] with the drag's provisional easing written into its key — both
  /// sides when they are joined, so the curve, the handle and its partner all
  /// move together while the pointer is down.
  List<BridgeKeyframe> _keysWithHandleDrag(
      _HandleDrag drag, List<BridgeKeyframe> keys) {
    // An envelope point sets a speed and the source positions after it follow.
    // Every keyframe *time* stays exactly put, so a beat already
    // synced stays synced — the covenant this whole feature is built around.
    if (isEnvelope(drag.channel)) {
      if (drag.dotOnly) {
        return setEnvelopeSpeed(keys, drag.index, drag.shownSpeed,
            isOut: drag.mirrored ||
                    !_hasOther(drag.channel, drag.index, drag.isOut)
                ? null
                : drag.isOut);
      }
      final shaped = setEnvelopeHandle(
          keys, drag.index, drag.influence, drag.speed,
          isOut: drag.isOut);
      return drag.mirrored
          ? envelopeHandlesInLine(shaped, drag.index, isOut: drag.isOut)
          : shaped;
    }
    // An acceleration dot writes only what it turned: sliding the key in time
    // leaves both sides as they were.
    if (widget.lens == GraphLens.acceleration) {
      if (drag.turned case final turned?) return [...keys]..[drag.index] = turned;
      if (drag.influence == drag.startInfluence) return keys;
      final side = sideWithInfluence(
          keys, drag.index, drag.isOut, drag.influence * 100);
      return [
        for (var i = 0; i < keys.length; i++)
          if (i == drag.index)
            BridgeKeyframe(
              time: keys[i].time,
              value: keys[i].value,
              interpIn: drag.isOut ? keys[i].interpIn : side,
              interpOut: drag.isOut ? side : keys[i].interpOut,
            )
          else
            keys[i],
      ];
    }
    // A dot under `Shift` going sideways keeps the speed it started at: the
    // curve and the commit read what the dot is drawn at.
    final speed = drag.dotOnly ? drag.shownSpeed : drag.speed;
    final dragged = BridgeSideInterp.bezier(
        BridgeBezierSide(speed: speed, influence: drag.influence));
    final level = widget.lens == GraphLens.speed &&
        drag.wasApart &&
        speed == drag.partnerSpeed;
    final partner = drag.mirrored || level
        ? BridgeSideInterp.bezier(BridgeBezierSide(
            speed: drag.dotOnly ? drag.shownSpeed : drag.partnerSpeed,
            influence: drag.partnerInfluence))
        : null;
    return [
      for (var i = 0; i < keys.length; i++)
        if (i == drag.index)
          BridgeKeyframe(
            time: keys[i].time,
            value: keys[i].value,
            interpIn: drag.isOut ? (partner ?? keys[i].interpIn) : dragged,
            interpOut: drag.isOut ? dragged : (partner ?? keys[i].interpOut),
          )
        else
          keys[i],
    ];
  }


  /// The keys as every reader should see them — the drag in flight folded in,
  /// so the curve, the glyphs, the tangent endpoints and the lines between
  /// them all derive from **one** moved list.
  ///
  /// `painting` is what tells a *row* drag's provisional value from the keys
  /// that really exist: the curve is drawn through it, the diamonds are not, so
  /// dragging an unkeyed value moves the line without appearing to key it.
  ///
  /// It is also what decides the ORDER (T3). [_withMove] deliberately keeps a
  /// dragged key at its index, because the selection and the handle geometry
  /// are indexed into this list — but the evaluator behind the curve walks
  /// spans in time order, so a marquee dragged past a key it is not moving left
  /// the line unable to be drawn either side of that key until the pointer came
  /// up. The painter takes the same keys sorted ([keysInTimeOrder]); everything
  /// that holds an index takes them as they are.
  List<BridgeKeyframe> _shownKeys(GraphChannel channel,
      {bool painting = false}) {
    List<BridgeKeyframe> shown() {
      final keys =
          _withMove(channel, _keysWithSideDrags(channel, painting: painting));
      return painting ? keysInTimeOrder(keys) : keys;
    }

    final memo = _shownMemo;
    return memo == null ? shown() : memo[(channel, painting)] ??= shown();
  }

  Map<(GraphChannel, bool), List<BridgeKeyframe>>? _shownMemo;

  /// The move a gesture in flight is making, or null when none is — the key
  /// drag's delta, or the transform box's scale.
  ///
  /// Only one of the two ever runs: a box handle is a different target from a
  /// key glyph, and a pointer is in one place.
  _KeyMove? _activeMove() {
    final box = _boxDrag;
    if (box == null && _keyDrag == null) return null;
    final range = _range();
    final height = _paneSize.height;
    if (box != null) return _warpMove(_activeWarp!);
    final drag = _keyDrag;
    if (drag == null || (drag.dxPx == 0 && drag.dyPx == 0)) return null;
    return _keyDragMove(drag, range, height);
  }

  /// The gesture in flight, applied to the keys it holds.
  ///
  /// Folding the move into the shown keys rather than in [_keyPoint] moves the
  /// key *and* everything measured from it — the curve, the handles, and the
  /// transform box's own edges.
  ///
  /// The order is left alone. A key dragged past its neighbour keeps its index
  /// for the length of the gesture — the ids in the selection, the glyph loop
  /// and the handles are all indexed into this list, and re-sorting mid-drag
  /// would re-aim them at each other's keys. The release sorts (and refuses a
  /// collision) in [_editsFor].
  List<BridgeKeyframe> _withMove(
      GraphChannel channel, List<BridgeKeyframe> keys) {
    final move = _activeMove();
    if (move == null) return keys;
    final warp = _activeWarp;
    List<BridgeKeyframe>? moved;
    for (var i = 0; i < keys.length; i++) {
      final id = '${channel.id}#$i';
      final mate = _moveMates.contains(id);
      if (!mate && !widget.selectedKeys.contains(id)) continue;
      moved ??= [...keys];
      final key = keys[i];
      // The commit's own arithmetic, so with the magnet on the key draws on
      // the whole frame it will land on and a key taken off either end
      // of the composition draws where it will actually come to rest.
      final base = _at(channel, key);
      final (frame, value) = move(channel, base, key.value);
      final slope = warp == null ? 1.0 : slopeOn(channel.on, base);
      moved[i] = BridgeKeyframe(
        time: frame == base
            ? key.time
            : timeOfSubframe(
                frame, widget.fpsNum, widget.fpsDen, channel.on),
        // Inside the parameter's hard range, which is where the engine will
        // put it (M28): the value that lands and the pixels the Viewer shows
        // have always clamped, and only the line drawn on the way did not.
        value: mate ? key.value : channel.clampToBounds(value),
        interpIn: _warped(warp, key.interpIn,
                timeOnly: mate || channel.isPath, slope: slope),
        interpOut: _warped(warp, key.interpOut,
                timeOnly: mate || channel.isPath, slope: slope),
      );
    }
    if (moved == null) return keys;
    if (channel.unfilled is! BridgeScalar_Keyframed ||
        widget.selectedKeys.any((id) => id.startsWith('${channel.id}#'))) {
      return moved;
    }
    final landing = {
      for (var i = 0; i < keys.length; i++)
        rationalSeconds(keys[i].time): moved[i].time,
    };
    final line = {
      for (final k in keysFilledAt(
          keysInTimeOrder([
            for (final k in channel.storedKeys)
              BridgeKeyframe(
                time: landing[rationalSeconds(k.time)] ?? k.time,
                value: k.value,
                interpIn: k.interpIn,
                interpOut: k.interpOut,
              ),
          ]),
          [for (final k in keysInTimeOrder(moved)) k.time]))
        rationalSeconds(k.time): k,
    };
    return [for (final k in moved) line[rationalSeconds(k.time)] ?? k];
  }

  List<BridgeKeyframe> _keysWithSideDrags(GraphChannel channel,
      {bool painting = false}) {
    final row = rowValueDrag.value;
    if (row != null && row.matches(channel)) {
      final keys = channel.keys;
      if (keys.isNotEmpty) {
        final live = row.keys;
        if (live == null) {
          return channel.unfilled is! BridgeScalar_Static
              ? keys
              : [
                  for (final k in keys)
                    BridgeKeyframe(
                      time: k.time,
                      value: row.value,
                      interpIn: k.interpIn,
                      interpOut: k.interpOut,
                    ),
                ];
        }
        return channel.unfilled == null
            ? live
            : keysFilledAt(live, [for (final k in keys) k.time]);
      }
      // Not keyed: one point carries the whole flat line to its new height, and
      // only for the drawing.
      if (painting) {
        return withKeyAt(const [], row.frame.toDouble(), row.value, widget.fps,
            widget.fpsNum, widget.fpsDen);
      }
    }
    final centre = _centreDrag;
    if (centre != null && centre.channel.id == channel.id) {
      return centre.applied(channel.keys);
    }
    final drag = _handleDrag;
    if (drag == null) return channel.keys;
    final shaped = _keysWithHandleDrags(drag, channel);
    if (drag.channel.id != channel.id) return shaped;
    // A dot carries its keyframe sideways as well as up, and the curve has to
    // go with it: the dot is drawn at the pointer either way, so a curve left
    // at the committed time simply comes adrift from the dot until the gesture
    // ends. The same move the release will commit, applied to the preview.
    if (!drag.dotOnly || drag.dxPx == 0) return shaped;
    return _keysWithDotTimeMove(drag, shaped) ?? shaped;
  }

  Future<void> _openKeyFields(GraphChannel channel, int index, Offset position,
      {bool? side}) async {
    final keys = channel.keys;
    if (index < 0 || index >= keys.length) return;
    final key = keys[index];
    final frame = _at(channel, key);
    // The frame field is bounded by the key's neighbours: a typed time that
    // crossed one would re-sort the curve under the popover, which is holding
    // an index into it. Everything else about crossing keys stays the drag's
    // business, where the list is rebuilt on release.
    final (lower, upper) = _boundsOf(channel, keys, index);
    if (isEnvelope(channel)) {
      // An envelope point's number is its speed in per cent, the unit its
      // axis reads in, and never the source second the key holds underneath.
      // It has no influences to type: its sides are always the chord.
      final id = '${channel.id}#$index';
      final half = envelopeApart(keys, index) ? side ?? true : null;
      // Selected, so the point stays lit for as long as its box is open.
      if (!widget.selectedKeys.contains(id)) {
        widget.selectedKeys
          ..clear()
          ..add(id);
        widget.onSelectionChanged();
      }
      final box = context.findRenderObject();
      await showSpeedFieldPopover(
        context: context,
        position: box is RenderBox
            ? box.localToGlobal(_keyPoint(
                    channel, index, _range(), _paneSize.height,
                    isOut: half ?? true)) +
                const Offset(10, 8)
            : position,
        percent: _envelopeSpeed(keys, index, half ?? true),
        frame: frame,
        minFrame: lower,
        maxFrame: upper,
        onApply: (percent, frame) => _applySpeedPoint(channel.id, index,
            percent: percent, frame: frame ?? _at(channel, key), side: half),
      );
      return;
    }
    if (widget.lens == GraphLens.acceleration && !channel.isPath) {
      // The acceleration graph's box: the frame and value, then each side's
      // acceleration at the key, typed to reshape that side. A path key holds a
      // shape, so it has no value to type or motion to write.
      final hasIn = _neighbour(keys, index, false) != null;
      final hasOut = _neighbour(keys, index, true) != null;
      // The keys the box's last motion put between this key and its end. The
      // next motion takes their place.
      var between = 0;
      KeyBoxReading? afterMotion(
          ({List<BridgeKeyframe> keys, int between})? written) {
        if (written == null) return null;
        between = written.between;
        return _keyBoxReading(channel, written.keys, index);
      }

      await showKeyAccelerationPopover(
        context: context,
        position: position,
        fps: widget.fps / slopeOn(channel.on, frame).abs(),
        frame: frame,
        value: key.value,
        minFrame: lower,
        maxFrame: upper,
        accelerationIn:
            hasIn ? sideAccelerationAtKey(keys, index, isOut: false) : null,
        accelerationOut:
            hasOut ? sideAccelerationAtKey(keys, index, isOut: true) : null,
        startSpeed: hasOut ? sideSpeedAtKey(keys, index, isOut: true) : 0,
        next: hasOut
            ? (
                frame: _at(channel, keys[index + 1], frame),
                value: keys[index + 1].value
              )
            : null,
        unit: graphChannelUnit(channel) ?? '',
        onFrameValue: (frame, value) {
          // Through the value graph's own write, with each side's influence
          // as it stands, so only the frame and the value move.
          final current = _keyNow(channel.id, index);
          if (current == null) return null;
          if (channel.clampToBounds(value) != value) return null;
          final written = _applyKeyFields(channel.id, index,
              frame: frame,
              value: value,
              inPercent: (sideInfluence(current.interpIn) * 100).round(),
              outPercent: (sideInfluence(current.interpOut) * 100).round());
          return written == null
              ? null
              : _keyBoxReading(channel, written, index);
        },
        onAcceleration: (isOut, target) {
          final written =
              _applyKeyAcceleration(channel.id, index, isOut, target);
          return written == null
              ? null
              : _keyBoxReading(channel, written, index);
        },
        onProfile: (peakSpeed, accelEnd, cruiseEnd, end) =>
            afterMotion(_applySpeedProfile(channel.id, index, between,
                peakSpeed: peakSpeed,
                accelEnd: accelEnd,
                cruiseEnd: cruiseEnd,
                end: end)),
        onGravity: (startSpeed, acceleration, endFrame, endValue) =>
            afterMotion(_applyConstantAcceleration(channel.id, index, between,
                startSpeed: startSpeed,
                acceleration: acceleration,
                endFrame: endFrame,
                endValue: endValue)),
      );
      return;
    }
    await showKeyFieldsPopover(
      context: context,
      position: position,
      frame: frame,
      value: key.value,
      inPercent: (sideInfluence(key.interpIn) * 100).roundToDouble(),
      outPercent: (sideInfluence(key.interpOut) * 100).roundToDouble(),
      minFrame: lower,
      maxFrame: upper,
      onApply: (frame, value, inPercent, outPercent) => _applyKeyFields(
        channel.id,
        index,
        frame: frame,
        value: value,
        inPercent: inPercent,
        outPercent: outPercent,
      ),
    );
  }

  /// Write what the numeric fields hold onto one key.
  ///
  /// The channel is looked up **by id at the moment of the write**, never held
  /// by the popover: a channel is a snapshot of the read model, and a box that
  /// kept the one it opened with would write its second edit on top of a curve
  /// that no longer exists. Hands back the keys it wrote, or null when it wrote
  /// nothing.
  List<BridgeKeyframe>? _applyKeyFields(
    String channelId,
    int index, {
    required double frame,
    required double value,
    required int inPercent,
    required int outPercent,
  }) {
    for (final channel in _channels) {
      if (channel.id != channelId) continue;
      final keys = channel.keys;
      if (index < 0 || index >= keys.length) return null;
      final key = keys[index];
      final f = frame.clamp(0.0, widget.frames.toDouble());
      final time =
          timeOfSubframe(f, widget.fpsNum, widget.fpsDen, channel.on);
      for (var i = 0; i < keys.length; i++) {
        if (i != index && _same(keys[i].time, time)) return null;
      }
      // A side is rewritten only when its own number changed: giving a side an
      // influence turns a linear one into a bezier at its current speed, and
      // typing a *frame* must not quietly do that to both sides of the key.
      var interpIn = key.interpIn;
      var interpOut = key.interpOut;
      if ((sideInfluence(key.interpIn) * 100).round() != inPercent) {
        interpIn = sideWithInfluence(keys, index, false, inPercent.toDouble());
      }
      if ((sideInfluence(key.interpOut) * 100).round() != outPercent) {
        interpOut = sideWithInfluence(keys, index, true, outPercent.toDouble());
      }
      final mates = rowMatesRetimed(widget.channels, channel, key.time, time);
      if (mates == null) return null;
      final written = [
        for (var i = 0; i < keys.length; i++)
          if (i == index)
            BridgeKeyframe(
              time: time,
              value: value,
              interpIn: interpIn,
              interpOut: interpOut,
            )
          else
            keys[i],
      ];
      commitChannelEdits({channel: BridgeScalar.keyframed(written), ...mates});
      return written;
    }
    return null;
  }

  bool _same(BridgeRational a, BridgeRational b) =>
      (rationalSeconds(a) - rationalSeconds(b)).abs() * widget.fps < 1e-9;

  KeyBoxReading _keyBoxReading(
      GraphChannel channel, List<BridgeKeyframe> keys, int index) {
    final hasOut = index + 1 < keys.length;
    return (
      accelerationIn:
          index > 0 ? sideAccelerationAtKey(keys, index, isOut: false) : null,
      accelerationOut:
          hasOut ? sideAccelerationAtKey(keys, index, isOut: true) : null,
      maxFrame: _boundsOf(channel, keys, index).$2,
    );
  }

  GraphChannel? _channelOf(String id) =>
      widget.channels.where((c) => c.id == id).firstOrNull;

  /// The key at [index] of the channel [channelId] as the graph holds it now —
  /// looked up by id, since a box outlives the snapshot it opened on.
  BridgeKeyframe? _keyNow(String channelId, int index) {
    for (final channel in widget.channels) {
      if (channel.id != channelId) continue;
      final keys = channel.keys;
      return index >= 0 && index < keys.length ? keys[index] : null;
    }
    return null;
  }

  /// Give one side of a key the acceleration [target] at the key
  /// ([sideForAcceleration]): its influence first, its speed where the
  /// influence cannot reach it. Looked up by id at the moment of the write, as
  /// [_applyKeyFields] does. Hands back the keys it wrote, or null when it wrote
  /// nothing.
  List<BridgeKeyframe>? _applyKeyAcceleration(
      String channelId, int index, bool isOut, double target) {
    for (final channel in widget.channels) {
      if (channel.id != channelId) continue;
      final keys = channel.keys;
      if (index < 0 || index >= keys.length) return null;
      final side =
          sideForAcceleration(keys, index, isOut: isOut, target: target);
      if (side == null) return null;
      final key = keys[index];
      final written = [
        for (var i = 0; i < keys.length; i++)
          if (i == index)
            BridgeKeyframe(
              time: key.time,
              value: key.value,
              interpIn: isOut ? key.interpIn : side,
              interpOut: isOut ? side : key.interpOut,
            )
          else
            keys[i],
      ];
      commitChannelEdits({channel: BridgeScalar.keyframed(written)});
      return written;
    }
    return null;
  }

  /// Write a motion from the key at [index], from what [solve] makes of the
  /// channel's keys. The [between] keys the box's last motion put after this
  /// one go first, so typing again replaces that motion and leaves no keys
  /// behind. Hands back the keys written and how many now sit between, or null
  /// where nothing was written: the end would leave the composition, cross the
  /// key after the next, or go past the parameter's hard range.
  ({List<BridgeKeyframe> keys, int between})? _applyMotion(
      String channelId,
      int index,
      int between,
      double endFrame,
      List<BridgeKeyframe>? Function(List<BridgeKeyframe> keys) solve) {
    if (endFrame > widget.frames) return null;
    for (final channel in widget.channels) {
      if (channel.id != channelId) continue;
      final before = [
        ...channel.keys.take(index + 1),
        ...channel.keys.skip(index + 1 + between),
      ];
      final keys = solve(before);
      if (keys == null) return null;
      if (keys.any((k) => channel.clampToBounds(k.value) != k.value)) {
        return null;
      }
      final hadEnd = index + 1 < before.length;
      final mates = hadEnd
          ? rowMatesRetimed(widget.channels, channel, before[index + 1].time,
              timeOfSubframe(
                  endFrame, widget.fpsNum, widget.fpsDen, channel.on))
          : const <GraphChannel, BridgeScalar>{};
      if (mates == null) return null;
      commitChannelEdits({channel: BridgeScalar.keyframed(keys), ...mates});
      return (
        keys: keys,
        between: keys.length - before.length - (hadEnd ? 0 : 1),
      );
    }
    return null;
  }

  /// From the key at [index], a speed profile ([keysWithSpeedProfile]): up
  /// from rest to [peakSpeed] by the frame [accelEnd], held to [cruiseEnd],
  /// down to rest at [end]. Frames may fall between frames, so each stretch is
  /// exact.
  ({List<BridgeKeyframe> keys, int between})? _applySpeedProfile(
      String channelId, int index, int between,
      {required double peakSpeed,
      required double accelEnd,
      required double cruiseEnd,
      required double end}) {
    final on = _channelOf(channelId)?.on;
    BridgeRational at(double frame) =>
        timeOfSubframe(frame, widget.fpsNum, widget.fpsDen, on);
    return _applyMotion(
        channelId,
        index,
        between,
        end,
        (keys) => keysWithSpeedProfile(keys, index,
            peakSpeed: peakSpeed,
            accelEnd: at(accelEnd),
            cruiseEnd: at(cruiseEnd),
            end: at(end)));
  }

  /// From the key at [index], a stretch of constant [acceleration] from
  /// [startSpeed] to [endValue] at [endFrame]
  /// ([keysWithConstantAcceleration]): the key after it moves to the end, or
  /// one is added. The end may fall between frames, so the parabola is met
  /// exactly.
  ({List<BridgeKeyframe> keys, int between})? _applyConstantAcceleration(
      String channelId, int index, int between,
      {required double startSpeed,
      required double acceleration,
      required double endFrame,
      required double endValue}) =>
      _applyMotion(
          channelId,
          index,
          between,
          endFrame,
          (keys) => keysWithConstantAcceleration(keys, index,
              startSpeed: startSpeed,
              acceleration: acceleration,
              endTime: timeOfSubframe(endFrame, widget.fpsNum, widget.fpsDen,
                  _channelOf(channelId)?.on),
              endValue: endValue));

  /// Write a typed speed, and a typed frame, onto one envelope point.
  ///
  /// Through the two functions a drag commits through ([setEnvelopeSpeed] and
  /// [moveEnvelopePoint]), so a point typed to 37.5 and a point dragged to
  /// 37.5 hold the same keys. Looked up by id at the moment of the write, as
  /// [_applyKeyFields] does.
  void _applySpeedPoint(String channelId, int index,
      {required double percent, required double frame, bool? side}) {
    for (final channel in _channels) {
      if (channel.id != channelId) continue;
      var keys = channel.keys;
      if (index < 0 || index >= keys.length) return;
      if ((_at(channel, keys[index]) - frame).abs() > 1e-9) {
        keys = moveEnvelopePoint(keys, index,
            timeOfSubframe(
                frame, widget.fpsNum, widget.fpsDen, channel.on));
      }
      commitChannelEdits({
        channel: BridgeScalar.keyframed(
            setEnvelopeSpeed(keys, index, percent, isOut: side)),
      });
      return;
    }
  }

  /// One key's speed and influence, typed: the key menu's *Keyframe speed…*
  /// opens the dialogue on it. In the value lens a key is one point with two
  /// sides, so both are offered. In the speed lens the menu was opened on one
  /// dot, which *is* one side ([side]), so that side alone is offered.
  Future<void> _openKeySpeed(GraphChannel channel, int index,
      {bool? side}) async {
    final keys = channel.keys;
    if (index < 0 || index >= keys.length) return;
    var ease = keyEaseOf(keys, index);
    if (side != null) ease = ease.side(isOut: side);
    if (ease.isEmpty) return;
    final asked = await showKeyframeSpeedFrb(
      context: context,
      ease: ease,
      unit: graphChannelUnit(channel),
    );
    if (asked == null || asked.isEmpty) return;
    // A row acts on all that's picked, and typed numbers are new lengths for
    // their handles, so the lengths remembered from the last drag go.
    for (final c in _channels) {
      for (var i = 0; i < c.keys.length; i++) {
        if (widget.selectedKeys.contains('${c.id}#$i')) {
          _forgetHandleLengths(c, i);
        }
      }
    }
    applyKeyEaseToSelection(
        channels: _channels, selectedKeys: widget.selectedKeys, ease: asked);
  }

  /// The readout pill's box: the same numbers in a small popover that writes
  /// each change as it is typed, so the handles follow the numbers live.
  void _openKeyEaseAt(GraphChannel channel, int index, Offset position) {
    final keys = channel.keys;
    if (index < 0 || index >= keys.length) return;
    final ease = keyEaseOf(keys, index);
    if (ease.isEmpty) return;
    final channelId = channel.id;
    showKeyEasePopover(
      context: context,
      position: position + const Offset(0, 12),
      ease: ease,
      unit: graphChannelUnit(channel),
      onApply: (edit) => _applyKeyEase(channelId, index, edit),
    );
  }

  /// Write typed ease numbers onto one key. Looked up by id at the moment of
  /// the write, as [_applyKeyFields] does, because a channel is a snapshot.
  ///
  /// Only the sides with a number in [edit] change, so typing into one side
  /// leaves the other exactly as it was - which is what makes the two handles
  /// independent from here, whatever they were before.
  void _applyKeyEase(String channelId, int index, KeyEase edit) {
    for (final channel in _channels) {
      if (channel.id != channelId) continue;
      final keys = channel.keys;
      if (index < 0 || index >= keys.length) return;
      // A typed number is a new length for the handle: the pixel length
      // remembered from the last drag no longer describes it, and a joined
      // drag that read it would swing the partner back to the old one.
      final key = keys[index];
      _handleLenPx.remove(_handleLenKey(channel, key, true));
      _handleLenPx.remove(_handleLenKey(channel, key, false));
      commitChannelEdits({
        channel: BridgeScalar.keyframed(keysWithEase(keys, index, edit)),
      });
      return;
    }
  }

  /// Delete the selected keys. The last key of a curve leaves a static value
  /// holding what it held.
  void _deleteSelection() {
    final shown = {for (final c in _channels) c.id};
    final wrote =
        deleteKeysFromChannels(channels: widget.channels, selectedKeys: {
      for (final id in widget.selectedKeys)
        if (id.lastIndexOf('#') case final hash
            when hash > 0 && shown.contains(id.substring(0, hash)))
          id,
    }, isEnvelope: isEnvelope);
    if (!wrote) return;
    widget.selectedKeys.clear();
    widget.onSelectionChanged();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;

    // An empty graph is still a graph: the empty range is a real range
    // (`fitValueRange` answers 0..1 for no data), so everything below works
    // with no channels.
    final plot = LayoutBuilder(
      builder: (context, constraints) {
        _shownMemo = {};
        final height = constraints.maxHeight;
        final range = _range();
        _lastRange = range;
        _paneSize = Size(constraints.maxWidth, height);
        _coverKeys(constraints.maxWidth);
        _refitAfterFrame();

        return Listener(
          onPointerDown: _middleDown,
          onPointerMove: _middleMove,
          onPointerUp: _middleUp,
          onPointerCancel: _middleUp,
          // Claimed through the resolver, not handled outright: the pane sits
          // inside the Timeline's horizontal scroll view, which registers for
          // the same wheel event and would *also* act on it — scrolling the
          // curves sideways while this handler zoomed or panned them. The
          // resolver gives one event to exactly one handler, and the innermost
          // registrant (this one) wins.
          onPointerSignal: (event) {
            if (event is! PointerScrollEvent) return;
            GestureBinding.instance.pointerSignalResolver.register(event,
                (resolved) {
              if (resolved is PointerScrollEvent) _wheel(resolved);
            });
          },
          child: SwipeZoom(
            actions: const {
              BridgeWheelAction.zoomTime,
              BridgeWheelAction.zoomValues,
            },
            onStart: _swipeStart,
            onZoom: _swipeZoom,
            child: Stack(
            clipBehavior: Clip.hardEdge,
            children: [
              // Repainted as the Timeline scrolls, not merely as it rebuilds:
              // scrolling moves this pane without rebuilding it, and the value
              // labels are pinned to the viewport, so they have to be redrawn
              // at the new edge. The listener is the scroll controller the
              // Timeline already owns.
              Positioned.fill(
                child: AnimatedBuilder(
                  animation: widget.hScroll ?? const AlwaysStoppedAnimation(0),
                  // Clipped to the pane. The vertical range is frozen while a
                  // drag runs, so a key taken past the top or the bottom would
                  // otherwise be drawn outside the graph and over whatever
                  // sits beside it; the framing catches up when the drag ends.
                  builder: (context, _) => ClipRect(
                    child: CustomPaint(
                      painter: _GraphPainter(zero:t.m.lineStrong,
                        channels: _channels,
                        dashed: [for (final c in _channels) _dashed(c)],
                        shownKeys: [
                          for (final c in _channels)
                            _shownKeys(c, painting: true)
                        ],
                        lens: widget.lens,
                        axis: widget.axis,
                        fps: widget.fps,
                        range: range,
                        palette: t.curve,
                        samples: _samples.visible(
                          _channels,
                          context.read<LumitUiState>().model.heldRevision,
                          widget.axis.frameAtExact(_viewportLeft) / widget.fps,
                          widget.axis.frameAtExact(_viewportLeft +
                              _viewportWidth(constraints.maxWidth)) / widget.fps,
                          _viewportWidth(constraints.maxWidth),
                          widget.fps,
                        ),
                        grid: t.hairline,
                        // The axis numbers are numbers, so they are set in the
                        // mono face at 9, the smallest type the editor uses.
                        // Hanken at 10 read as body text ruling the graph.
                        label: t.mono.copyWith(fontSize: 9, color: t.textMuted),
                        viewportLeft: _viewportLeft,
                        scroll: widget.hScroll,
                        viewportWidth: _viewportWidth(constraints.maxWidth),
                        vegas: widget.vegas,
                        lit: _litCurve,
                        guides: {
                          for (final c in _channels)
                            if (_guideOf(c) case final speed?) speed,
                        },
                        guideLabel:
                            t.small.copyWith(color: t.textMuted, shadows: [
                          for (final blur in const [2.0, 4.0])
                            Shadow(color: t.surface1, blurRadius: blur),
                        ]),
                        caughtGuide: switch (_handleDrag) {
                          final drag?
                              when drag.dotOnly &&
                                  drag.speed == _guideOf(drag.channel) =>
                            drag.speed,
                          _ => null,
                        },
                        caughtColour: t.textPrimary,
                      ),
                    ),
                  ),
                ),
              ),
              if (widget.lens != GraphLens.value)
                Positioned.fill(
                  child: IgnorePointer(
                    child: AnimatedBuilder(
                      animation:
                          widget.hScroll ?? const AlwaysStoppedAnimation(0),
                      builder: (context, _) => ClipRect(
                        child: CustomPaint(
                          key: const ValueKey<String>('graph-lens-guides'),
                          painter:
                              _guidesPainter(t, range, constraints.maxWidth),
                        ),
                      ),
                    ),
                  ),
                ),
              if (_channels.isNotEmpty)
                Positioned.fill(
                  child: IgnorePointer(
                    child: _PinToViewport(
                      controller: widget.hScroll,
                      child: CustomPaint(
                        key: const ValueKey<String>('graph-gutter'),
                        painter: _GutterPainter(
                          range: range,
                          label: t.mono
                              .copyWith(fontSize: 9, color: t.textDisabled),
                          fill: t.m.sunk.withValues(alpha: 0.85),
                          unit: _axisUnit,
                        ),
                      ),
                    ),
                  ),
                ),
              Positioned.fill(
                child: GestureDetector(
                  key: const ValueKey('graph-plot'),
                  behavior: HitTestBehavior.translucent,
                  onSecondaryTapDown: (d) => _showPaneMenu(d, range, height),
                  child: MarqueeSelect(
                    key: const ValueKey('graph-marquee'),
                    selected: () => widget.selectedKeys,
                    hits: (rect) {
                      _near = widget.axis.frameAtExact(rect.center.dx);
                      return _keysIn(rect, range, height);
                    },
                    onSelect: (ids) {
                      widget.selectedKeys..clear()..addAll(ids);
                      widget.onSelectionChanged();
                    },
                    onTapAt: (local) => _tapPane(local, range, height),
                    onClear: () {},
                    claim: (local) => _claimCentre(local, range, height),
                    onClaimedMove: _moveCentre,
                    onClaimedEnd: _commitCentreDrag,
                  ),
                ),
              ),
              // Over the live pane rather than instead of it, so the grid and
              // the axis stay readable behind the invitation to fill them.
              // Held to the view rather than to the start of time, since the
              // canvas is as wide as the comp.
              Positioned.fill(
                child: _PinToViewport(
                  controller: widget.hScroll,
                  child: Stack(children: _pinned(t, height)),
                ),
              ),
              // The selection transform box (§6.2). Above the marquee, so its
              // edges take their own drags; **below** the keys and handles,
              // so a key sitting at an extreme of the box keeps every gesture
              // it answers everywhere else (P5).
              ..._transformBox(t, range, height, constraints.maxWidth),
              // The tangent handles (or speed influence handles), above the
              // marquee so they win their own gestures.
              Positioned.fill(
                child: IgnorePointer(
                  child: CustomPaint(
                    key: const ValueKey<String>('graph-handle-lines'),
                    painter: _HandlesPainter(
                      state: this,
                      range: range,
                      height: height,
                      // `text_primary`, the colour of everything selected —
                      // never the accent, and never `warning`, which has no
                      // job on this pane (§6.1).
                      colour: t.textPrimary,
                    ),
                  ),
                ),
              ),
              // Which of the two wins where they overlap depends on the lens,
              // and they *do* overlap: a handle's reach is a fraction of the
              // gap to the next key, so on a long composition it sits within
              // a few pixels of its own key.
              //
              // Value lens: the handle is on top. It is the finer gesture, the
              // key is grabbable everywhere else along the curve, and a miss
              // that drops the selection also takes the handles away.
              // Speed lens: the dot is on top — it is the keyframe itself, and
              // its influence bar runs out sideways from underneath it.
              Positioned.fill(
                child: Stack(
                  clipBehavior: Clip.none,
                  children: [
                    if (widget.otherKeys.isNotEmpty)
                      ..._otherKeyRings(t, range, height),
                    ..._valueHint(range, height, constraints.maxWidth),
                  ],
                ),
              ),
              if (widget.lens == GraphLens.value) ...[
                _keyHandleLayer(t, range, height),
                ..._tangentHandles(range, height),
              ] else ...[
                ..._tangentHandles(range, height),
                _keyHandleLayer(t, range, height),
              ],
              ..._snapCapture(t),
              ..._speedHint(range, height),
            ],
          ),
          ),
        );
      },
    );
    return MouseRegion(
      opaque: false,
      onHover: (event) => _nearCurveList.value =
          _overCurveList(event.position, within: _listClearance),
      onExit: (_) => _nearCurveList.value = false,
      child: plot,
    );
  }

  /// What stays put as the Timeline scrolls: the list of curves, or with no
  /// curves the one short thing the plot has to say.
  ///
  /// Laid out at the viewport's size, from its left edge ([_PinToViewport]).
  List<Widget> _pinned(LumitTheme t, double height) {
    if (widget.channels.isEmpty) {
      return [
        Positioned(
          left: 0,
          right: 0,
          top: 0,
          bottom: 0,
          child: IgnorePointer(
            child: Center(
              child: Text(l10n.graphEditorEmpty,
                  key: const ValueKey('graph-empty'),
                  style: t.small.copyWith(color: t.textMuted)),
            ),
          ),
        ),
      ];
    }
    final playhead = widget.playhead;
    return [
      Positioned(
        left: 8,
        top: 8,
        bottom: 8,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (playhead != null && widget.lens == GraphLens.acceleration) ...[
              IgnorePointer(
                child: AnimatedBuilder(
                  animation: playhead,
                  builder: (context, _) => GraphLensReadout(
                    key: const ValueKey<String>('graph-lens-readout'),
                    channels: widget.channels,
                    shownKeys: [
                      for (final c in widget.channels)
                        _shownKeys(c, painting: true)
                    ],
                    envelope: [for (final c in widget.channels) isEnvelope(c)],
                    fps: widget.fps,
                    frame: playhead.value,
                    palette: t.curve,
                    style: t.mono.copyWith(fontSize: 10, color: t.textPrimary),
                    ground: t.surface0.withValues(alpha: 0.8),
                  ),
                ),
              ),
              const SizedBox(height: 4),
            ],
            Flexible(
              child: GraphCurveList(
                key: _curveList,
                near: _nearCurveList,
                clear: _keyDrag != null ||
                    _boxDrag != null ||
                    _handleDrag != null ||
                    _centreDrag != null,
                channels: widget.channels,
                dashed: _dashed,
                lit: _litCurve,
                maxHeight: height - 16,
                onHover: (id) => setState(() => _litCurve = id),
                onToggle: (c) {
                  final hidden = hiddenCurves.value;
                  _setHidden(hidden.contains(c.id)
                      ? ({...hidden}..remove(c.id))
                      : {...hidden, c.id});
                },
                onSolo: _solo,
                onMenu: _showCurveListMenu,
              ),
            ),
          ],
        ),
      ),
    ];
  }

  /// The capture line: where a key drag's snap has taken it, drawn full height
  /// while the target holds the drag (docs/07 §4.5) and gone on release.
  List<Widget> _snapCapture(LumitTheme t) {
    final drag = _keyDrag;
    if (drag == null || widget.lens != GraphLens.value) return const [];
    final caught = _snappedKeyTravel(drag).caught;
    if (caught == null) return const [];
    return [
      Positioned(
        key: const ValueKey<String>('graph-snap-caught'),
        left: widget.axis.xOf(caught.frame) - 0.5,
        top: 0,
        bottom: 0,
        width: 1,
        child: IgnorePointer(child: ColoredBox(color: t.m.accentLine)),
      ),
    ];
  }

  /// The speed an envelope point's drag is asking for, in the pill every
  /// drag here carries: whole per cent, or to a decimal place while `Ctrl`
  /// has the drag fine.
  ///
  /// The other dots' drags carry one too, in the property's unit per second, or
  /// per second squared for an acceleration.
  List<Widget> _speedHint((double, double) range, double height) {
    final drag = _handleDrag;
    final accelerating = widget.lens == GraphLens.acceleration;
    if (drag == null || !drag.dotOnly) return const [];
    final point = _keyPoint(drag.channel, drag.index, range, height,
        isOut: drag.isOut);
    final acceleration = sideAccelerationAtKey(
        _shownKeys(drag.channel), drag.index,
        isOut: drag.isOut);
    final unit = graphChannelUnit(drag.channel) ?? '';
    return [
      Positioned(
        key: const ValueKey<String>('graph-speed-hint'),
        left: point.dx + 8,
        top: point.dy + 6,
        child: HintPill(
            text: accelerating
                ? '${graphNumberText(acceleration)} '
                    '${l10n.unitPerSecondSquared(unit)}'
                : isEnvelope(drag.channel)
                    ? '${speedText(drag.shownSpeed, fine: drag.fine)}'
                        '${l10n.unitSymbolPercent}'
                    : '${graphNumberText(drag.shownSpeed)} '
                        '${l10n.unitPerSecond(unit)}'),
      ),
    ];
  }

  /// The drawing's **value hint pill**, riding beside the one key in hand:
  /// `f<frame> · <value> · <in> / <out> %` (§6.2).
  ///
  /// Drawn from the selection, so it is transient by construction: it arrives
  /// with the key being worked on, follows a drag live — the key it reads is
  /// the *shown* key, travel and all — and leaves when the selection does (P1).
  /// One key only: with a block in hand the block's own badge is the readout.
  List<Widget> _valueHint(
      (double, double) range, double height, double paneWidth) {
    if (widget.selectedKeys.length != 1) return const [];
    final id = widget.selectedKeys.first;
    final hash = id.lastIndexOf('#');
    if (hash < 0) return const [];
    final index = int.tryParse(id.substring(hash + 1));
    if (index == null) return const [];
    final channelId = id.substring(0, hash);
    for (final channel in _channels) {
      if (channel.id != channelId) continue;
      // An envelope point has its own box. This pill's ease box would write
      // curved sides, and an envelope's are always the chord.
      if (isEnvelope(channel)) return const [];
      final keys = _shownKeys(channel);
      if (index < 0 || index >= keys.length) return const [];
      final key = keys[index];
      final point = _keyPoint(channel, index, range, height, isOut: true);
      final value = key.value;
      // Room for the pill beside the key, or on its other side where the key
      // has run out of pane — a readout clipped by the edge is no readout.
      const width = 96.0;
      final left = point.dx + 8 + width > paneWidth
          ? point.dx - 8 - width
          : point.dx + 8;
      return [
        Positioned(
          key: const ValueKey<String>('graph-value-hint'),
          left: left,
          top: point.dy + 6,
          child: HintPill(
            text: widget.lens == GraphLens.value
                ? l10n.graphKeyHint(
                    (_at(channel, key) + 1e-6).floor(),
                    graphNumberText(value),
                    (sideInfluence(key.interpIn) * 100).round(),
                    (sideInfluence(key.interpOut) * 100).round(),
                  )
                : l10n.graphKeyFrame((_at(channel, key) + 1e-6).floor()),
            onTap: (at) => widget.lens == GraphLens.acceleration
                ? _openKeyFields(channel, index, at)
                : _openKeyEaseAt(channel, index, at),
          ),
        ),
      ];
    }
    return const [];
  }

  /// A ring round each key someone else in a shared project has selected,
  /// in their colour. Under the key glyphs, and never in the pointer's way.
  List<Widget> _otherKeyRings(
      LumitTheme t, (double, double) range, double height) {
    final out = <Widget>[];
    for (final channel in _channels) {
      for (final i in _keyIndices(channel)) {
        final colours = widget.otherKeys['${channel.id}#$i'];
        if (colours == null) continue;
        final point = _keyPoint(channel, i, range, height, isOut: true);
        for (var held = 0; held < colours.length; held++) {
          final ring = _keyGrab + 2 + 6.0 * held;
          out.add(Positioned(
            key: ValueKey<String>('graph-share-key-${channel.id}#$i-$held'),
            left: point.dx - ring / 2,
            top: point.dy - ring / 2,
            width: ring,
            height: ring,
            child: IgnorePointer(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  border: Border.all(
                      color: t.personColour(colours[held]), width: 1.5),
                ),
              ),
            ),
          ));
        }
      }
    }
    return out;
  }

  Widget _keyHandleLayer(
          LumitTheme t, (double, double) range, double height) =>
      Positioned.fill(
        child: _ViewportBand(
          controller: widget.hScroll,
          builder: (context) => Stack(children: _keyHandles(t, range, height)),
        ),
      );

  bool _overCurveList(Offset at, {double within = 0}) {
    final box = _curveList.currentContext?.findRenderObject();
    return box is RenderBox &&
        (Offset.zero & box.size)
            .inflate(within)
            .contains(box.globalToLocal(at));
  }

  List<Widget> _keyHandles(
      LumitTheme t, (double, double) range, double height) {
    final out = <Widget>[];
    _shownMemo ??= {};
    final width = _viewportWidth(_paneSize.width);
    final left = _viewportLeft - width;
    final right = _viewportLeft + width * 2;
    for (final channel in _channels) {
      final keys = channel.keys;
      final preview = _shownKeys(channel);
      for (final i in _keyIndices(channel)) {
        final id = '${channel.id}#$i';
        final chosen = widget.selectedKeys.contains(id);
        // One point per key, unless its two sides are apart: then a half for
        // each, left for the side arriving and right for the side leaving, so
        // either can be caught when they stand at the same height.
        final apart = widget.lens != GraphLens.value && _apart(channel, i);
        final sides = apart
            ? const [false, true]
            : [
                widget.lens == GraphLens.value ||
                    isEnvelope(channel) ||
                    spanShapes(keys, i) ||
                    !spanShapes(keys, i - 1)
              ];
        final key = i < preview.length ? preview[i] : keys[i];
        final places = channel.placesOf(key, widget.fps);
        if (_grabbed case (final held, final slot) when held == id) {
          final at = _at(channel, key);
          for (var nth = places.length; nth <= slot; nth++) {
            places.add(KeyPlace(i, at, at, shown: true, nth: nth));
          }
        }
        for (final (place, isOut) in [
          for (final p in places)
            for (final side in sides) (p, side),
        ]) {
          final nth = place.nth == 0 ? '' : '@${place.nth}';
          final point = _keyPoint(channel, i, range, height,
              isOut: isOut, near: place.frame,preview:preview);
          if (!chosen && (point.dx < left || point.dx > right)) continue;
          final glyph = chosen ? _selectedKeyGlyph : _keyGlyph;
          final backwards = widget.lens != GraphLens.value &&
              slopeOn(channel.on, place.frame) < 0;
          final onRight = isOut != backwards;
          // Up to halfway to whatever else can be caught at this height.
          double reach(bool out) {
            final most = apart ? _keyGrab : _keyGrab / 2;
            if (widget.lens == GraphLens.value) return most;
            final beside = out ? i + 1 : i - 1;
            final end = _showsHandle(channel, i, out)
                ? _handleEndpointFor(channel, preview, i, out)
                : null;
            var free = 2 * most;
            for (final other in [
              if (beside >= 0 && beside < preview.length)
                _keyPoint(channel, beside, range, height,
                    isOut: !out, near: place.frame),
              if (end != null)
                Offset(_xOfSeconds(channel, end.$1, place.frame), point.dy),
            ]) {
              if ((other.dy - point.dy).abs() < _keyGrab) {
                free = math.min(free, (other.dx - point.dx).abs());
              }
            }
            return (free / 2).clamp(glyph / 2, most);
          }

          final before = apart && onRight ? 0.0 : reach(backwards);
          final after = apart && !onRight ? 0.0 : reach(!backwards);
          out.add(Positioned(
            key: ValueKey<String>('graph-key-at-$id-$isOut$nth'),
            left: point.dx - before,
            top: point.dy - _keyGrab / 2,
            child: GestureDetector(
              key: ValueKey<String>(widget.lens == GraphLens.value
                  ? 'graph-key-$id$nth'
                  : 'graph-key-$id-${isOut ? 'out' : 'in'}$nth'),
              behavior: HitTestBehavior.opaque,
              // `Alt`-click lifts the key. A plain click selects, with the Pen
              // armed too: the Pen is usually in hand for drawing in the
              // Viewer, and a click on a key there must not delete it.
              onTapUp: (d) {
                _near = place.frame;
                if (staggerKeysHeld()) {
                  _keyTapId = null;
                  if (!widget.selectedKeys.contains(id)) {
                    widget.selectedKeys.clear();
                    _selectKey(id);
                  }
                  KeyHoldScope.toggleIn(context);
                  return;
                }
                if (altActuallyHeld()) {
                  _keyTapId = null;
                  final off =
                      d.localPosition - Offset(before, _keyGrab / 2);
                  if (off.distance > 5 && _overCurveList(d.globalPosition)) {
                    return;
                  }
                  _removeKey(channel, i);
                  return;
                }
                // **Double-click opens the numeric fields** (docs/07 §5.3):
                // the same key twice inside the double-tap window, counted by
                // timestamps so the first click still selects at once.
                final again = _keyTap.tap() && _keyTapId == id;
                _keyTapId = id;
                if (again) {
                  _keyTapId = null;
                  // A speed point goes back to 100%, as Vegas has it; its
                  // exact speed is typed from the right-click menu.
                  if (isEnvelope(channel)) {
                    _applySpeedPoint(channel.id, i,
                        percent: 100,
                        frame: _at(channel, channel.keys[i]),
                        side: apart ? isOut : null);
                    return;
                  }
                  _openKeyFields(channel, i, d.globalPosition);
                  return;
                }
                _selectKey(id,
                    toggle: ctrlHeld());
              },
              onSecondaryTapDown: (d) {
                _near = place.frame;
                _showKeyMenu(channel, i, d.globalPosition,
                    side: widget.lens == GraphLens.value ? null : isOut);
              },
              supportedDevices: dragDevices,
              dragStartBehavior: DragStartBehavior.down,
              onPanStart: (d) {
                _near = place.frame;
                _grabbed = (id, place.nth);
                if (widget.lens == GraphLens.value) {
                  _startKeyDrag(id);
                } else {
                  // It selects on release: changing the selection mid-gesture
                  // rebuilds the handles out from under the recogniser and the
                  // drag dies on its first move. The half pressed is the one
                  // that goes if the drag parts them.
                  final half = !apart && _hasOther(channel, i, isOut)
                      ? (d.localPosition.dx >= before) != backwards
                      : isOut;
                  _lift = _keyGrab / 2 - d.localPosition.dy;
                  _startHandleDrag(channel, i, half, true, range, height);
                }
              },
              onPanUpdate: (d) {
                if (widget.lens == GraphLens.value) {
                  setState(() {
                    _keyDrag
                      ?..rawDx += d.delta.dx
                      ..rawDy += d.delta.dy;
                  });
                  final drag = _keyDrag;
                  if (drag != null) {
                    _previewDrag(_keyDragEdits(drag, range, height).$1);
                  }
                } else {
                  final box = context.findRenderObject();
                  if (box is RenderBox) {
                    _updateHandleDrag(
                        box.globalToLocal(d.globalPosition) + Offset(0, _lift),
                        range,
                        height,
                        dx: d.delta.dx,
                        dy: d.delta.dy);
                  }
                }
              },
              onPanEnd: (_) {
                _grabbed = null;
                if (widget.lens == GraphLens.value) {
                  _commitKeyDrag(range, height);
                } else {
                  _commitHandleDrag();
                }
              },
              onPanCancel: () {
                _grabbed = null;
                _endPreview();
                setState(() {
                  _keyDrag = null;
                  _handleDrag = null;
                  _frozen = null;
                });
              },
              // The glyph is small; its target is not (see [_keyGrab]).
              //
              // **No cursor of its own**: crossing a curve full of keys would
              // make it flicker. The *drag* cursors stay, because those are
              // gestures with one direction to promise.
              child: SizedBox(
                width: before + after,
                height: _keyGrab,
                child: TweenAnimationBuilder<double>(
                  tween: Tween(end: chosen ? 1.0 : 0.0),
                  duration: ThemeScope.of(context).motion.mark.duration,
                  curve: ThemeScope.of(context).motion.mark.curve,
                  builder: (_, amount, __) {
                    final mark =
                        _keyGlyph + (_selectedKeyGlyph - _keyGlyph) * amount;
                    final wide = mark * (apart ? _halfGrows / 2 : 1);
                    final tall = mark * (apart ? _halfGrows : 1);
                    return Stack(clipBehavior: Clip.none, children: [
                      Positioned(
                        left: !apart
                            ? before - wide / 2
                            : onRight
                                ? 0
                                : before - wide,
                        top: (_keyGrab - tall) / 2,
                        width: wide,
                        height: tall,
                        child: CustomPaint(
                          painter: KeyGlyphPainter(
                            key_: keys[i],
                            // Selected is `text_primary` — the one colour
                            // selection speaks in. Not the accent: its jobs are
                            // the playhead, the one filled button and the active
                            // tab tick, and nothing else.
                            colour: Color.lerp(t.animated, t.textPrimary, amount)!
                                .withValues(alpha: place.shown ? null : 0.35),
                            speedDot: widget.lens != GraphLens.value,
                            isOut: apart ? onRight : null,
                          ),
                        ),
                      ),
                    ]);
                  },
                ),
              ),
            ),
          ));
        }
      }
    }
    return out;
  }

  /// The draggable tangent endpoints for selected keys, and for the sides of
  /// their neighbours that face them.
  List<Widget> _tangentHandles((double, double) range, double height) {
    final out = <Widget>[];
    for (final channel in _channels) {
      final keys = _shownKeys(channel);
      for (final i in _keyIndices(channel)) {
        if (i >= keys.length) continue;
        for (final isOut in const [true, false]) {
          if (!_showsHandle(channel, i, isOut)) continue;
          final e = _handleEndpointFor(channel, keys, i, isOut);
          if (e == null) continue;
          final point = Offset(
            _xOfSeconds(channel, e.$1, _at(channel, keys[i])),
            _yOf(e.$2, range, height),
          );
          // A handle's reach is a fraction of the gap to the next key, so on a
          // long composition both handles sit a few pixels from their key —
          // and from each other. A fixed target would make which one you get a
          // coin toss, so it never grows past the reach itself: the two stay
          // tellable apart however tight the curve, and the key underneath
          // keeps whatever is left.
          final reach =
              (point -
                      _keyPoint(channel, i, range, height,
                          isOut: widget.lens == GraphLens.value || isOut))
                  .distance;
          final grab = reach.clamp(9.0, _handleGrab);
          out.add(Positioned(
            left: point.dx - grab / 2,
            top: point.dy - grab / 2,
            child: GestureDetector(
              key: ValueKey<String>(
                  'graph-handle-${channel.id}#$i-${isOut ? 'out' : 'in'}'),
              behavior: HitTestBehavior.opaque,
              supportedDevices: dragDevices,
              onSecondaryTapDown: (d) =>
                  _showHandleMenu(channel, i, isOut, d.globalPosition),
              onPanStart: (_) =>
                  _startHandleDrag(channel, i, isOut, false, range, height),
              onPanUpdate: (d) {
                final box = context.findRenderObject();
                if (box is RenderBox) {
                  _updateHandleDrag(
                      box.globalToLocal(d.globalPosition), range, height);
                }
              },
              onPanEnd: (_) => _commitHandleDrag(),
              onPanCancel: () {
                _endPreview();
                setState(() {
                  _handleDrag = null;
                  _frozen = null;
                });
              },
              // A generous target around a small dot: a handle that takes two
              // attempts to grab loses the keyframe's selection on the miss.
              child: HandleRing(size: grab),
            ),
          ));
        }
      }
    }
    return out;
  }

  /// A selected key's handle endpoint in (seconds, y-value) for the current
  /// lens, or null where the side has no span to reach into.
  (double, double)? _handleEndpointFor(
      GraphChannel channel, List<BridgeKeyframe> keys, int index, bool isOut) {
    final nb = _neighbour(keys, index, isOut);
    if (nb == null) return null;
    if (spanIsDynamic(keys, index, isOut: isOut)) return null;
    final key = keys[index];
    final side = isOut ? key.interpOut : key.interpIn;
    if (widget.lens == GraphLens.value) {
      // Handles belong to eased sides; a linear side has none to show. An
      // automatic side has one — its neighbours simply choose where it points,
      // and dragging it is how the side is taken back to Free.
      if (side is! BridgeSideInterp_Bezier && side is! BridgeSideInterp_Auto) {
        return null;
      }
      final e = handleEndpoint(
        keyTime: rationalSeconds(key.time),
        keyValue: key.value,
        neighbourTime: rationalSeconds(nb.time),
        isOut: isOut,
        speed: sideSpeedAtKey(keys, index, isOut: isOut),
        influence: sideInfluence(side),
      );
      return (e.time, e.value);
    }
    final span = isOut ? index : index - 1;
    if (keys[span].interpOut is BridgeSideInterp_Hold) return null;
    final keyTime = rationalSeconds(key.time);
    final dt = (rationalSeconds(nb.time) - keyTime).abs();
    if (isEnvelope(channel)) {
      final curve = envelopeCurves(keys)[span];
      if (curve == SpeedCurve.hold) return null;
      final point = _envelopeSpeed(keys, index, isOut);
      final end = envelopeHandleSpeed(keys, index, isOut: isOut);
      final (lo, hi) = _range();
      final shown = end == end.clamp(lo, hi) || point != point.clamp(lo, hi)
          ? 1.0
          : (end.clamp(lo, hi) - point) / (end - point);
      final reach = (isOut ? curve.out : -curve.into) * dt * shown;
      return (keyTime + reach, point + (end - point) * shown);
    }
    final y = widget.lens == GraphLens.acceleration
        ? sideAccelerationAtKey(keys, index, isOut: isOut)
        : sideSpeedAtKey(keys, index, isOut: isOut);
    final reach = sideInfluence(side) * dt;
    return (isOut ? keyTime + reach : keyTime - reach, y);
  }
}

/// How wide the **value gutter** is: the drawing's 34px strip down the right
/// of the graph, on a translucent ground, where every value label lives
/// (§12A.2 — "value labels live in a fixed right-hand gutter, never on the
/// curve").
const double graphGutterWidth = 34;

/// The grid, the value-axis labels, and every channel's curve.
class _GraphPainter extends CustomPainter {
  final List<GraphChannel> channels;

  final List<bool> dashed;
  final List<List<BridgeKeyframe>> shownKeys;
  final GraphLens lens;
  final TimelineAxis axis;
  final double fps;

  final (double, double) range;

  final List<Color> palette;
  final Color grid;
  final Color zero;
  final TextStyle label;
  final GraphSamples samples;

  /// Where the viewport's left edge sits in the canvas's own coordinates.
  ///
  /// The pane is as wide as the whole comp and lives inside the Timeline's
  /// horizontal scroll view, so canvas x 0 is the *start of time*, not the
  /// left of the window. The value labels were painted there and scrolled out
  /// of sight the moment the Timeline moved, leaving the grid lines with
  /// nothing naming them. Painting at the viewport's edge keeps the axis
  /// readable wherever the view is and at whatever zoom.
  final double viewportLeft;

  final ScrollController? scroll;

  double get _left => scroll != null &&
          scroll!.hasClients &&
          scroll!.position.hasPixels
      ? scroll!.offset
      : viewportLeft;

  final double viewportWidth;

  /// Whether Retime channels draw as the Vegas envelope — which puts
  /// their curve on the axis in **per cent** rather than in source seconds per
  /// second, so it lands on the points drawn over it.
  final bool vegas;

  /// The speeds, in per cent, at which the envelopes on show play every frame
  /// of their footage once, and the face their guide is named in.
  final Set<double> guides;
  final TextStyle? guideLabel;

  final double? caughtGuide;
  final Color? caughtColour;

  final String? lit;

  const _GraphPainter({
    required this.channels,
    required this.dashed,
    required this.shownKeys,
    required this.lens,
    required this.axis,
    required this.fps,
    required this.range,
    required this.palette,
    required this.grid,
    required this.zero,
    required this.label,
    required this.samples,
    required this.viewportLeft,
    this.scroll,
    required this.viewportWidth,
    this.vegas = false,
    this.guides = const {},
    this.guideLabel,
    this.caughtGuide,
    this.caughtColour,
    this.lit,
  });

  double _yOf(double v, (double, double) range, Size size) {
    final (lo, hi) = range;
    final span = (hi - lo).abs() < 1e-12 ? 1.0 : hi - lo;
    return size.height - (v - lo) / span * size.height;
  }

  @override
  void paint(Canvas canvas, Size size) {
    final bounds = canvas.getLocalClipBounds().intersect(Offset.zero & size);
    if (bounds.isEmpty) return;
    final left = math.max(bounds.left, viewportLeft - viewportWidth);
    final right = math.min(bounds.right, viewportLeft + 2 * viewportWidth);
    if (right <= left) return;
    if (channels.isNotEmpty) _paintGrid(canvas, size);
    _paintGuides(canvas, size);
    final f = fps <= 0 ? 1.0 : fps;
    const step = 2.5;
    double onStep(double from) =>
        from < left ? from + ((left - from) / step).floor() * step : from;
    for (var c = 0; c < channels.length; c++) {
      final channel = channels[c];
      final keys = shownKeys[c];
      // A Retime drawn as the Vegas envelope reads in per cent, so its curve
      // is scaled onto the same axis as its points.
      final envelope = vegas && channel.retime && lens == GraphLens.speed;
      final chLens =
          channel.isPath && lens == GraphLens.value ? GraphLens.speed : lens;
      final colour = palette[channel.colourIndex % palette.length];
      final paint = Paint()
        ..color = lit == null || lit == channel.id
            ? colour
            : colour.withValues(alpha: 0.35)
        ..strokeWidth = lit == channel.id ? 2 : 1.5
        ..style = PaintingStyle.stroke;

      final read = samples.curve(channel, keys, chLens, envelope: envelope);
      if (read == null) continue;
      if (!channel.needsSamples && !channel.followsRetime && keys.length < 2) {
        final value = keys.isEmpty ? channel.staticValue : keys.first.value;
        final y = _yOf(chLens == GraphLens.value ? value : 0, range, size);
        _flat(canvas, y, size, paint, dashed[c]);
        continue;
      }

      final clock = clockIn(channel.on);
      double secondsAt(double x) {
        final at = axis.frameAtExact(x);
        return (clock?.ownAt(at) ?? at) / f;
      }

      final path = Path();
      var first = true;
      final limited = envelope && keys.isNotEmpty && clock == null;
      final from =
          limited ? math.max(left, axis.xOf(keyFrame(keys.first, f))) : left;
      final to =
          limited ? math.min(right, axis.xOf(keyFrame(keys.last, f))) : right;
      final turns = [
        if (chLens != GraphLens.value && !channel.needsSamples)
          for (var i = 0; i < keys.length; i++)
            for (final place in channel.placesOf(keys[i], f))
              if (axis.xOf(place.frame) case final at
                  when place.shown && at >= left && at <= right)
                (at, i),
      ]..sort((a, b) => a.$1.compareTo(b.$1));
      var next = 0;
      void turn() {
        final (at, i) = turns[next++];
        final backwards = secondsAt(at + 0.5) < secondsAt(at - 0.5);
        double y(bool isOut) {
          final end = envelope && (i == 0 || i == keys.length - 1);
          final side = end ? i == 0 : isOut;
          return _yOf(
              chLens == GraphLens.acceleration
                  ? sideAccelerationAtKey(keys, i, isOut: side)
                  : sideSpeedAtKey(keys, i, isOut: side) *
                      (envelope ? 100 : 1),
              range,
              size);
        }

        first || dashed[c]
            ? path.moveTo(at, y(backwards))
            : path.lineTo(at, y(backwards));
        path.lineTo(at, y(!backwards));
        first = false;
      }

      for (var x = from; x <= to; x += step) {
        while (next < turns.length && turns[next].$1 <= x + 1e-3) {
          turn();
        }
        if (next > 0 && x - turns[next - 1].$1 < 1e-3) continue;
        final seconds = secondsAt(x);
        if (envelope &&
            clock != null &&
            keys.isNotEmpty &&
            (seconds < rationalSeconds(keys.first.time) ||
                seconds > rationalSeconds(keys.last.time))) {
          first = true;
          continue;
        }
        final point = Offset(x, _yOf(read(seconds), range, size));
        if (first || (dashed[c] && (x / 6).floor().isOdd)) {
          path.moveTo(x, point.dy);
          first = false;
        } else {
          path.lineTo(x, point.dy);
        }
      }
      while (!first && next < turns.length) {
        turn();
      }
      canvas.drawPath(path, paint);

      // A Stagger's Amount: every unit's own copy of the curve, a delay
      // later, faint, so the spread of the cascade can be seen.
      if (chLens == GraphLens.value && channel.staggerCopies.isNotEmpty) {
        final faint = Paint()
          ..color = paint.color.withValues(alpha: 0.18)
          ..strokeWidth = 1
          ..style = PaintingStyle.stroke;
        for (final later in channel.staggerCopies) {
          final copy = Path();
          var start = true;
          for (var x = onStep(0); x <= right; x += step) {
            final seconds = secondsAt(x) - later;
            final y = _yOf(read(seconds), range, size);
            start ? copy.moveTo(x, y) : copy.lineTo(x, y);
            start = false;
          }
          canvas.drawPath(copy, faint);
        }
      }
    }
  }

  /// A flat line at [y], dashed over the view alone when [dash] is set, since
  /// the canvas is as wide as the comp.
  void _flat(Canvas canvas, double y, Size size, Paint paint, bool dash) {
    if (!dash) {
      canvas.drawLine(Offset(0, y), Offset(size.width, y), paint);
      return;
    }
    final right = _left + viewportWidth;
    for (var x = (_left / 12).floor() * 12.0; x < right; x += 12) {
      canvas.drawLine(Offset(x, y), Offset(x + 6, y), paint);
    }
  }

  /// Blender's grid (`view2d_draw.cc`): major lines at [gridSteps]' step on
  /// both axes — values from a base of ten, frames from the frame rate — and
  /// fainter minor lines between them where there is room. Only what is on
  /// screen is ruled: the canvas is as wide as the comp.
  void _paintGrid(Canvas canvas, Size size) {
    final major = Paint()
      ..color = grid
      ..strokeWidth = 1;
    final minor = Paint()
      ..color = grid.withValues(alpha: grid.a * 0.45)
      ..strokeWidth = 1;
    // A viewport either side as well: the offset this is drawn at can be a
    // frame behind a zoom, and the edges must not show unruled ground.
    final left = (_left - viewportWidth).clamp(0.0, size.width);
    final right =
        (_left + viewportWidth * 2).clamp(0.0, size.width).toDouble();

    final (lo, hi) = range;
    final span = (hi - lo).abs() < 1e-12 ? 1.0 : hi - lo;
    final (vMajor, vMinor) = gridSteps(span, size.height, 10);
    if (vMinor != null) {
      for (final v in gridLines(lo, hi, vMinor)) {
        final y = _yOf(v, range, size);
        canvas.drawLine(Offset(left, y), Offset(right, y), minor);
      }
    }
    for (final v in gridLines(lo, hi, vMajor)) {
      final y = _yOf(v, range, size);
      canvas.drawLine(Offset(left, y), Offset(right, y), major);
    }
    if (lo < 0 && hi > 0) {
      final y = _yOf(0, range, size);
      canvas.drawLine(
          Offset(left, y),
          Offset(right, y),
          Paint()
            ..color = zero
            ..strokeWidth = 1);
    }

    final perFrame = axis.xOf(1) - axis.xOf(0);
    if (perFrame <= 0) return;
    final first = axis.frameAtExact(left), last = axis.frameAtExact(right);
    final (fMajor, fMinor) =
        gridSteps(last - first, perFrame * (last - first), fps.roundToDouble());
    // Blender rules no minor frame lines under a one-frame step.
    if (fMinor != null && fMajor > 1) {
      for (final f in gridLines(first, last, fMinor)) {
        final x = axis.xOf(f);
        canvas.drawLine(Offset(x, 0), Offset(x, size.height), minor);
      }
    }
    for (final f in gridLines(first, last, fMajor)) {
      final x = axis.xOf(f);
      canvas.drawLine(Offset(x, 0), Offset(x, size.height), major);
    }
  }

  /// The every-frame guide: a faint dashed line across the view at the speed
  /// that shows every source frame once, named at the view's left edge. The
  /// sequence view's envelope draws the same one.
  ///
  /// Only across what is on screen. The canvas is as wide as the comp, and
  /// dashing all of it would be thousands of strokes nobody sees. The dashes
  /// are counted from the start of time, so they stand still under a scroll.
  void _paintGuides(Canvas canvas, Size size) {
    final faint = (guideLabel?.color ?? grid).withValues(alpha: 0.7);
    final paint = Paint()..strokeWidth = 1;
    for (final speed in guides) {
      final y = _yOf(speed, range, size);
      if (y < 0 || y > size.height) continue;
      paint.color = speed == caughtGuide ? caughtColour ?? faint : faint;
      final right = _left + viewportWidth - graphGutterWidth;
      for (var x = (_left / 10).floor() * 10.0; x < right; x += 10) {
        canvas.drawLine(Offset(x, y), Offset(x + 6, y), paint);
      }
      final text = TextPainter(
        text: TextSpan(
            text: l10n.speedGuideEveryFrame(
                '${guideSpeedText(speed)}${l10n.unitSymbolPercent}'),
            style: guideLabel),
        textDirection: TextDirection.ltr,
      )..layout();
      text.paint(canvas, Offset(_left + 8, y - text.height));
    }
  }

  @override
  bool shouldRepaint(_GraphPainter old) => true;

  /// A picture, not a control: hits fall through to the marquee.
  @override
  bool? hitTest(Offset position) => false;
}

class _ViewportBand extends StatefulWidget {
  final ScrollController? controller;
  final WidgetBuilder builder;

  const _ViewportBand({required this.controller, required this.builder});

  @override
  State<_ViewportBand> createState() => _ViewportBandState();
}

class _ViewportBandState extends State<_ViewportBand> {
  double? _builtAt;

  double? get _now {
    final c = widget.controller;
    return c != null && c.hasClients && c.position.hasPixels ? c.offset : null;
  }

  void _moved() => setState(() {});

  @override
  void initState() {
    super.initState();
    widget.controller?.addListener(_moved);
  }

  @override
  void didUpdateWidget(_ViewportBand old) {
    super.didUpdateWidget(old);
    if (old.controller != widget.controller) {
      old.controller?.removeListener(_moved);
      widget.controller?.addListener(_moved);
    }
  }

  @override
  void dispose() {
    widget.controller?.removeListener(_moved);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    _builtAt = _now;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted && _now != _builtAt) setState(() {});
    });
    return widget.builder(context);
  }
}

/// The lines from selected keys to their tangent (or influence) endpoints:
/// the drawing's dashed hairline, 2 on and 2 off, in `text_primary`.
///
/// Dashed rather than solid because the line is scaffolding — it says which dot
/// belongs to which key, and it must not be mistaken for a curve. The dashes
/// are stepped along the line here rather than cut out of a path's metrics: it
/// is one straight segment, so the arithmetic is a lerp.
class _HandlesPainter extends CustomPainter {
  final GraphEditorFrbState state;
  final (double, double) range;
  final double height;
  final Color colour;

  const _HandlesPainter({
    required this.state,
    required this.range,
    required this.height,
    required this.colour,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = colour.withValues(alpha: 0.5)
      ..strokeWidth = 1;
    final widget = state.widget;
    for (final channel in state._channels) {
      final keys = state._shownKeys(channel);
      for (final i in state._keyIndices(channel)) {
        if (i >= keys.length) continue;
        for (final isOut in const [true, false]) {
          if (!state._showsHandle(channel, i, isOut)) continue;
          final e = state._handleEndpointFor(channel, keys, i, isOut);
          if (e == null) continue;
          final from = widget.lens == GraphLens.value
              ? state._keyPoint(channel, i, range, height, isOut: true)
              : state._keyPoint(channel, i, range, height, isOut: isOut);
          final to = Offset(
            state._xOfSeconds(channel, e.$1, state._at(channel, keys[i])),
            state._yOf(e.$2, range, height),
          );
          _dashed(canvas, from, to, paint);
        }
      }
    }
  }

  static void _dashed(Canvas canvas, Offset from, Offset to, Paint paint) {
    const dash = 2.0;
    const gap = 2.0;
    final length = (to - from).distance;
    if (length <= 0) return;
    for (var at = 0.0; at < length; at += dash + gap) {
      final end = (at + dash).clamp(0.0, length);
      canvas.drawLine(
        Offset.lerp(from, to, at / length)!,
        Offset.lerp(from, to, end / length)!,
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_HandlesPainter old) => true;

  @override
  bool? hitTest(Offset position) => false;
}

/// Lays [child] out at the size of the scroll view's viewport and draws it
/// at the viewport's left edge, read **as it paints**.
///
/// A zoom corrects the scroll offset during layout, after the build, and
/// without telling anyone. At paint time the offset is the one the frame is
/// laid out with.
class _PinToViewport extends SingleChildRenderObjectWidget {
  final ScrollController? controller;

  const _PinToViewport({required this.controller, super.child});

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderPinToViewport(controller);

  @override
  void updateRenderObject(
          BuildContext context, _RenderPinToViewport renderObject) =>
      renderObject.controller = controller;
}

class _RenderPinToViewport extends RenderProxyBox {
  _RenderPinToViewport(this._controller);

  ScrollController? _controller;
  set controller(ScrollController? value) {
    if (value == _controller) return;
    if (attached) _controller?.removeListener(markNeedsPaint);
    _controller = value;
    if (attached) value?.addListener(markNeedsPaint);
    markNeedsLayout();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _controller?.addListener(markNeedsPaint);
  }

  @override
  void detach() {
    _controller?.removeListener(markNeedsPaint);
    super.detach();
  }

  ScrollPosition? get _position {
    final c = _controller;
    if (c == null || !c.hasClients) return null;
    final p = c.position;
    return p.hasPixels && p.hasViewportDimension ? p : null;
  }

  double get _width =>
      (_position?.viewportDimension ?? size.width).clamp(0.0, size.width);

  double get _left {
    final room = size.width - _width;
    return (_position?.pixels ?? 0).clamp(0.0, room < 0 ? 0.0 : room);
  }

  @override
  void performLayout() {
    size = constraints.biggest;
    child?.layout(BoxConstraints.tight(Size(_width, size.height)));
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    final c = child;
    if (c != null) context.paintChild(c, offset + Offset(_left, 0));
  }

  @override
  bool hitTestChildren(BoxHitTestResult result, {required Offset position}) {
    final c = child;
    if (c == null) return false;
    return result.addWithPaintOffset(
      offset: Offset(_left, 0),
      position: position,
      hitTest: (result, at) => c.hitTest(result, position: at),
    );
  }

  @override
  void applyPaintTransform(RenderBox child, Matrix4 transform) =>
      transform.translateByDouble(_left, 0, 0, 1);
}

class _GutterPainter extends CustomPainter {
  final (double, double) range;
  final TextStyle label;
  final Color fill;
  final String unit;

  const _GutterPainter({
    required this.range,
    required this.label,
    required this.fill,
    required this.unit,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final left = size.width - graphGutterWidth;
    canvas.drawRect(
        Rect.fromLTWH(left, 0, graphGutterWidth, size.height), Paint()..color = fill);
    final (lo, hi) = range;
    final span = (hi - lo).abs() < 1e-12 ? 1.0 : hi - lo;
    final (step, _) = gridSteps(span, size.height, 10);
    for (final v in gridLines(lo, hi, step)) {
      final y = size.height - (v - lo) / span * size.height;
      final text = TextPainter(
        text: TextSpan(text: '${gridStepLabel(v, step)}$unit', style: label),
        textDirection: TextDirection.ltr,
      )..layout();
      text.paint(canvas,
          Offset(
              left + 4,
              (y - text.height - 1)
                  .clamp(0, math.max(0, size.height - 12))));
    }
  }

  @override
  bool shouldRepaint(_GutterPainter old) =>
      old.range != range ||
      old.label != label ||
      old.fill != fill ||
      old.unit != unit;
}
