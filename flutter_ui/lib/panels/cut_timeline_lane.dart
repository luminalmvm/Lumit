// One track of the Cut timeline, painted.
//
// The clips are drawn rather than built: a two-hour comp has thousands of
// them, and a widget per clip is a layout per clip on every scroll. This
// painter is handed the track's sorted clips and draws only the ones in the
// stretch of time the lanes are showing, found by binary search, so a scroll
// or a zoom costs what is on screen rather than what the comp has.
//
// It takes no pointer. The panel's one listener over the lanes does the hit
// testing, through the same pure functions this draws from.

import 'dart:math' show max, min;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ValueListenable, listEquals, setEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeScalar_Keyframed;
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../icons/icons.dart' show iconSize;
import '../state/clip_key_times.dart';
import '../state/copies.dart' show shownClipLabel, shownClipStripName;
import 'clip_fades.dart' show clipFadeGain;
import 'copy_ends.dart';
import 'cut_silence.dart';
import 'cut_timeline_tracks.dart';
import 'cut_zoom_previews.dart';
import 'cut_track_panes.dart';
import 'cut_edit_motion.dart';
import 'cut_row_motion.dart';
import 'timeline_bar_frb.dart' show BarGrab, SummaryInk, SummaryMarks, paintSummaryFrames;
import 'timeline_disclosure.dart' show paintTimelineChevron;
import 'graph_painters.dart' show HandleDotPainter;
import 'timeline_clip.dart';
import 'timeline_extras_frb.dart'
    show
        ClockedAxis,
        TimelineAxis,
        clipEdgeWidth,
        paintUpright,
        runId,
        shownTime,
        timelineAudioTint;
import 'audio_timeline_clips_frb.dart'
    show audioClipGainY, audioClipHeader, clipGainWords, clipHolds;
import 'source_waveform.dart';
import 'waveform_frb.dart' show WaveformStyle;
import 'cut_color_strip.dart';

const double cutClipInset = 2;

/// How faint the outline of a clip's whole source is drawn behind its box
/// while an edge is pulled: the Timeline's own ghost, at the same strength.
const double cutReachAlpha = 0.25;

/// The composition glyph as a picture the painters can draw, made once by
/// the panel in the name colour, for the clips that play a composition.
typedef CutGlyph = ({ui.Picture picture, Size size, Color? tint});

/// The edges the pointer is over: the hovered clip's own and, while Linked is
/// on, the same edge of the clips linked to it, so it is plain both will
/// move. Over a fade handle [fade] says which end's, the start's when true,
/// and the handle is marked rather than the edge.
typedef CutHover = ({Set<String> clips, BarGrab grab, bool? fade, String? cut});

class CutTrackPainter extends CustomPainter {
  final CutTrack track;
  final ValueListenable<SilencePreview?>? silence;
  final bool spectral;
  final Set<String> openClips;
  final int stripRevision;
  final SummaryMarks layerMarks;
  final SummaryInk keyInk;

  /// This track's place in [tracks], which a move across tracks reads to
  /// draw the travelling clips on the track they will land on.
  final int index;
  final List<CutTrack> tracks;
  final CutMoveRows moveRows;
  final TimelineAxis axis;
  final double fps;

  /// The lanes' horizontal scroll: what decides which stretch is visible.
  /// Listened to, so a scroll repaints without a rebuild.
  final ScrollController hScroll;

  /// The picked clips by id, the drag in flight, the edges under the pointer,
  /// and the pictures fetched so far. The maps are the panel's own and are
  /// read live: the panel bumps the repaint notifier when one of them gains
  /// an answer.
  final Set<String> selected;
  final Set<String> Function() currentSelection;
  final ValueListenable<CutDrag?> drag;
  final ValueListenable<CutHover?> hover;

  final ValueListenable<String?> overClip;
  final CutColorStrips strips;
  final SourceWaveViews sourceWaves;
  final WaveformStyle waveformStyle;
  final ValueListenable<SourceWaveQuery?>? busWave;

  /// The clips on picture tracks that play something with no picture, by
  /// id. They draw as sound clips do.
  final Set<String> soundOnPicture;

  final CutGlyph? compGlyph;
  final CutGlyph? linkGlyph;

  /// A laid-out name, cached by the panel across every track.
  final TimelineLabels nameOf;


  /// Whether the fade handles are drawn: with the Select tool, which is the
  /// one that drags them.
  final bool handles;

  /// The clip an effect or a preset in hand is over, by id, which is ringed
  /// so it is plain where the drop will land.
  final ValueListenable<String?> dropOn;

  final ValueListenable<({String clip, double db})?> gain;

  final List<String> blendNames;

  final ClipLook look;
  final ClipLook soundLook;
  final BoxDecoration chip;
  late final Color _label = look.m.t.labelColour(track.entry.info.label);
  late final Color _soundLabel =
      timelineAudioTint(look.m.t, track.entry.info.label);
  double get radius => look.m.timeline.barRadius;

  final List<double> tops;
  final CutZoomPreviews? zoomPreviews;
  final ClipSelectionMotion? selectionMotion;
  final String? selectedCut;
  final ({String row, int start, int end})? gap;
  final CutEditMotion? motion;
  final CutDragMotion? flight;
  final CutFlightOverlay? overlay;
  final CutRowMotion? disclosure;

  CutTrackPainter({
    this.tops = const [],
    this.zoomPreviews,
    this.selectionMotion,
    this.selectedCut,
    this.gap,
    this.motion,
    this.flight,
    this.overlay,
    this.disclosure,
    required this.track,
    this.silence,
    this.spectral = false,
    this.openClips = const {},
    this.stripRevision = 0,
    required this.layerMarks,
    required this.keyInk,
    required this.index,
    required this.tracks,
    required this.moveRows,
    required this.axis,
    required this.fps,
    required this.hScroll,
    required this.selected,
    required this.currentSelection,
    required this.drag,
    required this.hover,
    required this.overClip,
    required this.strips,
    required this.sourceWaves,
    required this.waveformStyle,
    this.busWave,
    required this.soundOnPicture,
    required this.compGlyph,
    required this.linkGlyph,
    required this.nameOf,
    required this.handles,
    required this.dropOn,
    required this.gain,
    required this.blendNames,
    required this.look,
    required this.soundLook,
    required this.chip,
    required Listenable repaint,
  }) : super(repaint: repaint);

  @override
  void addListener(VoidCallback listener) {
    super.addListener(listener);
    overlay?.rows.putIfAbsent(index, () => {}).add(this);
  }

  @override
  void removeListener(VoidCallback listener) {
    if (overlay?.rows[index] case final all?) {
      all.remove(this);
      if (all.isEmpty) overlay?.rows.remove(index);
    }
    super.removeListener(listener);
  }

  ClockedAxis? get _clocked => switch (axis) {
        final ClockedAxis on => on,
        _ => null,
      };

