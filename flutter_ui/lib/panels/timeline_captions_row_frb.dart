import 'dart:math' as math;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter/rendering.dart' show RenderProxyBox, BoxHitTestResult;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/strings.dart';
import '../src/rust/api/layer.dart' show BridgeClip;
import '../state/os_keys.dart';
import '../state/caption_selection.dart';
import '../state/caption_tracks.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import '../widgets/escape_ladder.dart';
import 'timeline_clip.dart';
import 'timeline_extras_frb.dart';
import 'timeline_outline_row_frb.dart' show showLayerRowMenu;
import 'timeline_snap.dart';
import 'word_timing_frb.dart';

part 'timeline_caption_speech.dart';

BridgeRational _timeOf(double frame, int fpsNum, int fpsDen) =>
    BridgeRational(num: frame.round() * fpsDen, den: fpsNum);

const double captionSpeechHeight = 30;
const double _groupHeight = 11;
const double _jointGrip = 4;
double _speechHeight(bool open, double height) =>
    open ? (height - 18).clamp(0, captionSpeechHeight) : 0;

const double _edgeGrab = 6;

enum _Grab { body, start, end }

class CaptionsRowFrb extends StatefulWidget {
  final BridgeLayerEntry entry;
  final ClipPlacementMotion? motion;
  final CaptionTrack track;
  final TimelineAxis axis;
  final int fpsNum;
  final int fpsDen;

  final ScrollController? hScroll;

  final List<SnapTarget> snapTargets;
  final bool magnet;

  final bool showWords;
  final bool razor;
  final double Function(double x)? razorFrameAt;

  final VoidCallback onSelect;
  final VoidCallback onClose;

  final VoidCallback onChanged;

  const CaptionsRowFrb({
    super.key,
    required this.entry,
    this.motion,
    required this.track,
    required this.axis,
    required this.fpsNum,
    required this.fpsDen,
    this.hScroll,
    this.snapTargets = const [],
    this.magnet = true,
    this.showWords = true,
    this.razor = false,
    this.razorFrameAt,
    required this.onSelect,
    required this.onClose,
    required this.onChanged,
  });

  @override
  State<CaptionsRowFrb> createState() => _CaptionsRowFrbState();
}

class _CaptionsRowFrbState extends State<CaptionsRowFrb> {
  late final LumitUiState _ui;
  late final CaptionSelection _selection;
  late final Listenable _blocksRepaint;
  BridgeClip? _clip(UuidValue id) => _ui.model.placement(id.toString())?.clip;

  final DragEscape _escape = DragEscape();
  final DoubleTap _taps = DoubleTap();
  VoidCallback? _escapeRelease;

  /// Set while this row picks its layer, so that change is not read as
  /// something else being picked.
  bool _picking = false;

  int? _anchor;

  final _words = TimelineLabels(lines: 2);

  _CaptionDrag? _drag;
  _Grouping? _group;
  int? _overBoundary;
  int? _overJoint;
  int? _overWord;
  bool get _open => widget.showWords && widget.track.speech.isNotEmpty;
  double get _seam {
    final height = context.size?.height ?? 0;
    return height - _speechHeight(_open, height);
  }

  int? _boundary(Offset local) {
    if (_locked || widget.razor || local.dy > _groupHeight || local.dy >= _seam) return null;
    final axis = widget.axis;
    final track = widget.track;
    final i = track.boundaryBefore(axis.frameAtExact(local.dx));
    int? nearest;
    var distance = 6.0;
    for (final j in [i - 1, i]) {
      if (j < 0 || j >= track.boundaries.length) continue;
      final mark = track.boundaries[j];
      final dx = (axis.xOf(mark.frame) - local.dx).abs();
      if (dx <= distance) {
        nearest = mark.at;
        distance = dx;
      }
    }
    return nearest;
  }

  int? _joint(Offset local) {
    if (!_open || _locked || widget.razor || local.dy < _seam) return null;
    final track = widget.track;
    final axis = widget.axis;
    final i = track.speechBefore(axis.frameAtExact(local.dx));
    int? nearest;
    var distance = _jointGrip;
    for (final j in [i - 2, i - 1]) {
      if (!track.sharedEdge(j)) continue;
      final dx = (axis.xOf(track.speech[j].end) - local.dx).abs();
      if (dx <= distance) {
        nearest = j;
        distance = dx;
      }
    }
    return nearest;
  }

