// The sequence view: a Sequence layer's row, grown tall.
//
// Double-click a Sequence layer — its name in the outline, or its bar in the
// lanes — and the row opens *in place* rather than swapping the Timeline for
// another tab. Cutting is the reason: you cut against the beat you can see, so
// the music, the other layers and the ruler all have to stay on screen while
// you do it. The spec originally put this in a tab of its own; that clause no
// longer stands.
//
// The envelope is its own widget, in speed_envelope.dart.
//
// Zero bridge calls to draw: every clip and its map ride in on the comp read
// model. The bridge is crossed only when a gesture commits.

import '../state/group_clock.dart';
import '../state/timeline_selection.dart' show ClipSelectionScope;
import 'media_placement.dart';
import 'timeline_snap.dart' show SnapTarget;
import 'dart:math' as math;

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutMove, BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/clip_key_times.dart';
import '../state/copies.dart' show shownClipLabel, shownClipStripName;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'project_graph_drop.dart';
import 'sequence_edges.dart';
import '../widgets/escape_ladder.dart';
import 'cut_edit_motion.dart';
import 'audio_timeline_clips_frb.dart' show audioClipHeader, clipHolds;
import 'audio_timeline_zoom.dart' show waveBandsResolve, waveBuckets;
import 'cut_timeline_panel_frb.dart' show CutClipMenu;
import 'cut_clipboard.dart' show cutClipsHeld;
import 'cut_timeline_tracks.dart'
    show CutTrackIndex, CutTrack, CutTool, cutClampShift, cutTimelineTracks;
import 'graph_maths.dart';
import 'speed_envelope.dart';
import 'timeline_bar_frb.dart' show BarGrab, barGrabAt, barTrimWidth, KeySummaryPainter, summaryInk;
import 'timeline_clip.dart';
import 'timeline_clip_window.dart';
import 'timeline_disclosure.dart';
import 'transition_lane.dart';
import 'timeline_extras_frb.dart';
import 'timeline_source_wave.dart';
import 'waveform_frb.dart';
import 'waveform_view.dart';

/// One row of the view's **own** grid — the rows opening a layer adds, which
/// are the view's to size and are the same at either density.
///
/// The layer's own row is not one of these: that one belongs to the table, and
/// so measures `t.density.laneRow`. Counting it here as well is what
/// used to leave the view a pixel shorter than the room the outline reserved
/// for it under Regular, and the halves went out of step below an open view.
const double sequenceRow = 22;

double sequenceClipExtraHeight(BridgeLayerEntry entry) =>
    entry.info.kind == BridgeLayerKind.audio ? 12 : 0;
const double sequenceEnvelopeStrip = sequenceRow * 3;

/// How short and how tall the graph half may be dragged. The floor is one row
/// — below that a curve has nowhere to be — and the ceiling stops a view
/// swallowing the whole panel by accident.
const double sequenceGraphMin = sequenceRow;
const double sequenceGraphMax = sequenceRow * 16;

/// The sequence shape last copied, held for the session.
///
/// A shape is small text and belongs to no one layer — it is *for* carrying
/// between them — so it sits beside the view rather than inside any instance
/// of it, and survives a row being closed and another opened.
String? sequenceShapeClipboard;

const double _clipInset = 2;
const double _nameWidth = 25;

class SequenceViewFrb extends StatefulWidget {
  final BridgeLayerEntry entry;
  final Widget Function(Widget, ClipPlacementMotion)? wrapClips;
  final TimelineSourceWaves? sourceWaves;
  final int mediaRevision;

  /// The comp the layer is in, which is who knows what footage a clip plays.
  /// Without it the envelope draws no every-frame guide.
  final CompositionReference? comp;
  final TimelineAxis axis;
  final double fps;
  final int fpsNum;
  final int fpsDen;
  final List<SnapTarget> snapTargets;
  final bool magnet;

  /// Where the lane's viewport starts inside the scrolled content.
  ///
  /// The strip is as wide as the whole composition and lives inside the
  /// Timeline's horizontal scroll, so canvas x 0 is the *start of time*, not
  /// the left of the window — the axis labels were painted there and scrolled
  /// out of sight the moment the Timeline moved, leaving the reference lines
  /// with nothing naming them. The graph editor solved this the same way.
  final ScrollController? hScroll;

  /// How waveforms draw. Passed in rather than read here: the
  /// Timeline already reads the setting for its own lanes, and a clip and a
  /// layer disagreeing about it would be two answers to one question.
  final WaveformStyle style;

  /// Whether the razor is armed, and how to cut this layer at a frame — the
  /// open view stands in for the layer's bar, so it carries the bar's razor.
  final bool razor;
  final void Function(int frame)? onRazor;

  /// Where a cut at screen x lands, in comp frames — the same function the
  /// Timeline's blade line is drawn with, so a cut inside a sequence agrees
  /// with the mark above it (docs/07 §4.5). Null falls back to the axis's own
  /// rounding, which is what it always did.
  final double Function(double x)? razorFrameAt;

  /// Select this layer, and close the view — the bar's other duties, which
  /// the view takes on while it is standing in for it.
  final VoidCallback? onSelect;
  final VoidCallback? onClose;
  final bool Function(UuidValue)? propertiesOpen;
  final ValueChanged<UuidValue>? onClipProperties;

  /// How tall the graph half is right now, and where to report a drag of its
  /// divider. Only the graph resizes: the clip strip is sized for cutting,
  /// while how much room a speed curve wants depends on how far its ramps go.
  final double graphHeight;
  final ValueChanged<double>? onGraphHeight;

  final VoidCallback onChanged;


  const SequenceViewFrb({
    super.key,
    required this.entry,
    this.wrapClips,
    this.sourceWaves,
    this.mediaRevision = 0,
    this.comp,
    required this.axis,
    required this.fps,
    required this.fpsNum,
    required this.fpsDen,
    this.snapTargets = const [],
    this.magnet = true,
    this.hScroll,
    this.style = const WaveformStyle(),
    this.razor = false,
    this.onRazor,
    this.razorFrameAt,
    this.onSelect,
    this.onClose,
    this.propertiesOpen,
    this.onClipProperties,
    required this.graphHeight,
    this.onGraphHeight,
    required this.onChanged,
  });

  @override
  State<SequenceViewFrb> createState() => _SequenceViewFrbState();
}