  bool get _back => _clocked?.mirrored ?? false;

  (double, double) _view(double left, double width) {
    if (!hScroll.hasClients) return (left, width);
    final wide = hScroll.position.viewportDimension;
    return (_back ? axis.width - hScroll.offset - wide : hScroll.offset, wide);
  }

  @override
  void paint(Canvas canvas, Size size) {
    // Held to the lane: a trimmed clip's source outline can reach back past
    // frame zero, and unclipped it drew over the track names.
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    final (left, width) = _view(0, size.width);
    if (hScroll.hasClients) {
      canvas.clipRect(Rect.fromLTWH(left, 0, width, size.height));
    }
    if (gap case final selected?) {
      final rect = Rect.fromLTRB(axis.xOf(selected.start), cutClipInset,
          axis.xOf(selected.end), size.height - cutClipInset);
      final box = RRect.fromRectAndRadius(rect, Radius.circular(radius));
      canvas.drawRRect(box, Paint()..color = look.m.inkAt(.11));
      canvas.drawRRect(box.deflate(.5), Paint()
        ..color = look.m.inkAt(.55)
        ..style = PaintingStyle.stroke);
    }
    _paintLane(canvas, size);
    if (silence?.value case final preview?) {
      _paintSilence(canvas, size, preview);
    }
    if (dropOn.value == track.id) {
      canvas.drawRect(Rect.fromLTWH(left, 0, width, size.height).deflate(0.5),
          Paint()..color = look.m.drop..style = PaintingStyle.stroke);
    }
    canvas.restore();
  }

  void _paintSilence(Canvas canvas, Size size, SilencePreview preview) {
    final (view, width) = _view(0, size.width);
    final from = axis.frameAtExact(view).floor();
    final to = axis.frameAtExact(view + width).ceil();
    final (first, last) = track.window(from, to);
    final colour = look.m.t.error;
    final fill = Paint()..color = colour.withValues(alpha: 0.36);
    final edge = Paint()..color = colour..strokeWidth = 1.5;
    final spans = preview.spans;
    for (var i = first; i < last; i++) {
      final clip = track.clips[i];
      if (track.holdsRipple(null) && !preview.clips.contains(clip.id.toString())) continue;
      final start = max(from, clip.startFrame);
      final end = min(to, clip.endFrame);
      var lo = 0, hi = spans.length;
      while (lo < hi) {
        final mid = (lo + hi) ~/ 2;
        if (spans[mid].endFrame <= start) {
          lo = mid + 1;
        } else {
          hi = mid;
        }
      }
      for (var j = lo; j < spans.length && spans[j].startFrame < end; j++) {
        final s = spans[j];
        final box = Rect.fromLTRB(axis.xOf(max(clip.startFrame, s.startFrame)),
            cutClipInset, axis.xOf(min(clip.endFrame, s.endFrame)), size.height - cutClipInset);
        canvas.drawRect(box, fill);
        canvas.drawLine(box.topLeft, box.bottomLeft, edge);
        canvas.drawLine(box.topRight, box.bottomRight, edge);
      }
    }
  }