  final _snap = TimelineDragSnap();
  SnapTarget? _caught;
  Offset _down = Offset.zero;
  MouseCursor _cursor = SystemMouseCursors.basic;

  UuidValue get _layerId => widget.entry.layer.internallayerId;
  bool get _locked => widget.entry.info.switches.locked;
  bool get _pickIsOurs => _selection.timelineLayer == _layerId;

  @override
  void initState() {
    super.initState();
    _ui = Provider.of<LumitUiState>(context, listen: false);
    _selection = _ui.captionSelection;
    _blocksRepaint = Listenable.merge([
      _selection,
      if (widget.hScroll != null) widget.hScroll!,
    ]);
    _ui.selectedLayers.addListener(_onLayersPicked);
    _escapeRelease = EscapeLadder.register(EscapeRung.selection, () {
      if (!_pickIsOurs) return false;
      _selection.choose(_layerId, const {});
      _selection.timelineLayer = null;
      return true;
    });
  }

  @override
  void dispose() {
    _ui.selectedLayers.removeListener(_onLayersPicked);
    _escapeRelease?.call();
    _escape.dispose();
    _words.clear();
    super.dispose();
  }

  /// Anything else picked lets the captions go, for Delete's sake.
  void _onLayersPicked() {
    if (!_picking && _pickIsOurs) _selection.timelineLayer = null;
  }

  void _pickLayer() {
    _picking = true;
    widget.onSelect();
    _picking = false;
    _selection.timelineLayer = _layerId;
  }

  CaptionSegment? _hit(Offset local) {
    if (!_open || local.dy < _seam) return null;
    final i = widget.track.speechAt(widget.axis.frameAtExact(local.dx));
    return i == null ? null : widget.track.speech[i];
  }

  Future<void> _timeWord(int at, int index) async {
    if (_locked) return;
    final track = widget.track;
    final cue = track.cues[at];
    try {
      final apply = await captionWordTiming(context, widget.entry.layer, cue, index,
          before: at > 0 ? track.cues[at - 1].words.lastOrNull?.end : null,
          after: at + 1 < track.length ? track.cues[at + 1].words.firstOrNull?.start : null);
      if (!mounted || apply == null || _locked) return;
      final now = widget.track.unchanged(track, cue.index);
      if (now == null) {
        context.read<LumitState>().postNotice(l10n.speechWordsChanged, error: true);
        return;
      }
      _edit(() => apply(now));
    } catch (_) {
      if (mounted) context.read<LumitState>().postNotice(l10n.speechWordsChanged, error: true);
    }
  }

  _Grab _grabAt(CaptionSegment item, double x) {
    final left = widget.axis.xOf(item.start);
    final right = widget.axis.xOf(item.end);
    final edge = math.min(item.word == null ? _edgeGrab : 9.0, (right - left) / 3);
    if (x < left + edge) return _Grab.start;
    if (x > right - edge) return _Grab.end;
    return _Grab.body;
  }

  void _hover(PointerHoverEvent event) {
    final x = event.localPosition.dx;
    final at = _hit(event.localPosition);
    final boundary = _boundary(event.localPosition);
    final joint = _joint(event.localPosition);
    final word = !_locked && !widget.razor && at?.word != null
        ? widget.track.speechAt(widget.axis.frameAtExact(x)) : null;
    final cursor = boundary != null || joint != null ? SystemMouseCursors.resizeLeftRight
        : at == null || widget.razor || _locked
        ? SystemMouseCursors.basic
        : _grabAt(at, x) == _Grab.body
            ? SystemMouseCursors.grab
            : SystemMouseCursors.resizeLeftRight;
    if (cursor != _cursor || boundary != _overBoundary || joint != _overJoint || word != _overWord) {
      setState(() {
        _cursor = cursor;
        _overBoundary = boundary;
        _overJoint = joint;
        _overWord = word;
      });
    }
  }

  Set<int> get _picked =>
      _selection.layer == _layerId ? _selection.cues : const {};