/// The clip picked in an open sequence view, which Delete takes before the
/// layer it sits on. One at a time, across every open view.
class _SequenceViewFrbState extends State<SequenceViewFrb>
    with SingleTickerProviderStateMixin, CutClipMenu<SequenceViewFrb> {
  late final _edits = CutEditMotion(this);

  int? _dropRevision;
  LumitUiState? _ui;
  VoidCallback? _escapeRelease;

  bool get _pickIsOurs =>
      _ui?.cutClip.value?.layer == widget.entry.layer;

  @override
  void initState() {
    super.initState();
    _ui = Provider.of<LumitUiState>(context, listen: false);
    _edits.syncHistory(context.read<LumitState>().historyMoved.value);
    _edits.clock.addStatusListener((status) {
      if (status == AnimationStatus.completed) _queueWaves();
    });
    _ui!.cutClip.addListener(_onPick);
    _ui!.timelineClipIds.addListener(_onPick);
    widget.sourceWaves?.assets.addListener(_queueWaves);
    widget.hScroll?.addListener(_queueWaves);
    _escapeRelease = EscapeLadder.register(EscapeRung.selection, () {
      if (!_pickIsOurs) return false;
      _ui!.clearTimelineClips();
      return true;
    });
  }

  void _onPick() {
    if (mounted) setState(() {});
  }

  /// A click on a clip: its layer is picked, as before, and the clip itself,
  /// so Delete takes the clip and Effect controls shows its own stack.
  void _pickClip(BridgeClip clip, {bool extend = false}) {
    final ui = _ui;
    if (ui == null) return;
    _readTracks(ui);
    final keys = HardwareKeyboard.instance;
    final id = clip.id.toString();
    final mates = {id, if (_linked && !keys.isAltPressed) ...cutMatesOf(id)};
    final next = extend && (keys.isControlPressed || keys.isMetaPressed || keys.isShiftPressed)
        ? cutPicked.contains(id) && !keys.isShiftPressed
            ? ({...cutPicked}..removeAll(mates))
            : {...cutPicked, ...mates}
        : mates;
    _publishPick(next, next.contains(id) ? id : next.firstOrNull, isolated: keys.isAltPressed && next.length == 1);
  }
  /// The clip being dragged, what the gesture is doing to it, and how far it
  /// has travelled — so the drag previews and commits once, on release.
  _InlineDrag? _drag;

  /// Each clip's waveform peaks, by clip id — the sound *inside* the
  /// cut, which is what a beat-checked edit is actually aimed at (docs/09 §4).
  ///
  /// Bucketed in the clip's own placed time by the engine, so a ramped clip's
  /// transients land where they are heard, and so sliding the clip along the
  /// row carries the picture with it with nothing refetched.
  final Map<String, BridgeAudioPeaks> _peaks = {};

  /// What each clip's peaks were fetched for — the window, the buckets and the
  /// wave style. Equal keys mean the answer in hand still fits, so a rebuild
  /// asks nothing.
  final Map<String, String> _peakKeys = {};

  final _waveReads = WaveformReads();
  Set<String> _waveItems = const {};
  String get _waveRow => 'compositing-clips:${widget.entry.layer.internallayerId}';
  bool _sourceBacked(BridgeClip clip) => widget.sourceWaves != null && clip.audible &&
      !clipHolds(clip) && TimelineSourceWaves.canDrawClip(clip);
  bool _waveFrame = false;

  void _queueWaves() {
    if (_waveFrame || widget.entry.info.kind != BridgeLayerKind.audio) return;
    _waveFrame = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _waveFrame = false;
      if (!mounted || _drag != null) return;
      final visible = <String>{};
      final items = <String>{};
      for (final clip in _visibleClips()) {
        final (left, width) = _place(clip);
        if (width <= clipDetailWidth) continue;
        items.add(clip.id.toString());
        _wantPeaks(clip, left, width, visible);
      }
      for (final id in _waveItems.difference(items)) {
        _waveReads.forget(id);
        _peakKeys.remove(id);
        _peaks.remove(id);
      }
      _waveItems = items;
      for (final clip in _edits.removed(widget.entry.layer.internallayerId.toString())) {
        visible.add(clip.id.toString());
      }
      widget.sourceWaves?.views.keepRow(_waveRow, visible);
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  @override
  void didUpdateWidget(covariant SequenceViewFrb oldWidget) {
    super.didUpdateWidget(oldWidget);
    final dropped = _dropRevision != null && _dropRevision == _ui?.model.heldRevision;
    if (_dropRevision != null) {
      _drag = null;
      _dropRevision = null;
    }
    if (!identical(oldWidget.entry.info.clips, _clips)) {
      final ui = _ui!;
      final history = context.read<LumitState>().historyMoved.value;
      final axis = widget.axis;
      final scroll = widget.hScroll;
      final visible = scroll != null && scroll.hasClients && scroll.position.hasContentDimensions;
      final width = visible ? scroll.position.viewportDimension : axis.width;
      final left = visible ? axis.viewLeft(scroll.offset, width) : 0.0;
      if (oldWidget.entry.layer == widget.entry.layer &&
          !dropped && _drag == null && !ui.playing.value && axis.perFrame > 0 &&
          _clips.length + oldWidget.entry.info.clips.length <= width * 2) {
        _edits.update(ThemeScope.of(context).motion.makeWay,
            cutTimelineTracks([oldWidget.entry]), cutTimelineTracks([widget.entry]),
            axis.frameAtExact(left).floor(), axis.frameAtExact(left + width).ceil(),
            width, ui.editSeek, history, ui.timelineEdit);
      } else {
        _edits.finish();
      }
      _edits.syncHistory(history);
    }
    if (oldWidget.style.needsBands != widget.style.needsBands) _queueWaves();
    if(oldWidget.sourceWaves != widget.sourceWaves) {
      oldWidget.sourceWaves?.assets.removeListener(_queueWaves);
      widget.sourceWaves?.assets.addListener(_queueWaves);
    }
    if (widget.hScroll != oldWidget.hScroll) {
      oldWidget.hScroll?.removeListener(_queueWaves);
      widget.hScroll?.addListener(_queueWaves);
    }
  }

  @override
  void dispose() {
    widget.sourceWaves?.assets.removeListener(_queueWaves);
    widget.hScroll?.removeListener(_queueWaves);
    _edits.clock.dispose();
    _waveReads.clear();
    clipPreview.finish(restore: false);
    widget.sourceWaves?.views.keepRow(_waveRow, {});
    _ui?.cutClip.removeListener(_onPick);
    _ui?.timelineClipIds.removeListener(_onPick);
    _escapeRelease?.call();
    super.dispose();
  }

  /// Ask for the waveform of the part of `clip` that is on screen, at one
  /// bucket per pixel column of it — so a clip's wave gains detail as the
  /// Timeline zooms in, rather than stretching the summary it was given first.
  ///
  /// Off the build and claimed before the fetch starts.
  void _wantPeaks(BridgeClip clip, double left, double width, Set<String> visible) {
    final id = clip.id.toString();
    if (!clip.audible || clipHolds(clip) || clip.solid != null || clip.sourceIsAdjustment ||
        (clip.sourceIsComp && clip.angle == null)) {
      _waveReads.forget(id);
      _peakKeys.remove(id);
      _peaks.remove(id);
      return;
    }
    final axis = widget.axis;
    if (axis.perFrame <= 0 || widget.fps <= 0 || width <= 0) return;
    final secondsPerPixel = 1 / (axis.perFrame * widget.fps);
    // The visible slice of this clip, in the clip's own placed clock.
    final scroll = widget.hScroll;
    // A scroll that has not been laid out yet, as on a remount, has no
    // window: the whole row stands in for it.
    final laid = scroll != null &&
        scroll.hasClients &&
        scroll.position.hasContentDimensions;
    final viewWidth = laid ? scroll.position.viewportDimension : axis.width;
    final viewLeft = laid ? axis.viewLeft(scroll.offset, viewWidth) : 0.0;
    final from = math.max(left, viewLeft);
    final to = math.min(left + width, viewLeft + viewWidth);
    if (!(to > from)) {
      if (_waveReads.forget(id)) _peakKeys.remove(id);
      return;
    }
    if (_sourceBacked(clip)) {
      visible.add(id);
      _waveReads.forget(id);
      _peakKeys.remove(id);
      _peaks.remove(id);
      widget.sourceWaves!.clip(id, _waveRow, widget.entry.layer, clip,
          (from - left) * secondsPerPixel, (to - left) * secondsPerPixel,
          secondsPerPixel, revision: widget.mediaRevision,
          multiwave: widget.style.needsBands);
      return;
    }
    // Clip-local placed seconds start at the clip's own place_start, which is
    // the clock `clipAudioPeaks` buckets in.
    final localStart = rationalSeconds(clip.placeStart);
    double at(double x) => axis is ClockedAxis
        ? localStart + (axis.frameAtExact(x) - clip.startExact) / widget.fps
        : localStart + (x - left) * secondsPerPixel;
    final request = WaveformRequest.forView(
      startSeconds: at(from),
      endSeconds: at(to),
      pixels: to - from,
    );
    if (request == null) return;
    // The trim and the map are part of the key: both change which source
    // moments the buckets stand for, and neither moves the clip's box.
    final bands = widget.style.needsBands && waveBandsResolve(secondsPerPixel);
    final key = '${request.key}|${clip.startFrame}|${clip.endFrame}'
        '|${clip.source}|${rationalSeconds(clip.sourceIn)}|${rationalSeconds(clip.sourceOut)}'
        '|${clip.retime.hashCode}|${clip.angle}|${clip.waveformStreams?.join(',')}|$bands'
        '|${waveSource(context, widget.entry, clip)}';
    if (_peakKeys[id] == key) return;
    _peakKeys[id] = key;
    _waveReads.request(id, () => widget.entry.layer.clipAudioPeaks(
      clip: clip.id, startSeconds: request.startSeconds, endSeconds: request.endSeconds,
      buckets: waveBuckets(request), multiwave: bands, stereo: false,
    ).then((peaks) => withSamples(peaks, secondsPerPixel, request,
      (a, b) => widget.entry.layer.clipAudioSamples(
        clip: clip.id, startSeconds: a, endSeconds: b, stereo: false,
      ),
    )), (peaks) {
      if (mounted && _peakKeys[id] == key) setState(() => _peaks[id] = peaks);
    }, onError: () {
      if (_peakKeys[id] == key) _peakKeys.remove(id);
    });
  }

  /// Double-clicks on the envelope and the clip strip, spotted without a
  /// recogniser in the way of the single click that selects — the same trap
  /// the bar and the graph pane both hit ([DoubleTap]).
  final DoubleTap _envelopeTaps = DoubleTap();
  final DoubleTap _stripTaps = DoubleTap();

  List<BridgeClip> get _clips => widget.entry.info.clips;

  double _xOf(num frame) => widget.axis.xOf(frame);

  int _draggedFrames(double dx) {
    final drag = _drag;
    if (drag == null) return 0;
    final shift = widget.axis
        .travel(
            _xOf((drag.grab == BarGrab.trimOut
                    ? drag.clip.endFrame
                    : drag.clip.startFrame)
                .toInt()),
            dx)
        .round();
    if (drag.grab == BarGrab.move) return shift;
    return cutClampShift(
      clip: drag.clip,
      grab: drag.grab,
      tool: CutTool.select,
      shift: drag.grab == BarGrab.trimIn
          ? math.max(-drag.clip.startFrame.toInt(), shift)
          : shift,
    );
  }

  @override
  Widget build(BuildContext context) {
    _queueWaves();
    final t = ThemeScope.of(context).theme;
    final look = ClipLook(context, t.m,
        sound: widget.entry.info.kind == BridgeLayerKind.audio);
    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        SizedBox(
          height: t.density.laneRow + sequenceClipExtraHeight(widget.entry),
          child: GestureDetector(
            key: ValueKey('seq-clips-${widget.entry.layer.internallayerId}'),
            behavior: HitTestBehavior.opaque,
            onSecondaryTapDown: (d) =>
                _groundMenu(d.globalPosition, d.localPosition.dx),
            // The razor cuts here, since there is no bar to aim at while the
            // view is open — the same command on the same layer, aimed at
            // where it was clicked (docs/07 §4.4).
            onTapUp: (d) {
              if (widget.razor && !widget.entry.info.switches.locked) {
                widget.onRazor?.call(
                  widget.razorFrameAt?.call(d.localPosition.dx).round() ??
                      widget.axis.frameAt(d.localPosition.dx),
                );
                return;
              }
              widget.onSelect?.call();
              if (_stripTaps.tap()) widget.onClose?.call();
            },
            child: ListenableBuilder(
              listenable: Listenable.merge([_edits.clock, widget.hScroll]),
              builder: (context, _) => _strip(t, look),
            ),
          ),
        ),
        if (widget.graphHeight >= sequenceGraphMin) ...[
          SizedBox(
            height: widget.graphHeight - _dividerHeight,
            child: GestureDetector(
              behavior: HitTestBehavior.translucent,
              onSecondaryTapDown: (d) {
                final frame = widget.axis.frameAt(d.localPosition.dx);
                final onClip = _clips.any(
                    (c) => c.startFrame <= frame && frame < c.endFrame);
                if (!onClip) _groundMenu(d.globalPosition, d.localPosition.dx);
              },
              child: SpeedEnvelope(
                entry: widget.entry,
                snapTargets: widget.snapTargets,
                magnet: widget.magnet,
                axis: widget.axis,
                hScroll: widget.hScroll,
                fps: widget.fps,
                fpsNum: widget.fpsNum,
                fpsDen: widget.fpsDen,
                onTapped: _envelopeTaps.tap,
              ),
            ),
          ),
          _GraphDivider(
            height: widget.graphHeight,
            onHeight: (h) => widget.onGraphHeight?.call(h),
          ),
        ],
      ],
    );
    return widget.wrapClips?.call(body, ClipPlacementMotion(
      _edits.clock, _drawnSpan, () => _drag == null ? 0 : _draggedFrames(_drag!.dx),
    )) ?? body;
  }

  List<BridgeClip> _visibleClips() {
    final window = TimelineClipWindow.of(_clips);
    final moving = _drag;
    return window.visible(widget.axis, widget.hScroll,
        travel: moving == null ? 0 : _draggedFrames(moving.dx).abs());
  }

  void _dropClip(DragEndDetails details) {
    final save = _drag?.grab == BarGrab.move
        ? libraryTargetAt(context, details.globalPosition)
        : null;
    _finishDrag(commit: save == null);
    save?.call();
  }

  Color _clipLabel(LumitTheme t, BridgeClip clip, bool sound) =>
      switch (shownClipLabel(clip)) {
        final own? => t.labelColour(own),
        null when sound => timelineAudioTint(t, widget.entry.info.label),
        null => t.labelColour(widget.entry.info.label),
      };

  Widget _strip(LumitTheme t, ClipLook look) {
    final ordered = _visibleClips();
    final edges = <SequenceEdge>[];
    final closing = <(double, double)>[];
    final bodies = <Widget>[];
    final sound = widget.entry.info.kind == BridgeLayerKind.audio;
    final switches = widget.entry.info.switches;
    final muted = !(sound ? switches.audible : switches.visible);
    final separate = !TimelineClipWindow.of(_clips).hasOverlaps;
    for (final clip in ordered) {
      if (_edits.clock.isAnimating) {
        if (_edits.closing(clip) case final seam?) {
          closing.add((_xOf(seam.$1), seam.$2));
        }
      }
      final (left, width) = _place(clip);
      final thin = width <= clipDetailWidth;
      final compact = width < _nameWidth && separate && !clip.hasStripKeys &&
          (!sound || _sourceBacked(clip));
      if ((thin || compact) && !_edits.partlyShown(clip) &&
          _drag?.carries(clip.id) != true) {
        final label = _clipLabel(t, clip, sound);
        edges.add((clip: clip, left: left, width: width, label: label,
            wave: sound && !thin
                ? _sourceWave(t, look, clip, left, width, label, _edits.slip(clip))
                : null));
      } else {
        bodies.add(_clip(t, look, clip));
      }
    }
    return Stack(
      children: [
        Positioned.fill(
          child: IgnorePointer(
            child: ColoredBox(color: t.m.timeline.ground),
          ),
        ),
        // Each clip's untrimmed reach, behind the clips (§12A.1):
        // what shows past a clip's ends is exactly the material
        // trimmed away, the same outline a trimmed *layer* draws
        // around its bar.
        if (_drag case final held?)
          if (_clipGhost(t, held.clip) case final ghost?) ghost,
        for (final gone in _edits.removed(widget.entry.layer.internallayerId.toString()))
          _clip(t, look, gone, leaving: true),
        Positioned.fill(
          key: const ValueKey('sequence-edges'),
          top: _clipInset, bottom: _clipInset,
          child: SequenceEdges(
            entry: widget.entry, edges: edges, look: look, razor: widget.razor,
            muted: muted, picked: cutPicked,
            waves: sound && edges.isNotEmpty
                ? widget.sourceWaves?.views.animationFor(_waveRow) : null,
            onSelect: (clip) => _pickClip(clip, extend: true),
            onMenu: _clipMenu, onStart: _beginDrag, onShift: _shiftDrag,
            onEnd: _dropClip, onCancel: _finishDrag,
          ),
        ),
        ...bodies,
        // Where two clips overlap, the join is a crossfade, and the
        // overlap wears the board's opposed-fades pair, with
        // a handle at either end — dragging one adjusts the fade by
        // trimming the clip whose ramp it is.
        ..._crossfades(t, ordered),
            if (widget.entry.info.kind != BridgeLayerKind.audio && !widget.razor)
              Positioned.fill(child:TransitionLane(span:_drawnSpan,ui:_ui!,layer:widget.entry.layer,clips:widget.entry.info.clips,axis:widget.axis,scroll:widget.hScroll,
                locked:widget.entry.info.switches.locked)),
        if (closing.isNotEmpty) _dividers(t, closing),
      ],
    );
  }

  /// A clip's span as drawn right now — the document's frames plus whatever
  /// a drag in flight has done to them, the same arithmetic [_clip] draws
  /// its box with. The crossfades read this so a fade follows the edge being
  /// dragged rather than jumping on release.
  Widget _dividers(LumitTheme t, List<(double, double)> seams) => Positioned.fill(
    top: _clipInset,
    bottom: _clipInset,
    child: CustomPaint(painter: _Dividers(seams, clipCutInk(t.m))),
  );

  (num, num) _drawnSpan(BridgeClip clip) {
    if (_drag == null && _edits.clock.isAnimating) return _edits.span(clip);
    final drag = _drag;
    final moving = drag != null && drag.carries(clip.id);
    final shift = moving ? _draggedFrames(drag.dx) : 0;
    return (
      clip.startFrame.toInt() + (moving && drag.grab != BarGrab.trimOut ? shift : 0),
      clip.endFrame.toInt() + (moving && drag.grab != BarGrab.trimIn ? shift : 0),
    );
  }

  /// The joins where clips overlap, each drawn as the opposed-fades pair with
  /// a handle at either end (the AudioWorkspace board).
  ///
  /// The overlap **is** the crossfade — the mixer ramps the outgoing clip out
  /// and the incoming one in across exactly this span — so the drawing is
  /// derived, never stored: sliding or trimming either clip moves the fade
  /// because it moves the overlap. A butt cut has no overlap and gets no
  /// ramps, which is what a hard cut on the beat is for; the fade is *made*
  /// by trimming an end past the join, which the edge grabs already do.
  List<Widget> _crossfades(LumitTheme t, List<BridgeClip> ordered) {
    final out = <Widget>[];
    final seams = <(double, double)>[];
    for (var i = 0; i + 1 < ordered.length; i++) {
      final outgoing = ordered[i];
      final incoming = ordered[i + 1];
      if (_drag == null && _edits.transientJoin(outgoing, incoming)) continue;
      final (_, outEnd) = _drawnSpan(outgoing);
      final (inStart, _) = _drawnSpan(incoming);
      if (outEnd == inStart && _place(outgoing).$2 >= 5 && _place(incoming).$2 >= 5) {
        seams.add((_xOf(inStart), _edits.seam(incoming)));
      }
      if (outEnd <= inStart || incoming.transition != null) continue;
      final left = _xOf(inStart);
      final width = (_xOf(outEnd) - left).clamp(1.0, double.infinity);
      out.add(Positioned(
        key: ValueKey<String>('seq-crossfade-${outgoing.id}'),
        left: left,
        width: width,
        top: 2,
        bottom: 2,
        child: IgnorePointer(
          child: CustomPaint(painter: _CrossfadePainter(line: t.m.inkAt(0.6))),
        ),
      ));
      if (widget.razor || widget.entry.info.switches.locked) continue;
      // The two handles: each end of the fade is the end of one clip's ramp,
      // so each drags that clip's own edge — the same trim the clip's edge
      // grab commits, aimed by a target that stays grabbable when the two
      // edges sit a few pixels apart.
      out.add(_fadeHandle(
        t,
        key: 'seq-fade-in-${incoming.id}',
        clip: incoming,
        grab: BarGrab.trimIn,
        x: left,
      ));
      out.add(_fadeHandle(
        t,
        key: 'seq-fade-out-${outgoing.id}',
        clip: outgoing,
        grab: BarGrab.trimOut,
        x: left + width,
      ));
    }
    if (seams.isNotEmpty) out.add(_dividers(t, seams));
    return out;
  }

  Widget _fadeHandle(
    LumitTheme t, {
    required String key,
    required BridgeClip clip,
    required BarGrab grab,
    required double x,
  }) =>
      Positioned(
        key: ValueKey<String>(key),
        left: x - 6,
        top: 0,
        width: 12,
        height: 14,
        child: MouseRegion(
          cursor: SystemMouseCursors.resizeLeftRight,
          child: GestureDetector(
            dragStartBehavior: DragStartBehavior.down,
            behavior: HitTestBehavior.opaque,
            supportedDevices: dragDevices,
            onHorizontalDragStart: (_) => _beginDrag(clip, grab),
            onHorizontalDragUpdate: (d) => _shiftDrag(d.delta.dx),
            onHorizontalDragEnd: (_) => _finishDrag(commit: true),
            onHorizontalDragCancel: _finishDrag,
            child: Center(
              child: Transform.rotate(
                angle: math.pi / 4,
                child: Container(
                  width: 5,
                  height: 5,
                  decoration: BoxDecoration(
                    border: Border.all(color: t.m.ink),
                    color: t.m.sunk,
                  ),
                ),
              ),
            ),
          ),
        ),
      );

  /// Where this clip's **whole source** would sit if none of it had been
  /// trimmed away (docs/15 §12A.1) — the clip-level twin of the outline
  /// a trimmed layer bar draws.
  ///
  /// `null` when there is nothing to draw, and the engine decides most of
  /// those: a **retimed** clip has no reach at all, because its map decides
  /// which source moment each of its frames shows; a source whose length could
  /// not be read has none either, rather than one pinned to a guess. The last
  /// case is this side's: a clip already showing all of its source needs no
  /// outline, because there is nothing trimmed away to outline.
  ///
  /// The reach travels with a move, exactly as the layer bar's does: sliding a
  /// clip along the row carries the material it can show with it, and an
  /// outline that stayed behind made a clip at its limit look as though it had
  /// left the limit.
  Widget? _clipGhost(LumitTheme t, BridgeClip clip) {
    final drag = _drag;
    if (drag == null || drag.clip.id != clip.id) return null;
    final reachStart = clip.reachStartFrame;
    final reachEnd = clip.reachEndFrame;
    if (reachStart == null || reachEnd == null) return null;

    // Only a whole-clip move carries the source with it. Trimming an edge
    // moves the box over material that stays put, which is the whole point of
    // the outline.
    final shift =
        drag.grab == BarGrab.move ? _draggedFrames(drag.dx) : 0;
    final start = reachStart.toInt() + shift;
    final end = reachEnd.toInt() + shift;
    final clipStart = clip.startFrame.toInt() +
        (drag.grab != BarGrab.trimOut ? _draggedFrames(drag.dx) : 0);
    final clipEnd = clip.endFrame.toInt() +
        (drag.grab != BarGrab.trimIn ? _draggedFrames(drag.dx) : 0);
    if (clipStart <= start && clipEnd >= end) return null;

    final left = _xOf(start);
    return Positioned(
      key: ValueKey<String>('seq-clip-ghost-${clip.id}'),
      left: left,
      width: (_xOf(end) - left).clamp(1.0, double.infinity),
      top: _clipInset,
      bottom: _clipInset,
      child: IgnorePointer(
        child: Container(
          decoration: BoxDecoration(
            // A hairline and nothing inside it, the layer bar's own treatment
            // (§12A.1): the outline says how far this same clip could still be
            // pulled, and a fill would read as a second, dimmer clip sitting
            // behind it.
            border: Border.all(
              color: t
                  .labelColour(widget.entry.info.label)
                  .withValues(alpha: 0.25),
              width: 1,
            ),
            borderRadius: BorderRadius.circular(t.m.timeline.barRadius),
          ),
        ),
      ),
    );
  }

  (double, double) _place(BridgeClip clip) {
    final (start, end) = _drawnSpan(clip);
    final left = _xOf(start);
    final width = (_xOf(end) - left).clamp(2.0, double.infinity);
    return (left, width);
  }

  SourceWavePainter _sourceWave(LumitTheme t, ClipLook look, BridgeClip clip,
          double left, double width, Color label, double shift) =>
      SourceWavePainter(
        views: widget.sourceWaves!.views, id: clip.id.toString(),
        splitFrom: _edits.waveOrigin(clip, widget.fps),
        row: _waveRow, scroll: widget.hScroll, contentLeft: left,
        axis: widget.axis,
        start: 0, end: width,
        step: widget.axis.perFrame <= 0 || widget.fps <= 0
            ? 0 : 1 / (widget.axis.perFrame * widget.fps),
        shift: shift,
        colour: look.wave(label), colours: t.waveform, style: widget.style,
        full: t.error,
        gainDb: clip.gainDb + widget.entry.info.audioGainDb,
      );

  Widget _clip(LumitTheme t, ClipLook look, BridgeClip clip, {bool leaving = false}) {
    final drag = _drag;
    final moving = drag != null && drag.carries(clip.id);
    final shift = moving ? _draggedFrames(drag.dx) : 0;
    final drawn = _drawnSpan(clip);
    final (x, length) = _place(clip);
    final prefix = leaving ? (_edits.keptPrefix(clip) * widget.axis.perFrame).clamp(0.0, length) : 0.0;
    final left = x + prefix, extent = length - prefix;
    final crop = leaving ? prefix : _edits.leadingCrop(clip) * widget.axis.perFrame;
    final width = extent + crop;
    final scroll = widget.hScroll;
    final laid = scroll != null && scroll.hasClients && scroll.position.hasContentDimensions;
    final start = laid
        ? widget.axis.viewLeft(scroll.offset, scroll.position.viewportDimension)
        : 0.0;
    final endCrop = _edits.hiddenEnd(clip, widget.axis.perFrame, left, extent,
        start, start + (laid ? scroll.position.viewportDimension : widget.axis.width),
        leaving: leaving);
    // The clip's own placed clock at its left edge. Sliding the whole clip
    // moves box and content together, so this does not change and the wave
    // rides along; dragging the *start* edge moves the box over content that
    // stays put, so the origin travels with it and the wave holds still until
    // the trim commits and the peaks are asked for again.
    final originSeconds = rationalSeconds(clip.placeStart) + _edits.slip(clip) +
        (moving && drag.grab == BarGrab.trimIn ? shift / widget.fps : 0);
    final picked = cutPicked.contains(clip.id.toString());
    final sound = widget.entry.info.kind == BridgeLayerKind.audio;
    final label = _clipLabel(t, clip, sound);
    final switches = widget.entry.info.switches;
    final muted = !(sound ? switches.audible : switches.visible);
    final ink = look.ink(label, muted);
    final name = shownClipStripName(clip);
    final frames = clip.stripFrames(widget.fps);
    final height = t.density.laneRow + sequenceClipExtraHeight(widget.entry) - _clipInset * 2;
    final strip = sound ? audioClipHeader : height;
    final header = frames.isEmpty ? strip : clipKeyHeader(height, strip);
    final (before, after) = sound || leaving
        ? (0.0, 0.0)
        : TimelineClipWindow.of(_clips).headerInsets(clip, widget.axis.perFrame, _drawnSpan);
    final room = extent - before - after;
    final showLink = clip.link != null && showClipLink(room, header);
    final withProperties = room >= clipChevronMinWidth &&
        !widget.razor && widget.onClipProperties != null;

    final canDrag = !switches.locked && !widget.razor;
    final inset = barTrimWidth(width);
    return Positioned(
      key: ValueKey<String>('seq-clip-${clip.id}'),
      left: left - crop,
      width: width,
      top: _clipInset,
      bottom: _clipInset,
      child: IgnorePointer(ignoring: leaving, child: ClipRect(
          clipBehavior: crop + endCrop > 0 ? Clip.hardEdge : Clip.none,
          clipper: crop + endCrop > 0 ? _ClipCrop(crop, endCrop) : null,
        child: ProjectGraphDrop(
          target: (layer: widget.entry.layer, clip: clip.id),
          child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onSecondaryTapDown: (d) =>
            _clipMenu(clip, d.globalPosition, d.localPosition.dx),
        onTapUp: widget.razor ? null : (_) => _pickClip(clip, extend: true),
        supportedDevices: dragDevices,
        dragStartBehavior: DragStartBehavior.down,
        onHorizontalDragStart: !canDrag ? null : (d) =>
            _beginDrag(clip, barGrabAt(d.localPosition.dx, width)),
        onHorizontalDragUpdate: !canDrag ? null : (d) => _shiftDrag(d.delta.dx),
        onHorizontalDragEnd: !canDrag ? null : _dropClip,
        onHorizontalDragCancel: !canDrag ? null : _finishDrag,
        child: _InlineFace(
            width: width,
            enabled: canDrag,
            active: moving ? drag.grab : null,
            frame: (trimEnd, child) => look.frame(
              key: ValueKey<String>('seq-clip-edge-${clip.id}'),
              label: label,
              selected: picked,
              muted: muted,
              trimEnd: trimEnd,
              child: child,
            ),
            child: Stack(
              fit: StackFit.expand,
              children: [
                if (sound)
                  Positioned.fill(
                  top: width >= _nameWidth ? header : 0,
                  child: _sourceBacked(clip)
                    ? RepaintBoundary(
                        key: ValueKey<String>('seq-wave-${clip.id}'),
                        child: CustomPaint(painter: _sourceWave(t, look, clip, left, width,
                            label, originSeconds - rationalSeconds(clip.placeStart))),
                      )
                    : Stack(fit: StackFit.expand, children: [
                      for (final (nth, piece) in clipPieces(widget.axis,
                          drawn.$1, drawn.$2, left - crop, width).indexed)
                    WaveformView(
                    paintKey: ValueKey<String>(nth == 0
                        ? 'seq-wave-${clip.id}' : 'seq-wave-${clip.id}@$nth'),
                    peaks: _peaks[clip.id.toString()],
                    painter: (peaks, reveal) => WaveformPainter(
                      peaks: peaks,
                      reveal: reveal,
                      // Canvas x 0 is the clip's own left edge, and its
                      // placed clock starts at `place_start` — so a slid
                      // clip carries its wave with it and nothing refetches.
                      originSeconds: widget.fps <= 0
                          ? originSeconds
                          : originSeconds + piece.origin / widget.fps,
                      secondsPerPixel:
                          widget.fps <= 0 ? 0 : piece.step / widget.fps,
                      left: piece.left,
                      right: piece.right,
                      colours: clipWaveColours(label, t.textPrimary),
                      style: widget.style,
                      gainDb:
                          clip.gainDb + widget.entry.info.audioGainDb,
                      full: t.error,
                    )),
                    ]),
                ),
                if (room >= _nameWidth)
                  Positioned(
                    left: crop + before, right: after, top: 0, height: header,
                    child: ColoredBox(
                      color: look.header(label, selected: picked, muted: muted),
                      child: Padding(
                        padding: EdgeInsets.only(
                            left: withProperties ? inset + timelineDisclosureSize + 3 : clipEdgeWidth + 4,
                            right: 4),
                        child: Align(alignment: Alignment.centerLeft,
                          child: Row(children: [
                            Expanded(child: Upright(child: Text(name, style: t.small.copyWith(color: ink, fontSize: clipNameSize, fontFamilyFallback: timelineFontFallback),
                              maxLines: 1, overflow: TextOverflow.ellipsis))),
                            if (showLink)
                              glyph.LumitIcon(LumitIcons.link,
                                  size: linkedClipMarkWidth, colour: t.textSecondary),
                          ])),
                      ),
                    ),
                  ),
                if (frames.isNotEmpty)
                  Positioned.fill(
                    top: header,
                    child: IgnorePointer(
                      child: CustomPaint(painter: KeySummaryPainter(
                        frames: frames,
                        axis: TimelineAxis(
                            frames: widget.axis.frames,
                            width: widget.axis.perFrame * widget.axis.frames,
                            inset: 0),
                        ink: summaryInk(t),
                        shift: clip.startExact - clip.startFrame -
                            (moving && drag.grab == BarGrab.trimIn ? shift : 0),
                      )),
                    ),
                  ),
                if (withProperties)
                  Positioned(left: inset + crop + before, top: 0,
                      child: timelineLayerTwirl(t, 'seq-${clip.id}',
                          widget.propertiesOpen?.call(clip.id) ?? false,
                          () => widget.onClipProperties!(clip.id), height: header)),
              ],
            ),
        ),
      )))),
    );
  }

  MenuRow _menuRow(void Function(String) close, String answer, String label,
          {bool enabled = true, String? action}) =>
      MenuRow(
        key: ValueKey<String>('seq-menu-$answer'),
        enabled: enabled,
        onPressed: () => close(answer),
        child:
            MenuLabel(label, action: action, enabled: enabled),
      );

  bool get _clipsHeld => cutClipsHeld(
      Provider.of<LumitState>(context, listen: false).project);

  /// A Cut edit on this row, its refusal said on the status line, and the panel
  /// told when it went through.
  void _edit(BridgeCutResult Function() call) {
    final BridgeCutResult result;
    try {
      result = call();
    } catch (_) {
      return;
    }
    _ui?.reportCut(result);
    if (result == BridgeCutResult.done) widget.onChanged();
  }

  bool get _linked => _ui?.cutLinked.value ?? true;

  // --- The Cut clip menu, on this row --------------------------------------
  //
  // A clip here has the menu it has in the Cut timeline: the same rows over
  // the same commands, read against every track as Cut reads them, so its
  // links and its neighbours are the same ones.

  static final _trackIndex = Expando<({List<CutTrack> tracks, CutTrackIndex of})>();
  List<CutTrack> _cutTracks = const [];
  CutTrackIndex _cutTrackOf = const CutTrackIndex.empty();

  @override
  LumitUiState? get cutUi => _ui;
  @override
  List<CutTrack> get cutTracks => _cutTracks;
  @override
  CutTrackIndex get cutTrackOf => _cutTrackOf;
  @override
  Iterable<String> cutMatesOf(String id) => _cutTrackOf.expand([id])..remove(id);
  @override
  bool get cutPicksMany => true;
  @override
  bool cutHeard(CutTrack track, BridgeClip clip) => track.sound;
  @override
  Map<String, bool>? get cutSpeedShown => null;
  @override
  LayerReference? cutPasteTarget(LumitUiState ui) => widget.entry.layer;

  @override
  Set<String> get cutPicked => _ui?.timelineClipIds.value ?? const {};

  @override
  set cutPicked(Set<String> picked) {
    final primary = _ui?.cutClip.value?.clip.toString();
    _publishPick(picked, picked.contains(primary) ? primary : picked.firstOrNull);
  }

  void _publishPick(Set<String> picked, String? primary, {bool isolated = false}) {
    final ui = _ui;
    if (ui == null) return;
    if (primary == null) {
      ui.clearTimelineClips();
      return;
    }
    final at = _cutTrackOf[primary];
    if (at == null) return;
    final track = _cutTracks[at];
    final clip = track.clip(primary);
    if (clip == null) return;
    ui.selectTimelineClips(picked, primary: primary,
        scope: isolated ? ClipSelectionScope.individual : ClipSelectionScope.allTracks);
    ui.clearEffectSelection();
  }

  void _readTracks(LumitUiState ui) {
    final layers = ui.model.layers;
    final index = _trackIndex[layers] ??= () {
      final tracks = cutTimelineTracks(layers);
      return (tracks: tracks, of: CutTrackIndex(ui.model.placements, tracks));
    }();
    _cutTracks = index.tracks;
    _cutTrackOf = index.of;
  }

  /// The Cut clip menu for [clip], with this row's own cuts as a group of
  /// their own: what the layer's cuts are, copied without their media and
  /// put onto another Sequence layer.
  Future<void> _clipMenu(BridgeClip clip, Offset global, double x) async {
    final ui = _ui;
    final comp = widget.comp ?? ui?.selectedComp;
    if (ui == null || comp == null) return;
    _readTracks(ui);
    final layer = widget.entry.layer.internallayerId;
    CutTrack? track;
    for (final t in _cutTracks) {
      if (t.entry.layer.internallayerId == layer) track = t;
    }
    final now = track?.clip(clip.id.toString());
    if (track == null || now == null) return;
    final frame =
        widget.axis.frameAtExact(_xOf(now.startFrame.toInt()) + x);
    await openCutClipMenu(ui, comp, track, now, frame, global,
        speedEnvelopeRow: widget.onGraphHeight == null ? null : _speedEnvelopeMenuRow,
        extra: (close) => [
              MenuRow(
                key: const ValueKey('seq-menu-copy-row'),
                onPressed: () {
                  close(null);
                  sequenceShapeClipboard =
                      widget.entry.layer.copySequenceShape();
                },
                child: MenuLabel(l10n.clipCopyLayerCuts),
              ),
              MenuRow(
                key: const ValueKey('seq-menu-paste-shape'),
                enabled: sequenceShapeClipboard != null,
                onPressed: () {
                  close(null);
                  _pasteShape();
                },
                child: MenuLabel(l10n.clipPasteLayerCuts,
                    enabled: sequenceShapeClipboard != null),
              ),
            ]);
  }

  void _pasteShape() {
    final shape = sequenceShapeClipboard;
    if (shape == null) return;
    try {
      widget.entry.layer.pasteSequenceShape(text: shape);
    } catch (_) {
      // A locked layer refuses, and quietly.
    }
    widget.onChanged();
  }

  void _pasteAt(int frame) {
    final comp = widget.comp;
    if (comp == null) return;
    _edit(() {
      final paste = comp.cutPaste(
          atFrame: compFrameOf(widget.entry.layer, frame),
          target: widget.entry.layer);
      return paste.result;
    });
  }

  MenuRow _speedEnvelopeMenuRow(VoidCallback dismiss) {
    final visible = widget.graphHeight >= sequenceGraphMin;
    return MenuRow(
      key: const ValueKey('seq-menu-speed-envelope'),
      onPressed: () {
        dismiss();
        widget.onGraphHeight?.call(visible ? 0 : sequenceEnvelopeStrip);
      },
      child: MenuLabel(l10n.sequenceSpeedEnvelope, ticked: visible),
    );
  }

  Future<void> _groundMenu(Offset at, double x) async {
    final comp = widget.comp;
    final frame = widget.axis.frameAt(x);
    final isGap = _clips.any((clip) => clip.startFrame.toInt() > frame);
    final picked = await showMenuAt<String>(
      context: context,
      position: at,
      width: 210,
      rows: (close) => [
        if (comp != null) ...[
          _menuRow(close, 'paste', l10n.menuPaste,
              enabled: _clipsHeld, action: 'edit.paste'),
          _menuRow(close, 'close-gap', l10n.cutCloseGap, enabled: isGap),
          const MenuDivider(),
        ],
        if (widget.onGraphHeight != null && _clips.isNotEmpty)
          _speedEnvelopeMenuRow(() => close(null)),
        _menuRow(close, 'copy-row', l10n.clipCopyLayerCuts,
            enabled: _clips.isNotEmpty),
        _menuRow(close, 'paste-shape', l10n.clipPasteLayerCuts,
            enabled: sequenceShapeClipboard != null),
        const MenuDivider(),
        _menuRow(close, 'close', l10n.sequenceViewClose),
      ],
    );
    if (!mounted || picked == null) return;
    switch (picked) {
      case 'paste':
        _pasteAt(frame);
      case 'close-gap':
        _edit(() =>
            comp!.cutCloseGap(layer: widget.entry.layer, atFrame: frame));
      case 'paste-shape':
        _pasteShape();
      case 'copy-row':
        sequenceShapeClipboard = widget.entry.layer.copySequenceShape();
      case 'close':
        widget.onClose?.call();
    }
  }

  void _beginDrag(BridgeClip clip, BarGrab grab) {
    final ui = _ui;
    final revision = ui?.model.heldRevision;
    if (ui == null || revision == null || widget.comp != ui.selectedComp) return;
    final id = clip.id.toString();
    if (!cutPicked.contains(id) || HardwareKeyboard.instance.isAltPressed) {
      _pickClip(clip);
    }
    setState(() => _drag = _InlineDrag(clip, grab, revision, linkedForClip(id), pickedClipIds()));
  }

  void _shiftDrag(double delta) {
    final ui = _ui;
    final held = _drag;
    if (ui == null || held == null) return;
    if (ui.selectedComp != widget.comp || ui.model.heldRevision != held.revision) {
      _finishDrag();
      return;
    }
    final was = _draggedFrames(held.dx);
    held.dx += delta;
    final shift = _draggedFrames(held.dx);
    if (shift == was) return;
    setState(() {});
    if (shift == 0) {
      clipPreview.finish();
      return;
    }
    clipPreview.update(ui, held.revision, widget.entry.layer, held.clip, held.motion(shift));
  }

  void _finishDrag({bool commit = false}) {
    _dropRevision = clipPreview.finish(commit: commit);
    if (_dropRevision == null && mounted) setState(() => _drag = null);
  }
}