  void _paintLane(Canvas canvas, Size size) {
    final (viewLeft, viewWidth) = _view(0, size.width);
    final held = drag.value;
    final locked = track.entry.info.switches.locked;
    final rippleHeld = track.holdsRipple(held);
    final overwrite = held != null &&
        !locked &&
        !held.overlap &&
        held.grab == BarGrab.move &&
        held.tool != CutTool.slip &&
        held.tool != CutTool.slide &&
        (held.shift != 0 || held.sub != 0 || held.destination != null);
    // A dragged clip may be entering from outside the window, so the window
    // is widened by the travel.
    final slack = held == null ? 0 : held.shift.abs();
    final from = axis.frameAtExact(viewLeft).floor() - slack;
    final to = axis.frameAtExact(viewLeft + viewWidth).ceil() + slack;
    // A move across tracks: the travelling clips of the grabbed clip's kind
    // leave their own track and are drawn on the one they will land on.
    final target = held?.destination;
    final crossing = target != null && moveRows.moved(target, index) != index;
    final incoming = crossing ? moveRows.moved(target, index, reverse: true) : null;
    final mark = hover.value;
    if (track.clips.isEmpty && (!track.takesClips || track.layerWave)) {
      _plainBar(canvas, size, held, rippleHeld);
    } else {
      final (lo, hi) = track.window(from, to);
      // Each visible clip's span with the drag in it, read again by the
      // joins and the fades below; null for a clip crossing to another
      // track, which has left this one.
      final moving = held == null && motion?.affects(track.id) == true;
      if (moving) {
        for (final gone in motion!.removed(track.id)) {
          final (x, w) = cutPlacedBox(axis, gone, sound: track.sound);
          final kept = motion!.keptPrefix(gone);
          final prefix = kept * axis.perFrame;
          if (prefix >= w) continue;
          _clipBox(canvas, gone, (gone.startFrame + kept, gone.endFrame), Rect.fromLTWH(x + prefix, cutClipInset, w - prefix,
              size.height - cutClipInset * 2), null, null, sound: _isSound(track, gone),
              leaving: true, crop: prefix);
        }
      }
      final stable = held == null && !moving && flight?.held == null;
      final spans = stable ? null : <(num, num)?>[
        for (var i = lo; i < hi; i++)
          flight?.carries(track.clips[i]) == true ||
                  crossing && held!.clips.contains(track.clips[i].id.toString())
              ? null
              : moving
                  ? motion!.span(track.clips[i])
                  : cutDraggedSpan(track.clips[i], held, locked: rippleHeld),
      ];
      (num, num)? spanAt(int i) {
        if (spans != null) return spans[i - lo];
        final clip = track.clips[i];
        return (clip.startFrame, clip.endFrame);
      }

      bool touches(int i, num end, num next) {
        if (end != next) return false;
        final left = track.clips[i], right = track.clips[i + 1];
        if (!_isSound(track, right)) return true;
        final gap = (right.startExact - right.startFrame) - (left.endExact - left.endFrame);
        return (gap * axis.perFrame).abs() < .5;
      }

      // Copies being laid: the originals stay where they were.
      if (held != null && held.copy && held.grab == BarGrab.move) {
        for (var i = lo; i < hi; i++) {
          final clip = track.clips[i];
          if (!held.clips.contains(clip.id.toString())) continue;
          final sound = _isSound(track, clip);
          final (left, width) = cutPreviewBox(axis,
              clip, (clip.startFrame.toInt(), clip.endFrame.toInt()), null,
              sound: sound);
          if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
          _clipBox(
              canvas,
              clip,
              (clip.startFrame, clip.endFrame),
              Rect.fromLTWH(
                  left, cutClipInset, width, size.height - cutClipInset * 2),
              null,
              mark,
              sound: sound);
        }
      }
      final previews = stable && zoomPreviews?.active == true ? zoomPreviews : null;
      final lifted = <int>[];
      final corners = <(double, bool, double)>[];
      final edges = ClipEdgeRuns(canvas, size.height, inset: cutClipInset);
      final drop = dropOn.value;
      final level = gain.value?.clip;
      for (var n = lo; n < hi + lifted.length; n++) {
        final above = n >= hi;
        final i = above ? lifted[n - hi] : n;
        final clip = track.clips[i];
        if (!above && overwrite && held.clips.contains(clip.id.toString())) {
          lifted.add(i);
          continue;
        }
        final sound = _isSound(track, clip);
        final preview = spans?[i - lo];
        if (!stable && (preview == null || moving && motion!.travels(clip))) continue;
        final (left, width) = preview == null
            ? cutPlacedBox(axis, clip, sound: sound)
            : cutPreviewBox(axis, clip, preview, held, sound: sound);
        if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
        previews?.flushOverlap(canvas, left);
        if (width <= clipDetailWidth && (!moving || !motion!.partlyShown(clip))) {
          final id = clip.id.toString();
          if (held?.clips.contains(id) != true && mark?.clips.contains(id) != true &&
              drop != id && level != id) {
            edges.add(left, width, _thinColour(clip, sound: sound));
            continue;
          }
        }
        edges.flush();
        const inset = cutClipInset;
        final box = Rect.fromLTWH(left, inset, width, size.height - inset * 2);
        final span = preview ?? (clip.startFrame, clip.endFrame);
        if (above) {
          canvas.drawRect(box, Paint()..color = look.m.sunk);
        }
        final fades = _fades(clip, box, held, mark, span,
            i > lo ? spanAt(i - 1)?.$2 : null,
            i + 1 < hi ? spanAt(i + 1)?.$1 : null, corners);
        _clipBox(canvas, clip, span, box, held, mark, sound: sound, fades: fades,
            crop: moving ? motion!.leadingCrop(clip) * axis.perFrame : 0,
            animate: moving, previews: previews);
        if (moving) {
          final closing = motion!.closing(clip);
          if (closing != null) {
            _cutLine(canvas, axis.xOf(closing.$1), size.height, closing.$2);
          }
        }
      }
      edges.flush();
      previews?.flush(canvas);
      // Where two clips overlap the overlap is the transition, a dissolve
      // on a picture track and a crossfade on a sound track: the join,
      // drawn as an X across the stretch both play, each side in the curve
      // it takes. A dissolve shows the outgoing picture at what the incoming
      // one leaves, so both its sides follow the incoming clip's shape.
      final paint = Paint()
        ..color = look.guide
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke;
      final top = cutClipInset + 3;
      final foot = size.height - cutClipInset - 3;
      final step = axis.perFrame;
      for (var i = lo; i < hi - 1; i++) {
        final left = track.clips[i], right = track.clips[i + 1];
        final outgoing = spans?[i - lo], incomingSpan = spans?[i + 1 - lo];
        if (!stable && (outgoing == null || incomingSpan == null)) continue;
        final end = outgoing?.$2 ?? left.endFrame;
        final next = incomingSpan?.$1 ?? right.startFrame;
        if (next > end || next == end &&
            ((end - (outgoing?.$1 ?? left.startFrame)) * step < 5 ||
             ((incomingSpan?.$2 ?? right.endFrame) - next) * step < 5)) {
          continue;
        }
        if (moving && motion!.transientJoin(track.clips[i], track.clips[i + 1])) continue;
        if (touches(i, end, next)) {
          final incoming = right;
          final sound = _isSound(track, incoming);
          final fraction = sound ? incoming.startExact - incoming.startFrame : 0;
          final x = axis.xOf(next + fraction);
          final id = incoming.id.toString();
          if (selectedCut == id || mark?.cut == id) {
            final active = selectedCut == id;
            final ink = active ? look.m.t.accent : look.m.inkAt(.8);
            final line = Paint()..color = ink..strokeWidth = active ? 2 : 1;
            final center = size.height / 2;
            canvas.drawLine(Offset(x, cutClipInset), Offset(x, size.height - cutClipInset), line);
            for (final side in [-1, 1]) {
              final tip = Offset(x + 5 * side, center);
              for (final dy in [-3.0, 3.0]) {
                canvas.drawLine(tip, Offset(x + 2 * side, center + dy), line);
              }
            }
          } else {
            _cutLine(canvas, x, size.height, moving ? motion!.seam(incoming) : 1);
          }
        }
        if (next >= end) continue;
        // A dragged clip dropped over a neighbour overwrites it unless Auto
        // crossfade is on, so there is no transition to draw.
        if (held != null &&
            held.grab == BarGrab.move &&
            held.tool != CutTool.slip &&
            (held.shift != 0 || held.destination != null) &&
            !held.overlap &&
            held.clips.contains(track.clips[i].id.toString()) !=
                held.clips.contains(track.clips[i + 1].id.toString())) {
          continue;
        }
        if (!track.sound && track.clips[i + 1].transition != null) continue;
        final a = axis.xOf(next);
        final b = axis.xOf(end);
        final at = Rect.fromLTRB(a, top - 2, b, foot + 2);
        final face = chip.createBoxPainter();
        face.paint(canvas, at.topLeft, ImageConfiguration(size: at.size));
        face.dispose();
        final out = track.clips[i].fadeOut.shape;
        final into = track.clips[i + 1].fadeIn.shape;
        final falling = Path()..moveTo(a, top);
        final rising = Path()..moveTo(a, foot);
        const steps = 16;
        for (var k = 1; k <= steps; k++) {
          final u = k / steps;
          final x = a + (b - a) * u;
          final gain = clipFadeGain(into, u);
          final left = track.sound ? clipFadeGain(out, 1 - u) : 1 - gain;
          falling.lineTo(x, foot - left * (foot - top));
          rising.lineTo(x, foot - gain * (foot - top));
        }
        canvas.drawPath(falling, paint);
        canvas.drawPath(rising, paint);
      }
      for (final (x, lit, reveal) in corners) {
        _handle(canvas, x, lit: lit, reveal: reveal);
      }
    }
    if (incoming == null || held == null) return;
    final other = tracks[incoming];
    final (lo, hi) = other.window(from, to);
    for (var i = lo; i < hi; i++) {
      final clip = other.clips[i];
      if (!held.clips.contains(clip.id.toString()) || flight?.carries(clip) == true) continue;
      final sound = _isSound(other, clip);
      final span = cutDraggedSpan(clip, held);
      final (left, width) = cutPreviewBox(axis, clip, span, held, sound: sound);
      if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
      final box = Rect.fromLTWH(
          left, cutClipInset, width, size.height - cutClipInset * 2);
      if (overwrite) canvas.drawRect(box, Paint()..color = look.m.sunk);
      _clipBox(canvas, clip, span, box, held, null, sound: sound);
    }
  }