  void _tap(TapUpDetails details) {
    final x = details.localPosition.dx;
    final hit = _hit(details.localPosition);
    final at = hit?.at;
    if (widget.razor) {
      if (_locked) return;
      final frame = widget.razorFrameAt?.call(x) ?? widget.axis.frameAtExact(x);
      if (_edit(() => widget.entry.layer.splitCueAt(
              at: _timeOf(frame, widget.fpsNum, widget.fpsDen))) &&
          at != null) {
        _splitAt(widget.track.cues[at].index);
      }
      return;
    }
    final twice = _taps.tap(at: details.localPosition, slop: kDoubleTapSlop);
    _pickLayer();
    if (at == null) {
      _selection.choose(_layerId, const {});
      if (twice && details.localPosition.dy < _seam) widget.onClose();
      return;
    }
    final cue = widget.track.cues[at];
    if (twice && hit != null) {
      _timeWord(at, hit.word!);
      return;
    }
    final keys = HardwareKeyboard.instance;
    final anchor = _anchor;
    if (keys.isShiftPressed && anchor != null && anchor < widget.track.length) {
      final (from, to) = anchor < at ? (anchor, at) : (at, anchor);
      _selection.choose(_layerId, {
        ..._picked,
        for (var i = from; i <= to; i++) widget.track.cues[i].index,
      });
      return;
    }
    if (keys.isControlPressed || keys.isMetaPressed) {
      final picked = {..._picked};
      if (!picked.remove(cue.index)) picked.add(cue.index);
      _selection.choose(_layerId, picked);
      _anchor = at;
      return;
    }
    _anchor = at;
    _selection.choose(_layerId, {cue.index});
    if (hit != null) {
      final first = (hit.start - 1e-7).ceil();
      _ui.scrubTo(switch (widget.axis) {
        ClockedAxis(:final clock, :final run) when run.backwards =>
          (clock.compWithin(hit.end, run) + 1e-3).floor() + 1,
        ClockedAxis(:final clock, :final run) =>
          (clock.compWithin(hit.start, run) - 1e-3).ceil(),
        _ => first < hit.end ? first : hit.start.floor(),
      });
    }
  }

  void _dragStart(DragStartDetails details) {
    final boundary = _boundary(_down);
    if (boundary != null) {
      _pickLayer();
      _group = _Grouping(widget.track, boundary);
      _escape.begin(_abandon);
      _moveTo(details.localPosition.dx);
      return;
    }
    final joint = _joint(_down);
    final item = joint == null ? _hit(_down) : widget.track.speech[joint];
    if (item == null || _locked || widget.razor) return;
    final cue = widget.track.cues[item.at];
    _pickLayer();
    if (!_picked.contains(cue.index)) {
      _selection.choose(_layerId, {cue.index});
      _anchor = item.at;
    }
    _snap.reset();
    _drag = _CaptionDrag(widget.track, item,
        joint == null ? _grabAt(item, _down.dx) : _Grab.end, _down.dx,
        next: joint == null ? null : widget.track.speech[joint + 1]);
    _escape.begin(_abandon);
    _moveTo(details.localPosition.dx);
  }

  void _dragUpdate(DragUpdateDetails details) => _moveTo(details.localPosition.dx);

  void _moveTo(double x) {
    final group = _group;
    if (group != null) {
      if (group.track != widget.track || _locked || !_escape.running) {
        _abandon();
        return;
      }
      setState(() => group.place(widget.axis.travel(_down.dx, x - _down.dx)));
      return;
    }
    final drag = _drag;
    if (drag == null || !_escape.running) return;
    if (drag.track != widget.track || _locked) {
      _abandon();
      return;
    }
    final item = drag.item;
    final raw = widget.axis.travel(
        widget.axis.xOf(drag.grab == _Grab.end ? item.end : item.start),
        x - drag.downX);
    final result = _snap.updateExact(
      raw, widget.axis.perFrame,
      [
        if (drag.grab != _Grab.end) item.start,
        if (drag.grab != _Grab.start) item.end,
      ],
      widget.snapTargets,
      widget.magnet && !snapSuspended(
          controlPressed: ctrlHeld()),
      exclude: (s) {
        final id = '$_layerId/cue/${drag.track.cues[item.at].index}';
        final next = drag.next;
        if (next != null) {
          final other = '$_layerId/cue/${drag.track.cues[next.at].index}';
          if (s.clipId == '$other/word/${next.word}' ||
              (s.frame == item.end && (s.clipId == id || s.clipId == other))) {
            return true;
          }
        }
        return s.clipId == (item.word == null ? id : '$id/word/${item.word}');
      },
    );
    final delta = item.word == null ? result.delta.roundToDouble() : result.delta;
    final step = drag.place(delta);
    setState(() {
      drag.dx = x - drag.downX;
      _caught = step == delta ? result.caught : null;
    });
  }