class _InlineDrag {
  final BridgeClip clip;
  final BarGrab grab;
  final int revision;
  final bool linked;
  final List<UuidValue> ids;
  double dx = 0;

  late final _selected = ids.toSet();

  bool carries(UuidValue id) =>
      clip.id == id || grab == BarGrab.move && _selected.contains(id);

  _InlineDrag(this.clip, this.grab, this.revision, this.linked, this.ids);

  BridgeSelectionEdit motion(int shift) => grab == BarGrab.move
      ? BridgeSelectionEdit.move(
          newLayer: false,
          clips: ids,
          grabbed: clip.id,
          byFrames: shift,
          linked: linked,
          copy: false,
          how: const BridgeCutMove(overlap: false, ripple: false, nudgeTicks: 0))
      : BridgeSelectionEdit.trim(
          clip: clip.id,
          startFrame: clip.startFrame + (grab == BarGrab.trimIn ? shift : 0),
          endFrame: clip.endFrame + (grab == BarGrab.trimOut ? shift : 0),
          linked: linked,
          ripple: false,
          overlap: false);
}

class _ClipCrop extends CustomClipper<Rect> {
  const _ClipCrop(this.left, this.right);
  final double left, right;

  @override
  Rect getClip(Size size) => Rect.fromLTRB(left, 0, math.max(left, size.width - right), size.height);