  /// Whether [clip] on [on] draws as sound: every clip on a sound track,
  /// and one that plays no picture on a picture track.
  bool _isSound(CutTrack on, BridgeClip clip) =>
      on.sound || soundOnPicture.isNotEmpty && soundOnPicture.contains(clip.id.toString());

  Color _labelOf(BridgeClip clip, {bool sound = false}) => switch (shownClipLabel(clip)) {
    final own? => look.m.t.labelColour(own),
    null => sound ? _soundLabel : _label,
  };

  /// The fades at the ends nothing overlaps, drawn as the Audio timeline
  /// draws a fade: the ramp the clip follows to transparent or to silence,
  /// rising into the clip and falling out of it, with the quiet room under
  /// it filled. An end inside an overlap is the transition and has its X.
  /// Over the visible clips alone, with the drag carried into their spans,
  /// and a fade handle's travel into its ramp. Then the handles, one at each
  /// end outside an overlap, standing on the ramp's inner end.
  (double, double) _fades(BridgeClip clip, Rect box, CutDrag? held, CutHover? mark,
      (num, num) span, num? before, num? after, List<(double, bool, double)> corners) {
    if (fps <= 0 || held == null && (motion?.partlyShown(clip) == true ||
        !track.hasFades && (!handles || box.width < cutFadeHandleMinWidth))) {
      return (0, 0);
    }
    final picked = currentSelection();
    final over = overClip.value;
    final width = box.width;
    final id = clip.id.toString();
    final mine = held != null && held.clips.contains(id);
    final lit = mark != null && mark.clips.contains(id);
    final active = lit || mine || over == id || picked.contains(id);
    final reveal = mine ? 1.0 : selectionMotion?.handle(id, picked.contains(id)) ??
        (active ? 1.0 : 0.0);
    if (reveal == 0 && !track.hasFades && !active) return (0, 0);
    final overBefore = before != null && before > span.$1;
    final overAfter = after != null && after < span.$2;
    double fadeWidth(bool into) {
      final target = cutFadeWidth(clip, axis, width, fps, into: into,
          shift: mine && held.fade == into ? held.shift : 0);
      final old = held == null ? motion?.prior(clip) : null;
      if (old == null) return target;
      final start = cutFadeWidth(old, axis, width, fps, into: into);
      return start + (target - start) * motion!.progress;
    }
    final into = overBefore ? 0.0 : fadeWidth(true);
    final out = overAfter ? 0.0 : fadeWidth(false);
    if (handles && width >= cutFadeHandleMinWidth) {
      if (!overBefore && clip.transitionIn == null && (reveal > 0 || into > 0)) {
        corners.add((box.left + cutFadeOffset(into, before == span.$1),
            lit && mark.fade == true, into > 0 ? 1.0 : reveal));
      }
      if (!overAfter && clip.transitionOut == null && (reveal > 0 || out > 0)) {
        corners.add((box.right - cutFadeOffset(out, after == span.$2),
            lit && mark.fade == false, out > 0 ? 1.0 : reveal));
      }
    }
    return (into, out);
  }

  void _paintFade(Canvas canvas, Rect box, BridgeClip clip,
      double length, {required bool rising, required bool sound}) {
    if (length <= 0) return;
    final left = rising ? box.left : box.right - length;
    final right = rising ? box.left + length : box.right;
    final bottom = box.bottom;
    final live = gain.value;
    final db = live != null && live.clip == clip.id.toString() ? live.db : clip.gainDb;
    final top = sound
        ? min(bottom, box.top - cutClipInset + audioClipGainY(db, box.height + 2 * cutClipInset))
        : box.top;
    final shape = (rising ? clip.fadeIn : clip.fadeOut).shape;
    final curve = Path()..moveTo(left, rising ? bottom : top);
    const steps = 24;
    for (var i = 1; i <= steps; i++) {
      final u = i / steps;
      final level = clipFadeGain(shape, rising ? u : 1 - u);
      curve.lineTo(left + (right - left) * u, bottom - level * (bottom - top));
    }
    final curves = look.m.t.curve;
    final colour = rising || curves.length < 2 ? curves.first : curves[1];
    canvas.drawPath(
      Path.from(curve)
        ..lineTo(right, bottom)
        ..lineTo(left, bottom)
        ..close(),
      Paint()..color = colour.withValues(alpha: 0.14),
    );
    canvas.drawPath(
      curve,
      Paint()
        ..color = colour
        ..strokeWidth = 1.2
        ..style = PaintingStyle.stroke,
    );
  }

  void _handle(Canvas canvas, double x, {required bool lit, required double reveal}) {
    final side = lit ? 9.0 : 7.0;
    canvas.save();
    canvas.translate(x, 5.5);
    canvas.scale(reveal);
    canvas.translate(-side / 2, -side / 2);
    HandleDotPainter(
      colour: look.m.ink,
      fill: lit ? look.m.ink : look.m.sunk,
      hovered: lit,
    ).paint(canvas, Size.square(side));
    canvas.restore();
  }

  /// A layer with no clips: one bar from its in point to its out point. A
  /// ripple carries it along when it starts at or after the rippled frame,
  /// as the engine carries a layer of any other kind.
  void _plainBar(Canvas canvas, Size size, CutDrag? held, bool locked) {
    final info = track.entry.info;
    // A bus carries sound for the whole comp, whatever its in and out.
    final bus = track.bus;
    var start = bus ? 0 : info.inFrame.toInt();
    var end = bus ? axis.outputFrames : info.outFrame.toInt();
    final ripple = locked || bus ? 0 : cutRippleOf(held);
    if (ripple != 0 && start >= held!.rippleFrom!) {
      start += ripple;
      end += ripple;
    }
    final (left, width) = cutClipBox(axis, start, end);
    final box =
        Rect.fromLTWH(left, cutClipInset, width, size.height - cutClipInset * 2);
    final label = track.below ? _soundLabel : _label;
    final quiet = _quiet(sound: track.below);
    final face = track.below ? soundLook : look;
    final shape = face.fill(canvas, box, label, muted: quiet);
    canvas.save();
    canvas.clipRRect(shape);
    // A layer's own sound row: its wave under its name. The peaks are on the
    // layer's clock, which starts where its source does. A bus's mix is on
    // the comp's.
    final own = track.layerWave;
    if ((own || bus) && !spectral) {
      _drawWave(canvas, track.id, start, box, label, gainDb: bus ? 0 : info.audioGainDb);
    }
    final strip = own || bus ? _soundHeader(box) : 0.0;
    final header = layerMarks.frames.isEmpty ? strip : clipKeyHeader(box.height, strip);
    if (header > 0 || !(own || bus)) {
      _name(canvas, info.name, box,
          ink: face.ink(label, quiet),
          gainDb: 0,
          from: clipEdgeWidth + 4,
          band: header > 0 ? header : null);
    }
    paintSummaryFrames(canvas, Rect.fromLTRB(box.left, box.top + header, box.right, box.bottom),
        axis, layerMarks.frames, keyInk, shift: bus ? 0 : (start - info.inFrame).toDouble(),
        shapes: layerMarks.shapes);
    canvas.restore();
    face.marks(canvas, box, label, muted: quiet);
  }