  void _abandon() {
    if (!mounted) return;
    setState(() {
      _drag = null;
      _group = null;
      _caught = null;
    });
  }

  void _commit() {
    final drag = _drag;
    final group = _group;
    _abandon();
    if (group != null && widget.track == group.track && !_locked && group.changed) {
      final first = group.track.cues[group.at].index;
      if (_edit(() => widget.entry.layer.setCaptionBoundary(first: first, leftWords: group.count))) {
        _selection.choose(_layerId, {first, if (!group.merged) first + 1});
      }
      return;
    }
    if (drag == null) return;
    if (drag.track != widget.track || _locked) return;
    final item = drag.item;
    if (drag.start == item.start && drag.end == item.end) return;
    final cue = drag.track.cues[item.at];
    final word = item.word;
    if (word != null) {
      final old = cue.words[word];
      BridgeRational time(double frame, double prior, BridgeRational original) {
        if (frame == prior) return original;
        final i = drag.track.speechBefore(item.start);
        if (frame == item.low && i > 0) return drag.track.wordAt(i - 1).end!;
        if (frame == item.high && i + 1 < drag.track.speech.length) {
          return drag.track.wordAt(i + 1).start!;
        }
        return BridgeRational(num: (frame / drag.track.fps * 48000000).round(), den: 48000000);
      }
      final end = time(drag.end, item.end, old.end!);
      if (drag.next != null) {
        _edit(() => widget.entry.layer.timeWordBoundary(index: cue.index, word: word, at: end));
      } else {
        _edit(() => widget.entry.layer.timeCueWord(
          index: cue.index, word: word,
          start: time(drag.start, item.start, old.start!), end: end,
        ));
      }
    }
  }

  void _splitAt(int cue) => _selection.choose(
      _layerId, {for (final i in _picked) i > cue ? i + 1 : i});

  bool _edit(void Function() call) {
    try {
      call();
    } catch (error) {
      Provider.of<LumitState>(context, listen: false)
          .postNotice(l10n.editFailed, error: true, cause: error);
      return false;
    }
    widget.onChanged();
    return true;
  }

  Future<void> _menu(TapDownDetails details) async {
    final hit = _hit(details.localPosition);
    final at = hit?.at;
    if (at == null) {
      _pickLayer();
      await showLayerRowMenu(context, _layerId, details.globalPosition);
      return;
    }
    final track = widget.track;
    final cue = track.cues[at];
    _pickLayer();
    if (!_picked.contains(cue.index)) {
      _selection.choose(_layerId, {cue.index});
      _anchor = at;
    }
    final playhead = _ui.frameOn(widget.entry.layer).toDouble();
    final canSplit =
        track.starts[at] < playhead && playhead < track.ends[at] && !_locked;
    final next =
        cue.canGroupNext && at + 1 < track.length && track.cues[at + 1].index == cue.index + 1;
    final raised = track.raised(at);
    int? timingWord = hit?.word;
    final picked = await showMenuAt<String>(
      context: context,
      position: details.globalPosition,
      rows: (close) {
        Widget row(String answer, String label, {bool enabled = true, int? review}) =>
            MenuRow(
              key: ValueKey<String>('tl-caption-menu-$answer'),
              enabled: enabled && !_locked,
              onPressed: () {
                if (review != null) timingWord = review;
                close(review == null ? answer : 'timing');
              },
              child:
                  MenuLabel(label, enabled: enabled && !_locked),
            );
        return [
          if (hit?.word case final word?)
            row('timing', cue.words[word].needsReview ? l10n.speechNeedsTiming : l10n.speechWordTiming)
          else
            for (final (i, word) in cue.words.indexed)
              if (word.needsReview || (word.start != null && word.end != null &&
                  (word.end!.num / word.end!.den - word.start!.num / word.start!.den) *
                      track.fps * widget.axis.perFrame < 13))
                row('review-$i',
                    '${word.needsReview ? l10n.speechNeedsTiming : l10n.speechWordTiming} ${word.text}',
                    review: i),
          row('split', l10n.captionsSplit, enabled: canSplit),
          row('join', l10n.captionsJoinNext, enabled: next),
          row('raise',
              raised ? l10n.captionsPutDown : l10n.captionsRaise),
          const MenuDivider(),
          row('delete', l10n.delete),
        ];
      },
    );
    if (!mounted || picked == null) return;
    final layer = widget.entry.layer;
    switch (picked) {
      case 'timing':
        if (widget.track == track && timingWord != null) await _timeWord(at, timingWord!);
      case 'split':
        if (_edit(() => layer.splitCueAt(
            at: _timeOf(playhead, widget.fpsNum, widget.fpsDen)))) {
          _splitAt(cue.index);
        }
      case 'join':
        _edit(() => layer.mergeCues(first: cue.index, count: 2));
        _selection.choose(_layerId, {cue.index});
      case 'raise':
        final which = _picked.contains(cue.index) ? _picked : {cue.index};
        _edit(() => layer.raiseCues(cues: which.toList(), raised: !raised));
      case 'delete':
        final gone = _picked.isEmpty ? {cue.index} : _picked;
        if (_edit(() => layer.removeCues(cues: gone.toList()))) {
          _selection.choose(_layerId, const {});
        }
    }
  }