  @override
  bool shouldReclip(_ClipCrop oldClipper) => left != oldClipper.left || right != oldClipper.right;
}

class _InlineFace extends StatefulWidget {
  final double width;
  final bool enabled;
  final BarGrab? active;
  final Widget Function(bool?, Widget) frame;
  final Widget child;

  const _InlineFace({required this.width, required this.enabled,
    required this.active, required this.frame, required this.child});

  @override
  State<_InlineFace> createState() => _InlineFaceState();
}

class _InlineFaceState extends State<_InlineFace> {
  BarGrab? _over;

  void _point(double? x) {
    final hit = x == null ? null : barGrabAt(x, widget.width);
    if (_over != hit) setState(() => _over = hit);
  }

  @override
  Widget build(BuildContext context) {
    final grab = widget.enabled ? widget.active ?? _over : null;
    final edge = switch (grab) {
      BarGrab.trimIn => false,
      BarGrab.trimOut => true,
      _ => null,
    };
    return MouseRegion(
      cursor: !widget.enabled ? MouseCursor.defer
          : edge != null ? SystemMouseCursors.resizeLeftRight
          : widget.active == null ? SystemMouseCursors.grab : SystemMouseCursors.grabbing,
      onEnter: (e) => _point(e.localPosition.dx),
      onHover: (e) => _point(e.localPosition.dx),
      onExit: (_) => _point(null),
      child: widget.frame(edge, widget.child),
    );
  }
}