  bool _quiet({required bool sound}) {
    final s = track.entry.info.switches;
    return !(sound ? s.audible : s.visible);
  }

  /// The outline of the clip's whole source behind its box while an edge is
  /// pulled or the frames slipped: a hairline and nothing inside it, the
  /// Timeline's own ghost, so what shows past each end is what is left to
  /// pull out.
  void _reach(Canvas canvas, BridgeClip clip, Rect box, CutDrag held) {
    final reach = cutReachSpan(clip, held);
    if (reach == null) return;
    final (left, width) = cutClipBox(axis, reach.$1, reach.$2);
    canvas.drawRRect(
      RRect.fromRectAndRadius(
          Rect.fromLTWH(left, box.top, width, box.height),
          Radius.circular(radius)),
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = 1
        ..color = _label.withValues(alpha: cutReachAlpha),
    );
  }

  /// [band] is how much of the box's height the name line has, from its top:
  /// all of it for a picture clip, and the header a sound clip keeps above its
  /// wave.
  /// The clip's name, and after it its own level while that is off 0 dB, as
  /// the Audio timeline has it. A long name gives way to the level.
  void _name(Canvas canvas, String name, Rect box,
      {required double from,
      required Color ink,
      required double gainDb,
      double? band,
      double room = 0}) {
    final end = box.right - 1 - room;
    if (name.isEmpty || end - box.left - from < 12) return;
    final level =
        gainDb.abs() >= 0.05 ? nameOf(clipGainWords(gainDb)) : null;
    const pad = 4.0;
    final chipWide = level == null ? 0.0 : level.width + pad * 2;
    final shows = level != null && end - box.left - from >= chipWide + 16;
    final nameEnd = shows ? end - chipWide - 3 : end;
    final text = nameOf(name, ink, nameEnd - box.left - from);
    final at = Offset(
        box.left + from, box.top + ((band ?? box.height) - text.height) / 2);
    canvas.save();
    canvas.clipRect(
        Rect.fromLTRB(box.left + 1, box.top + 1, nameEnd, box.bottom - 1));
    paintUpright(canvas, axis, text, at);
    canvas.restore();
    if (!shows) return;
    final left = min(at.dx + text.width + 4, end - chipWide);
    final high = min(level.height + 2, (band ?? box.height) - 2);
    final chip = Rect.fromLTWH(left,
        box.top + ((band ?? box.height) - high) / 2, chipWide, high);
    canvas.drawRRect(RRect.fromRectAndRadius(chip, Radius.circular(radius)),
        Paint()..color = look.m.raised.withValues(alpha: 0.9));
    paintUpright(canvas, axis, level,
        Offset(chip.left + pad, chip.top + (high - level.height) / 2));
  }

  /// The header a sound clip keeps for its name above its wave, the Audio
  /// timeline's own, or none on a row too short to hold both.
  double _soundHeader(Rect box) =>
      box.height >= audioClipHeader * 2 ? audioClipHeader : 0;

  void _cutLine(Canvas canvas, double x, double height, double progress) {
    if (progress <= 0) return;
    canvas.drawRect(
        Rect.fromLTWH(x - clipCutWidth / 2, cutClipInset, clipCutWidth,
            (height - cutClipInset * 2) * progress),
        Paint()..color = clipCutInk(look.m));
  }