  (double, double) _inView() {
    final axis = widget.axis;
    final scroll = widget.hScroll;
    final laid = scroll != null &&
        scroll.hasClients &&
        scroll.position.hasContentDimensions;
    final left = laid ? scroll.offset : 0.0;
    final width = laid ? scroll.position.viewportDimension : axis.width;
    return (axis.frameAtExact(left), axis.frameAtExact(left + width));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final drag = _drag;
    final label = t.labelColour(widget.entry.info.label);
    final text = t.small.copyWith(color: t.m.barLabel(label), height: 1.2);
    _words.update(text, Directionality.of(context));
    return _TimingTargets(
      hit: (p) => (_open && p.dy >= _seam) || _boundary(p) != null,
      child: MouseRegion(
      cursor: drag == null ? _cursor : SystemMouseCursors.grabbing,
      onHover: _hover,
      onExit: (_) {
        if (_overBoundary != null || _overJoint != null || _overWord != null) {
          setState(() => _overBoundary = _overJoint = _overWord = null);
        }
      },
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        supportedDevices: dragDevices,
        onTapUp: _tap,
        onSecondaryTapDown: _menu,
        onHorizontalDragDown: (d) => _down = d.localPosition,
        onHorizontalDragStart: _dragStart,
        onHorizontalDragUpdate: _dragUpdate,
        onHorizontalDragEnd: (_) {
          if (_escape.end()) {
            _commit();
          } else {
            _abandon();
          }
        },
        onHorizontalDragCancel: () {
          _escape.end();
          _abandon();
        },
        child: Stack(
          children: [
            Positioned.fill(
              child: RepaintBoundary(
                child: CustomPaint(
                  key: ValueKey<String>(
                      'tl-captions-${widget.entry.layer.internallayerId}'),
                  painter: _BlocksPainter(
                    track: widget.track,
                    axis: widget.axis,
                    inView: _inView,
                    picked: () => _picked,
                    drag: drag?.preview,
                    words: _words,
                    open: _open,
                    group: _group,
                    over: _overBoundary,
                    joint: _overJoint,
                    hoverWord: _overWord,
                    editable: !_locked && !widget.razor,
                    look: ClipLook(context, t.m),
                    label: label,
                    text: text,
                    motion: widget.motion,
                    clip: _clip,
                    repaint: Listenable.merge([_blocksRepaint, widget.motion?.clock]),
                  ),
                ),
              ),
            ),
            if (_caught case final caught?)
              Positioned(
                left: widget.axis.xOf(caught.frame) - 0.5,
                top: 0,
                bottom: 0,
                width: 1,
                child: IgnorePointer(child: ColoredBox(color: t.accent)),
              ),
            if (drag != null) _hint(drag),
          ],
        ),
      ),
    ));
  }

  Widget _hint(_CaptionDrag drag) {
    final from = drag.start.round();
    final to = drag.end.round();
    String seconds(double frame) => (frame / drag.track.fps).toStringAsFixed(3);
    final text = drag.item.word == null
        ? l10n.timelineBarDragHint(from, to, to - from)
        : '${seconds(drag.start)}–${seconds(drag.end)} ${l10n.unitSymbolSeconds}';
    final x = drag.downX + drag.dx;
    final pill = text.length * 5.0 + 8;
    return Positioned(
      key: const ValueKey<String>('tl-caption-drag-hint'),
      left: x + 8 + pill > widget.axis.width ? x - 8 - pill : x + 8,
      top: 1,
      child: Upright(child: HintPill(text: text)),
    );
  }
}