/// The opposed-fades pair over one overlap: the outgoing clip's ramp falls,
/// the incoming one's rises — the board's own X across the join. Straight
/// lines, as the board draws them; the mixer's ramps underneath are
/// equal-power quarter-sines, and the picture's job is to say *where the
/// fade is*, which the crossing does.
class _Dividers extends CustomPainter {
  const _Dividers(this.seams, this.ink);
  final List<(double, double)> seams;
  final Color ink;

  @override
  bool hitTest(Offset position) => false;

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()..color = ink;
    for (final (x, progress) in seams) {
      canvas.drawRect(Rect.fromLTWH(x - clipCutWidth / 2, 0,
          clipCutWidth, size.height * progress), paint);
    }
  }

  @override
  bool shouldRepaint(_Dividers old) => seams != old.seams || ink != old.ink;
}

class _CrossfadePainter extends CustomPainter {
  final Color line;

  const _CrossfadePainter({required this.line});

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = line
      ..strokeWidth = 1.2
      ..style = PaintingStyle.stroke;
    canvas.drawLine(Offset(0, 1), Offset(size.width, size.height - 1), paint);
    canvas.drawLine(Offset(0, size.height - 1), Offset(size.width, 1), paint);
  }

  @override
  bool shouldRepaint(_CrossfadePainter old) => old.line != line;
}