  void _clipBox(Canvas canvas, BridgeClip clip, (num, num) span, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, bool leaving = false, double crop = 0,
      bool animate = false, (double, double)? fades, CutZoomPreviews? previews}) {
    var endCrop = 0.0;
    if (leaving || animate) {
      final (view, wide) = _view(box.left, box.width);
      endCrop = motion!.hiddenEnd(clip, axis.perFrame, box.left, box.width,
          view, view + wide, leaving: leaving);
      if (endCrop >= box.width) return;
    }
    if (crop > 0 || endCrop > 0) {
      canvas.save();
      canvas.clipRect(Rect.fromLTRB(box.left, box.top, box.right - endCrop, box.bottom));
      box = Rect.fromLTRB(box.left - crop, box.top, box.right, box.bottom);
      span = (span.$1 - crop / axis.perFrame, span.$2);
    }
    fades ??= fps <= 0 ? (0.0, 0.0) : (
      cutFadeWidth(clip, axis, box.width, fps, into: true),
      cutFadeWidth(clip, axis, box.width, fps, into: false),
    );
    final local = clip.stripFrames(fps);
    final keyed = local.isNotEmpty || layerMarks.frames.isNotEmpty;
    if (previews != null && !box.isEmpty &&
        box.width < 104 && clip.copy == null && !keyed && _clocked == null &&
        !spectral && clip.solid == null && !clip.sourceIsComp &&
        !clip.sourceIsAdjustment && !clip.retimed &&
        fades.$1 == 0 && fades.$2 == 0) {
      final id = clip.id.toString();
      final source = sound ? sourceWaves.previewOf(id) : strips.previewOf(id);
      final (view, wide) = _view(box.left, box.width);
      if (source != null && box.left >= view && box.right <= view + wide &&
          !currentSelection().contains(id) && overClip.value != id &&
          mark?.clips.contains(id) != true && dropOn.value != id &&
          gain.value?.clip != id && (selectionMotion?.amount(id, false) ?? 0) == 0 &&
          (sound || _bandOf(clip, box) == 0)) {
        final version = (track, sound ? soundLook : look, waveformStyle,
            source, box.height, _quiet(sound: sound));
        previews.paint(canvas, box, id, version, (target) {
          _clipBody(target, clip, span, box, held, mark, sound: sound,
              crop: 0, fades: (0, 0), keyed: false, caption: false);
        }, overlay: box.width < _labelWidth ? null :
            () => _clipLabel(canvas, clip, box, sound: sound));
        return;
      }
    }
    _clipBody(canvas, clip, span, box, held, mark, sound: sound, crop: crop, fades: fades, keyed: keyed);
    if (keyed) {
      _clipKeys(canvas, local, clip, span, box, sound: sound,
          trim: held?.tool == CutTool.slip ? 0 : cutSourceShift(clip, held));
    }
    if (crop > 0 || endCrop > 0) canvas.restore();
  }

  void _clipKeys(Canvas canvas, List<double> local, BridgeClip clip, (num, num) span, Rect box,
      {required bool sound, int trim = 0}) {
    final header = clipKeyHeader(box.height, sound ? _soundHeader(box) : cutPictureHeader(box.height));
    final band = Rect.fromLTRB(box.left, box.top + header, box.right, box.bottom);
    final origin = (_clocked == null ? axis.frameAtExact(box.left)
        : cutOpens(clip, span, null, sound: sound).toDouble()) - trim +
        (sound ? 0 : clip.startExact - clip.startFrame);
    canvas.save();
    canvas.clipRect(band);
    paintSummaryFrames(canvas, band, axis, layerMarks.frames, keyInk, shapes: layerMarks.shapes);
    paintSummaryFrames(canvas, band, axis, local, keyInk, shift: origin);
    canvas.restore();
  }

  Color _thinColour(BridgeClip clip, {required bool sound}) {
    final label = (sound ? soundLook : look).edge(
        _labelOf(clip, sound: sound), muted: _quiet(sound: sound));
    final picked = currentSelection();
    if (picked.isEmpty && selectionMotion?.changing != true) return label;
    final id = clip.id.toString();
    final on = picked.contains(id);
    final amount = selectionMotion?.amount(id, on) ?? (on ? 1.0 : 0.0);
    if (amount == 0) return label;
    return amount == 1 ? look.m.ink : Color.lerp(label, look.m.ink, amount)!;
  }

  void _clipBody(Canvas canvas, BridgeClip clip, (num, num) span, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, required double crop, required (double, double) fades,
      required bool keyed, bool caption = true}) {
    final id = clip.id.toString();
    // The clip's own colour where it has one, else its angle's, else its
    // track's.
    if (box.width <= clipDetailWidth && held == null &&
        mark?.clips.contains(id) != true && dropOn.value != id &&
        gain.value?.clip != id) {
      canvas.drawRect(box, Paint()..color = _thinColour(clip, sound: sound));
      return;
    }
    final label = _labelOf(clip, sound: sound);
    if (held != null) _reach(canvas, clip, box, held);
    final picked = currentSelection().contains(id);
    final quiet = _quiet(sound: sound);
    final face = sound ? soundLook : look;
    final strip = sound
        ? _soundHeader(box)
        : cutPictureHeader(box.height);
    final amount = selectionMotion?.amount(id, picked) ?? (picked ? 1.0 : 0.0);
    final shape = face.fill(canvas, box, label, selected: picked, muted: quiet, amount: amount);
    canvas.save();
    canvas.clipRRect(shape);
    if (strip > 0) {
      canvas.drawRect(
        Rect.fromLTWH(box.left, box.top, box.width, strip),
        Paint()..color = amount == 0 || amount == 1
            ? face.header(label, selected: amount == 1, muted: quiet)
            : Color.lerp(face.header(label, selected: false, muted: quiet),
                face.header(label, selected: true, muted: quiet), amount)!,
      );
    }
    paintCopyEnds(canvas, box, clip.copy,
        pxPerSecond: fps > 0 ? axis.perFrame * fps.round() : 0,
        ink: look.m.sunk);
    final bool compact;
    if (sound) {
      if (!spectral || held != null) _wave(canvas, clip, span, box, held, label);
      _gainLine(canvas, clip, box);
      compact = strip == 0;
    } else {
      final band = _bandOf(clip, box);
      if (band > 0) {
        _wave(canvas, clip, span,
            Rect.fromLTRB(box.left, box.bottom - band, box.right, box.bottom),
            held, label, header: false);
      }
      final above = Rect.fromLTRB(box.left, box.top, box.right, box.bottom - band);
      final (view, wide) = _view(above.left, above.width);
      final end = view + wide;
      final fullHeader = cutPictureHeader(above.height) < above.height;
      final visible = Rect.fromLTRB(max(view, above.left),
          above.top + (fullHeader ? strip : 0), min(end, above.right), above.bottom);
      final painted = strips.paint(canvas, track.entry.layer, clip, above, visible,
          axis.perFrame * fps, slip: cutSourceShift(clip, held) / fps + (held == null ? motion?.slip(clip) ?? 0 : 0),
          on: shownTime(axis, span.$1, above.left, fps), run: runId(axis, id));
      compact = !fullHeader && (painted || clip.solid == null && !clip.sourceIsAdjustment && !clip.sourceIsComp);
      if (compact) {
        final base = quiet ? face.m.edge : 0.0;
        final ring = base + (face.m.timeline.barRing - base) * amount;
        canvas.drawRect(
            Rect.fromLTRB(visible.left, above.bottom - face.m.edge - ring,
                visible.right, above.bottom),
            Paint()..color = quiet ? label.withValues(alpha: .45) : label);
      }
      _opacityLine(canvas, clip, box);
    }
    if (caption && box.width >= _labelWidth) {
      _clipLabel(canvas, clip, box, sound: sound, crop: crop,
          keyed: keyed, compact: compact);
    }
    _paintFade(canvas, box, clip, fades.$1, rising: true, sound: sound);
    _paintFade(canvas, box, clip, fades.$2, rising: false, sound: sound);
    canvas.restore();

    face.marks(canvas, box, label,
        amount: amount, selected: picked,
        muted: quiet,
        trimEnd: mark != null && mark.cut == null && mark.fade == null && mark.clips.contains(id)
            ? mark.grab != BarGrab.trimIn : null);
    if (dropOn.value == id) {
      paintBarRing(canvas, shape, look.m.drop, 2);
    }
  }

  /// A picture clip's opacity as a line across it, once it is below full or
  /// while it is dragged: at the top for full, at the foot for none. At full
  /// it is the box's own top edge, where the pointer still finds it.
  static const _labelInset = clipEdgeWidth + 4;
  static const _labelWidth = _labelInset + 12;

  void _clipLabel(Canvas canvas, BridgeClip clip, Rect box,
      {required bool sound, double crop = 0, bool keyed = false, bool? compact}) {
    final strip = sound ? _soundHeader(box) : cutPictureHeader(box.height);
    final header = keyed ? clipKeyHeader(box.height, strip) : strip > 0 ? strip : null;
    final ink = look.ink(_labelOf(clip, sound: sound), _quiet(sound: sound));
    compact ??= sound ? strip == 0 : strip == box.height;
    final caption = track.headerBox(clip,
        crop > 0 ? Rect.fromLTRB(box.left + crop, box.top, box.right, box.bottom) : box,
        axis.perFrame, motion?.span);
    final from = _glyph(canvas, clip, caption, sound: sound,
        ink: ink, from: _labelInset, band: header);
    if (!compact && (header == null || header >= clipNameSize)) {
      final chips = _chips(canvas, clip, caption,
          from: from, band: header);
      _name(canvas, shownClipStripName(clip), caption,
          ink: ink, gainDb: clip.gain is BridgeScalar_Keyframed ? 0 : clip.gainDb, band: header, room: chips, from: from);
    }
  }

  void _opacityLine(Canvas canvas, BridgeClip clip, Rect box) {
    final live = gain.value;
    final mine = live != null && live.clip == clip.id.toString();
    final opacity = mine ? live.db : clip.opacity;
    if (!mine && opacity >= 1) return;
    final y = box.top -
        cutClipInset +
        cutOpacityY(opacity, box.height + cutClipInset * 2);
    canvas.drawLine(
        Offset(box.left + clipEdgeWidth, y),
        Offset(box.right - 1, y),
        Paint()
          ..strokeWidth = 1
          ..color = look.guide);
  }

  /// A sound clip's level, as a line across it: at the top for its loudest,
  /// lower as it is turned down, the Audio timeline's own line.
  void _gainLine(Canvas canvas, BridgeClip clip, Rect box) {
    if (clip.gain is BridgeScalar_Keyframed) return;
    final live = gain.value;
    final id = clip.id.toString();
    final dragging = live != null && live.clip == id;
    if (!dragging && overClip.value != id && clip.gainDb.abs() < 0.05) return;
    final db = dragging ? live.db : clip.gainDb;
    final y = box.top -
        cutClipInset +
        audioClipGainY(db, box.height + cutClipInset * 2);
    canvas.drawLine(
        Offset(box.left + clipEdgeWidth, y),
        Offset(box.right - 1, y),
        Paint()
          ..strokeWidth = 1
          ..color = look.guide);
  }

  /// How tall the band a picture clip's sound is drawn in stands: none for a
  /// clip that is not heard, or has no sound, or on a track too short.
  double _bandOf(BridgeClip clip, Rect box) {
    if (!track.entry.info.switches.audible || !clip.audible) {
      return 0;
    }
    if (!sourceWaves.hasSound(runId(axis, clip.id.toString()))) return 0;
    if (box.height < audioClipHeader * 2) return 0;
    return (box.height * 0.4).roundToDouble();
  }

  double _chips(Canvas canvas, BridgeClip clip, Rect box,
      {required double from, double? band}) {
    final past = clip.startExact - clip.startFrame.toInt();
    final words = <TextPainter>[
      if (past.abs() >= 0.005)
        nameOf('${past > 0 ? '+' : ''}${past.toStringAsFixed(2)}'),
      if (clip.blend case final blend? when blend < blendNames.length)
        nameOf(blendNames[blend]),
    ];
    const pad = 4.0;
    const gap = 3.0;
    final tall = band ?? box.height;
    var right = box.right - pad;
    final glyph = linkGlyph;
    final prior = motion?.prior(clip);
    final linked = clip.link != null;
    final factor = prior == null || (prior.link != null) == linked
        ? (linked ? 1.0 : 0.0) : linked ? motion!.progress : 1 - motion!.progress;
    if (factor > 0 && showClipLink(box.width, tall) &&
        glyph != null && !glyph.size.isEmpty) {
      final side = linkedClipMarkWidth * factor;
      _drawGlyph(canvas, glyph, Offset(right - side, box.top + (tall - side) / 2), side);
      right -= side + gap;
    }
    if (words.isEmpty) return box.right - right;
    canvas.save();
    canvas.clipRect(box.deflate(1));
    for (final text in words.reversed) {
      final wide = text.width + pad * 2;
      // Over the thumbnail where the box is short, since what a clip
      // carries matters more than the far side of its picture. None on a
      // box too short even for that.
      if (right - wide < box.left + from + 12) break;
      final high = min(text.height + 2, tall - 2);
      final chip = Rect.fromLTWH(
          right - wide, box.top + (tall - high) / 2, wide, high);
      canvas.drawRRect(
          RRect.fromRectAndRadius(chip, Radius.circular(radius)),
          Paint()..color = look.m.raised.withValues(alpha: 0.9));
      paintUpright(canvas, axis, text,
          Offset(chip.left + pad, chip.top + (high - text.height) / 2));
      right = chip.left - gap;
    }
    canvas.restore();
    return box.right - right;
  }

  /// The composition glyph the Project panel gives a composition, at the
  /// head of the name line of a clip that plays one. Answers where the name
  /// then starts.
  double _glyph(Canvas canvas, BridgeClip clip, Rect box,
      {required Color ink, required double from, required bool sound,
      double? band}) {
    if (cutClipChevron(box, sound: sound) case final rect? when handles) {
      _upright(canvas, band == null ? rect.center : Offset(rect.center.dx, box.top + band / 2),
          (at) => paintTimelineChevron(canvas, at,
              openClips.contains('c:${clip.id}'), ink, progress: disclosure?.angle('c:${clip.id}')));
      from = rect.right - box.left + 3;
    }
    if (clipHolds(clip)) {
      return _mark(canvas, clip, box, from, band,
          ink: ink, draw: _bars);
    }
    if (clip.angle != null) {
      return _mark(canvas, clip, box, from, band,
          ink: ink, draw: _squares);
    }
    final glyph = compGlyph;
    if (!clip.sourceIsComp || clip.artworkLabel != null || glyph == null || glyph.size.isEmpty) return from;
    final tall = band ?? box.height;
    final side = min(iconSize, tall - 4);
    if (box.width - from < side + 12) return from;
    _drawGlyph(canvas, glyph, Offset(box.left + from, box.top + (tall - side) / 2), side);
    return from + side + 3;
  }

  void _upright(Canvas canvas, Offset centre, void Function(Offset at) draw) {
    if (!_back) return draw(centre);
    canvas.save();
    canvas.translate(centre.dx, centre.dy);
    canvas.scale(-1, 1);
    draw(Offset.zero);
    canvas.restore();
  }

  void _drawGlyph(Canvas canvas, CutGlyph glyph, Offset at, double side) {
    canvas.save();
    canvas.translate(at.dx + (_back ? side : 0), at.dy);
    canvas.scale((_back ? -side : side) / glyph.size.width, side / glyph.size.height);
    if (glyph.tint case final tint?) {
      canvas.saveLayer(Offset.zero & glyph.size,
          Paint()..colorFilter = ColorFilter.mode(tint, BlendMode.srcIn));
    }
    canvas.drawPicture(glyph.picture);
    if (glyph.tint != null) canvas.restore();
    canvas.restore();
  }

  double _mark(
      Canvas canvas, BridgeClip clip, Rect box, double from, double? band,
      {required Color ink,
      required void Function(Canvas canvas, double side, Paint paint) draw}) {
    final tall = band ?? box.height;
    final side = min(iconSize, tall - 4);
    if (box.width - from < side + 12) return from;
    final top = box.top + (tall - side) / 2;
    final paint = Paint()
      ..color = ink
      ..strokeWidth = side * 1.5 / 16
      ..strokeCap = StrokeCap.round;
    canvas.save();
    canvas.translate(box.left + from, top);
    draw(canvas, side, paint);
    canvas.restore();
    return from + side + 3;
  }

  static void _bars(Canvas canvas, double side, Paint paint) {
    for (final x in [5.0, 11.0]) {
      final at = side * x / 16;
      canvas.drawLine(
          Offset(at, side * 3 / 16), Offset(at, side * 13 / 16), paint);
    }
  }

  static void _squares(Canvas canvas, double side, Paint paint) {
    final square = side * 5 / 16;
    for (final x in [2.5, 8.5]) {
      for (final y in [2.5, 8.5]) {
        canvas.drawRect(
            Rect.fromLTWH(side * x / 16, side * y / 16, square, square), paint);
      }
    }
  }

  void _wave(
      Canvas canvas, BridgeClip clip, (num, num) span, Rect box, CutDrag? held, Color label,
      {bool header = true}) {
    if (clipHolds(clip)) return;
    if (axis.perFrame <= 0 || fps <= 0) return;
    // Drawn at the clip's own gain and the layer's, so a clip turned down
    // looks quieter. The line in hand counts before it is let go.
    final live = _isSound(track, clip) ? gain.value : null;
    final db = live != null && live.clip == clip.id.toString()
        ? live.db
        : clip.gain is BridgeScalar_Keyframed ? 0.0 : clip.gainDb;
    _drawWave(canvas, clip.id.toString(),
        cutOpens(clip, span, held, sound: _isSound(track, clip)), box, label,
        splitFrom: switch (motion?.waveOrigin(clip, fps)) {
          null => null,
          (final id, final at) => (runId(axis, id), at),
        },
        slip: cutSourceShift(clip, held) / fps + (held == null ? motion?.slip(clip) ?? 0 : 0), header: header, gainDb: db + track.entry.info.audioGainDb);
  }

  void _drawWave(Canvas canvas, String id, num opens, Rect box, Color label,
      {double slip = 0, bool header = true, double gainDb = 0, (String, double)? splitFrom}) {
    if (axis.perFrame <= 0 || fps <= 0 || box.width <= clipDetailWidth) return;
    final area = Rect.fromLTRB(box.left, box.top + (header ? _soundHeader(box) : 1),
        box.right, box.bottom - 1);
    final (viewport, wide) = _view(0, box.right);
    sourceWaves.paint(canvas, runId(axis, id), area, max(box.left, viewport),
        min(box.right, viewport + wide), 1 / (axis.perFrame * fps), slip, gainDb,
        on: shownTime(axis, opens, box.left, fps),
        look.wave(label), style: waveformStyle, colours: look.m.t.waveform,
        columnsOf: busWave?.value, splitFrom: splitFrom);
  }

  @override
  bool shouldRepaint(CutTrackPainter old) =>
      old.gap != gap || old.selectedCut != selectedCut || old.track != track || old.busWave != busWave ||
      old.waveformStyle != waveformStyle ||
      old.spectral != spectral ||
      !setEquals(old.openClips, openClips) ||
      old.stripRevision != stripRevision ||
      !listEquals(old.layerMarks.frames, layerMarks.frames) ||
      !listEquals(old.layerMarks.shapes, layerMarks.shapes) ||
      old.keyInk != keyInk ||
      old.index != index ||
      drag.value != null && old.tracks != tracks ||
      old.axis != axis || old.axis.outputFrames != axis.outputFrames ||
      old.fps != fps ||
      !setEquals(old.selected, selected) ||
      !setEquals(old.soundOnPicture, soundOnPicture) ||
      old.compGlyph != compGlyph ||
      old.linkGlyph != linkGlyph ||
      old.handles != handles ||
      old.blendNames != blendNames ||
      old.look != look ||
      old.soundLook != soundLook ||
      old.chip != chip;
}