typedef _Dragged = ({int at, int? word, double start, double end, CaptionSegment? next});

class _CaptionDrag {
  final CaptionTrack track;
  final CaptionSegment item;
  final _Grab grab;
  final CaptionSegment? next;
  final double downX;
  double dx = 0;
  double start;
  double end;

  _CaptionDrag(this.track, this.item, this.grab, this.downX, {this.next})
      : start = item.start, end = item.end;

  _Dragged get preview => (at: item.at, word: item.word, start: start, end: end, next: next);

  double place(double delta) {
    final minimum = item.word == null ? 1.0 : track.speechTick;
    final low = grab == _Grab.end ? item.start + minimum - item.end : item.low - item.start;
    final high = grab == _Grab.start ? item.end - minimum - item.start
        : (next == null ? item.high : next!.end - minimum) - item.end;
    final step = delta.clamp(math.min(0.0, low), math.max(0.0, high)).toDouble();
    if (grab != _Grab.end) start = item.start + step;
    if (grab != _Grab.start) end = item.end + step;
    return step;
  }
}

class _BlocksPainter extends CustomPainter {
  _BlocksPainter({
    required this.track,
    required this.axis,
    required this.inView,
    required this.motion,
    required this.clip,
    required this.picked,
    required this.drag,
    required this.words,
    required this.open,
    required this.group,
    required this.over,
    required this.joint,
    required this.hoverWord,
    required this.editable,
    required this.look,
    required this.label,
    required this.text,
    super.repaint,
  });

  final CaptionTrack track;
  final TimelineAxis axis;
  final (double, double) Function() inView;
  final ClipPlacementMotion? motion;
  final BridgeClip? Function(UuidValue) clip;
  final Set<int> Function() picked;
  final _Dragged? drag;
  final TimelineLabels words;
  final bool open;
  final _Grouping? group;
  final int? over;
  final int? joint;
  final int? hoverWord;
  final bool editable;
  final ClipLook look;
  final Color label;
  final TextStyle text;

  @override
  void paint(Canvas canvas, Size size) {
    final (from, to) = inView();
    final lane = _speechHeight(open, size.height);
    if (lane >= 14) _paintSpeech(canvas, size, size.height-lane, from, to);
    if (editable && drag == null) _paintGroups(canvas, from, to);
  }

  @override
  bool shouldRepaint(_BlocksPainter old) =>
      old.motion != motion || old.track != track ||
      old.drag != drag ||
      old.axis != axis ||
      old.joint != joint || old.hoverWord != hoverWord || old.editable != editable ||
      old.open != open || group != null || old.group != null || old.over != over ||
      old.look != look ||
      old.label != label ||
      old.text != text;

  @override
  bool? hitTest(Offset position) => false;
}


class _TimingTargets extends SingleChildRenderObjectWidget {
  const _TimingTargets({required this.hit, required super.child});
  final bool Function(Offset) hit;
  @override
  _TimingBox createRenderObject(BuildContext context) => _TimingBox(hit);
  @override
  void updateRenderObject(BuildContext context, _TimingBox renderObject) {
    renderObject.hit = hit;
  }
}

class _TimingBox extends RenderProxyBox {
  _TimingBox(this.hit);
  bool Function(Offset) hit;
  @override
  bool hitTest(BoxHitTestResult result, {required Offset position}) =>
      size.contains(position) && hit(position) && super.hitTest(result, position: position);
}