const double _dividerHeight = 5;

/// The grab bar along the bottom of a sequence view.
///
/// **Tracks the pointer exactly, and lands on whole rows.** The raw travel is
/// accumulated here and the *height* is snapped, rather than snapping each
/// delta — snapped deltas quietly lose the remainder on every frame, so the
/// divider drifts away from the mouse over a long drag. And it has to land on
/// rows: the lane's seams are ruled on the table's grid, so a view half a row
/// out puts a hairline through the middle of every layer below it.
class _GraphDivider extends StatefulWidget {
  final double height;
  final ValueChanged<double> onHeight;
  const _GraphDivider({required this.height, required this.onHeight});

  @override
  State<_GraphDivider> createState() => _GraphDividerState();
}

class _GraphDividerState extends State<_GraphDivider> {
  /// The height the gesture began at, and everything the pointer has
  /// travelled since — kept raw, so the snap is of the total.
  double? _from;
  double _travelled = 0;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return MouseRegion(
      cursor: SystemMouseCursors.resizeUpDown,
      child: GestureDetector(
        key: const ValueKey('seq-graph-divider'),
        behavior: HitTestBehavior.opaque,
        supportedDevices: dragDevices,
        onVerticalDragStart: (_) {
          _from = widget.height;
          _travelled = 0;
        },
        onVerticalDragUpdate: (d) {
          final from = _from ?? widget.height;
          _travelled += d.delta.dy;
          final wanted =
              (from + _travelled).clamp(sequenceGraphMin, sequenceGraphMax);
          // **A whole number of rows, divider included.** The divider lives
          // inside the graph's height rather than on top of it: adding its
          // five pixels to a row multiple made the layer's whole block five
          // pixels off the table's grid, so every row below an open view sat
          // slightly out of its own seams.
          final rows = (wanted / sequenceRow).round().clamp(1, 16);
          widget.onHeight(rows * sequenceRow);
        },
        onVerticalDragEnd: (_) => _from = null,
        onVerticalDragCancel: () => _from = null,
        onDoubleTap: () => widget.onHeight(sequenceEnvelopeStrip),
        onSecondaryTapDown: (d) => showMenuAt<void>(
          context: context,
          position: d.globalPosition,
          width: 160,
          rows: (close) => [
            MenuRow(
              key: const ValueKey('seq-graph-reset'),
              enabled: widget.height != sequenceEnvelopeStrip,
              onPressed: () {
                close(null);
                widget.onHeight(sequenceEnvelopeStrip);
              },
              child: MenuLabel(l10n.cutResetHeight,
                  enabled: widget.height != sequenceEnvelopeStrip),
            ),
          ],
        ),
        child: SizedBox(
          height: _dividerHeight,
          child: Center(
            child: Container(
              height: 1,
              margin: const EdgeInsets.symmetric(horizontal: 40),
              color: t.hairline,
            ),
          ),
        ),
      ),
    );
  }
}