class CutFlightOverlay extends CustomPainter {
  CutFlightOverlay(this.pane, this.travel, this.edits, this.drag, this.rows)
      : super(repaint: Listenable.merge([travel.clock, edits.clock, drag]));

  final CutTrackPane pane;
  final CutDragMotion travel;
  final CutEditMotion edits;
  final ValueListenable<CutDrag?> drag;
  final Map<int, Set<CutTrackPainter>> rows;

  @override
  void paint(Canvas canvas, Size size) {
    final held = travel.held;
    if (rows.isEmpty || held == null && !edits.clock.isAnimating) return;
    final lane = rows.values.first.first;
    final tops = lane.tops;
    final tracks = lane.tracks;
    final layout = lane.disclosure;
    if (tops.length != tracks.length + 1 || layout == null) return;
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    if (lane.hScroll.hasClients) {
      canvas.clipRect(Rect.fromLTWH(lane.hScroll.offset, 0,
          lane.hScroll.position.viewportDimension, size.height));
    }
    void draw(int owner, BridgeClip clip, int a, int b, double t, {(double, double)? origin}) {
      if (a < pane.first || a >= pane.end || b < pane.first || b >= pane.end ||
          owner >= tracks.length || b >= tracks.length || a >= tracks.length) {
        return;
      }
      final start = origin == null ? tops[a] :
          origin.$1 + (pane.fromBottom ? tops[pane.end] : pane.origin);
      final top = start + (tops[b] - start) * t + pane.shift;
      final h = origin?.$2 ?? layout.size(tracks[a].id).bar;
      final height = h + (layout.size(tracks[b].id).bar - h) * t;
      for (final paint in rows[owner] ?? rows[b] ?? {lane}) {
        final sound = paint._isSound(tracks[owner], clip);
        final shift = held == null ? 0.0 :
            (held.shift + (sound ? held.sub : 0)) * travel.horizontal;
        final span = held == null ? edits.span(clip) :
            (clip.startFrame + shift, clip.endFrame + shift);
        final (left, width) = cutPreviewBox(paint.axis, clip, span, null, sound: sound);
        final box = Rect.fromLTWH(left, top + cutClipInset, width, height - 2 * cutClipInset);
        final on = paint._clocked;
        if (on != null) {
          canvas.save();
          if (on.mirrored) canvas..translate(on.width, 0)..scale(-1, 1);
          canvas.clipRect(Rect.fromLTRB(on.runLeft, box.top, on.runRight, box.bottom));
        }
        if (canvas.getLocalClipBounds().overlaps(box)) {
          if (held != null && !held.overlap) canvas.drawRect(box, Paint()..color = paint.look.m.sunk);
          paint._clipBox(canvas, clip, span, box, held, null, sound: sound);
        }
        if (on != null) canvas.restore();
      }
    }

    if (held != null) {
      for (final (source, clip) in travel.clips) {
        final row = travel.position(source);
        draw(source, clip, row.floor(), row.ceil(), row - row.floor());
      }
    } else if (drag.value == null) {
      for (final (from, to, clip) in edits.crossings) {
        draw(to, clip, to, to, edits.progress, origin: from);
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(CutFlightOverlay oldDelegate) => travel.held != null || edits.clock.isAnimating;
}
