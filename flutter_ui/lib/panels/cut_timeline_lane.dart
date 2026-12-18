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
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../icons/icons.dart' show iconSize;
import '../state/effect_target.dart' show ClipEffects;
import '../state/copies.dart' show shownClipLabel, shownClipStripName;
import 'clip_fades.dart' show clipFadeGain;
import 'copy_ends.dart';
import 'cut_silence.dart';
import 'cut_timeline_tracks.dart';
import 'cut_track_panes.dart';
import 'cut_edit_motion.dart';
import 'cut_row_motion.dart';
import 'timeline_bar_frb.dart' show BarGrab, SummaryInk, paintSummaryFrames;
import 'timeline_disclosure.dart' show paintTimelineChevron;
import 'graph_painters.dart' show HandleDotPainter;
import 'timeline_clip.dart';
import 'timeline_extras_frb.dart'
    show
        TimelineAxis,
        clipEdgeWidth,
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
  final List<double> layerKeyFrames;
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

  /// The clip under the pointer, by id: its buttons show while it is, and on
  /// a picked clip. Null over no clip.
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

  final Map<String, String> transitionNames;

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
  final ClipSelectionMotion? selectionMotion;
  final String? selectedCut;
  final CutEditMotion? motion;
  final CutDragMotion? flight;
  final CutFlightOverlay? overlay;
  final CutRowMotion? disclosure;

  CutTrackPainter({
    this.tops = const [],
    this.selectionMotion,
    this.selectedCut,
    this.motion,
    this.flight,
    this.overlay,
    this.disclosure,
    required this.track,
    this.silence,
    this.spectral = false,
    this.openClips = const {},
    required this.layerKeyFrames,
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
    required this.transitionNames,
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
    overlay?.rows[index] = this;
  }

  @override
  void removeListener(VoidCallback listener) {
    if (overlay?.rows[index] == this) overlay?.rows.remove(index);
    super.removeListener(listener);
  }

  @override
  void paint(Canvas canvas, Size size) {
    // Held to the lane: a trimmed clip's source outline can reach back past
    // frame zero, and unclipped it drew over the track names.
    canvas.save();
    canvas.clipRect(Offset.zero & size);
    if (hScroll.hasClients) {
      canvas.clipRect(Rect.fromLTWH(hScroll.offset, 0,
          hScroll.position.viewportDimension, size.height));
    }
    _paintLane(canvas, size);
    if (silence?.value case final preview?) {
      _paintSilence(canvas, size, preview);
    }
    if (dropOn.value == track.id) {
      final left = hScroll.hasClients ? hScroll.offset : 0.0;
      final width = hScroll.hasClients ? hScroll.position.viewportDimension : size.width;
      canvas.drawRect(Rect.fromLTWH(left, 0, width, size.height).deflate(0.5),
          Paint()..color = look.m.drop..style = PaintingStyle.stroke);
    }
    canvas.restore();
  }

  void _paintSilence(Canvas canvas, Size size, SilencePreview preview) {
    final view = hScroll.hasClients ? hScroll.offset : 0.0;
    final width = hScroll.hasClients ? hScroll.position.viewportDimension : size.width;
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
    final viewLeft = hScroll.hasClients ? hScroll.offset : 0.0;
    final viewWidth = hScroll.hasClients
        ? hScroll.position.viewportDimension
        : size.width;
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
      if (held == null && flight?.held == null && mark == null && dropOn.value == null &&
          gain.value == null && !track.sound && soundOnPicture.isEmpty &&
          track.longestClip * axis.perFrame <= clipEdgeWidth &&
          !track.hasOverlaps && !track.hasFades) {
        _paintColourEdges(canvas, size.height, lo, hi, viewLeft);
        if (layerKeyFrames.isNotEmpty || track.mayHaveClipKeys) {
          for (var i = lo; i < hi; i++) {
            final clip = track.clips[i];
            if (layerKeyFrames.isEmpty && !clip.retimed && clip.effects.isEmpty) continue;
            final (left, width) = cutClipBox(axis, clip.startFrame, clip.endFrame);
            _clipKeys(canvas, track, clip,
                Rect.fromLTWH(left, cutClipInset, width, size.height - cutClipInset * 2),
                sound: false);
          }
        }
        return;
      }
      // Each visible clip's span with the drag in it, read again by the
      // joins and the fades below; null for a clip crossing to another
      // track, which has left this one.
      final moving = held == null && motion?.affects(track.id) == true;
      if (moving) {
        for (final gone in motion!.removed(track.id)) {
          final (x, w) = cutPlacedBox(axis, gone, sound: track.sound);
          final prefix = motion!.keptPrefix(gone) * axis.perFrame;
          if (prefix >= w) continue;
          _clipBox(canvas, gone, Rect.fromLTWH(x + prefix, cutClipInset, w - prefix,
              size.height - cutClipInset * 2), null, null, sound: _isSound(track, gone),
              leaving: true, crop: prefix);
        }
      }
      final spans = <(num, num)?>[
        for (var i = lo; i < hi; i++)
          flight?.carries(track.clips[i]) == true ||
                  crossing && held!.clips.contains(track.clips[i].id.toString())
              ? null
              : moving
                  ? motion!.span(track.clips[i])
                  : cutDraggedSpan(track.clips[i], held, locked: rippleHeld),
      ];
      bool touches(int i) {
        if (i < lo || i + 1 >= hi) return false;
        final a = spans[i - lo], b = spans[i + 1 - lo];
        if (a == null || b == null || a.$2 != b.$1) return false;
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
              Rect.fromLTWH(
                  left, cutClipInset, width, size.height - cutClipInset * 2),
              null,
              mark,
              sound: sound);
        }
      }
      final order = [
        for (var i = lo; i < hi; i++)
          if (!overwrite || !held.clips.contains(track.clips[i].id.toString()))
            i,
        if (overwrite)
          for (var i = lo; i < hi; i++)
            if (held.clips.contains(track.clips[i].id.toString())) i,
      ];
      for (final i in order) {
        final clip = track.clips[i];
        final span = spans[i - lo];
        if (span == null || moving && motion!.travels(clip)) continue;
        final sound = _isSound(track, clip);
        final (left, width) = cutPreviewBox(axis, clip, span, held, sound: sound);
        if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
        const inset = cutClipInset;
        final box = Rect.fromLTWH(left, inset, width, size.height - inset * 2);
        if (overwrite && held.clips.contains(clip.id.toString())) {
          canvas.drawRect(box, Paint()..color = look.m.sunk);
        }
        _clipBox(canvas, clip, box, held, mark, sound: sound,
            crop: moving ? motion!.leadingCrop(clip) * axis.perFrame : 0,
            animate: moving);
        if (moving) {
          final closing = motion!.closing(clip);
          if (closing != null) {
            _cutLine(canvas, axis.xOf(closing.$1), size.height, closing.$2);
          }
        }
      }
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
      for (var i = lo; i < hi - 1; i++) {
        final (_, end) = spans[i - lo] ?? (0, 0);
        final (next, _) = spans[i - lo + 1] ?? (0, 0);
        if (moving && motion!.transientJoin(track.clips[i], track.clips[i + 1])) continue;
        if (touches(i)) {
          final incoming = track.clips[i + 1];
          final sound = _isSound(track, incoming);
          final fraction = sound ? incoming.startExact - incoming.startFrame : 0;
          if ((end - spans[i - lo]!.$1) * axis.perFrame >= 5 &&
              (spans[i - lo + 1]!.$2 - next) * axis.perFrame >= 5) {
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
        final a = axis.xOf(next);
        final b = axis.xOf(end);
        final at = Rect.fromLTRB(a, top - 2, b, foot + 2);
        final face = chip.createBoxPainter();
        face.paint(canvas, at.topLeft, ImageConfiguration(size: at.size));
        face.dispose();
        final out = track.clips[i].fadeOut.shape;
        final into = track.clips[i + 1].fadeIn.shape;
        // A Transition effect is one edge sweeping across, so it draws as the
        // one line, the part already gone shaded, and its name where it fits.
        final kind = track.clips[i + 1].transition;
        if (kind != null && !track.sound) {
          final swept = Path()..moveTo(a, foot);
          const steps = 16;
          for (var k = 1; k <= steps; k++) {
            final u = k / steps;
            final gain = clipFadeGain(into, u);
            swept.lineTo(a + (b - a) * u, foot - gain * (foot - top));
          }
          canvas.drawPath(
              Path.from(swept)
                ..lineTo(a, top)
                ..close(),
              Paint()..color = look.guide.withValues(alpha: 0.18));
          canvas.drawPath(swept, paint);
          final name = nameOf(transitionNames[kind] ?? kind);
          if (name.width + 8 < b - a && foot - top > name.height + 4) {
            name.paint(canvas,
                Offset(a + (b - a - name.width) / 2, foot - name.height - 2));
          }
          continue;
        }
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
      _fades(canvas, size, lo, hi, spans, held, mark);
    }
    if (incoming == null || held == null) return;
    final other = tracks[incoming];
    final (lo, hi) = other.window(from, to);
    for (var i = lo; i < hi; i++) {
      final clip = other.clips[i];
      if (!held.clips.contains(clip.id.toString()) || flight?.carries(clip) == true) continue;
      final sound = _isSound(other, clip);
      final (left, width) =
          cutPreviewBox(axis, clip, cutDraggedSpan(clip, held), held, sound: sound);
      if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
      final box = Rect.fromLTWH(
          left, cutClipInset, width, size.height - cutClipInset * 2);
      if (overwrite) canvas.drawRect(box, Paint()..color = look.m.sunk);
      _clipBox(canvas, clip, box, held, null, sound: sound, owner: other);
    }
  }

  /// Whether [clip] on [on] draws as sound: every clip on a sound track,
  /// and one that plays no picture on a picture track.
  bool _isSound(CutTrack on, BridgeClip clip) =>
      on.sound || soundOnPicture.contains(clip.id.toString());

  Color _labelOf(BridgeClip clip, {bool sound = false}) => switch (shownClipLabel(clip)) {
    final own? => look.m.t.labelColour(own),
    null => sound ? _soundLabel : _label,
  };

  /// At this scale an idle picture clip consists entirely of its colour edge.
  void _paintColourEdges(Canvas canvas, double height, int lo, int hi, double viewLeft) {
    if (lo == hi) return;
    canvas.save();
    canvas.translate(viewLeft, 0);
    final paint = Paint();
    Color? colour;
    var left = 0.0, right = 0.0;
    for (var i = lo; i < hi; i++) {
      final clip = track.clips[i];
      final x = axis.xOf(clip.startFrame) - viewLeft;
      final next = _thinColour(clip, _labelOf(clip));
      if (next != colour || x > right) {
        if (colour != null) {
          canvas.drawRect(Rect.fromLTRB(left, cutClipInset, min(x, right),
              height - cutClipInset), paint..color = colour);
        }
        colour = next;
        left = x;
      }
      right = x + clipEdgeWidth;
    }
    canvas.drawRect(Rect.fromLTRB(left, cutClipInset, right, height - cutClipInset),
        paint..color = colour!);
    canvas.restore();
  }

  /// The fades at the ends nothing overlaps, drawn as the Audio timeline
  /// draws a fade: the ramp the clip follows to transparent or to silence,
  /// rising into the clip and falling out of it, with the quiet room under
  /// it filled. An end inside an overlap is the transition and has its X.
  /// Over the visible clips alone, with the drag carried into their spans,
  /// and a fade handle's travel into its ramp. Then the handles, one at each
  /// end nothing meets, standing on the ramp's inner end.
  void _fades(Canvas canvas, Size size, int lo, int hi,
      List<(num, num)?> spans, CutDrag? held, CutHover? mark) {
    if (fps <= 0) return;
    if (held == null && !track.hasFades &&
        (!handles || track.longestClip * axis.perFrame < cutFadeHandleMinWidth)) {
      return;
    }
    final picked = currentSelection();
    final over = overClip.value;
    final corners = <(double, bool, double)>[];
    for (var i = lo; i < hi; i++) {
      final clip = track.clips[i];
      final span = spans[i - lo];
      if (span == null || held == null && motion?.partlyShown(clip) == true) continue;
      final id = clip.id.toString();
      final mine = held != null && held.clips.contains(id);
      final lit = mark != null && mark.clips.contains(id);
      final active = lit || mine || over == id || picked.contains(id);
      final reveal = mine ? 1.0 : selectionMotion?.handle(id, picked.contains(id)) ??
          (active ? 1.0 : 0.0);
      if (reveal == 0 && !track.hasFades && !active) continue;
      final (left, width) = cutPreviewBox(axis, clip, span, held,
          sound: _isSound(track, clip));
      final right = left + width;
      // The neighbours either side, by their dragged spans: the one before
      // overlaps the start when it ends after it, the one after overlaps
      // the end when it starts before it; a neighbour meeting an end makes
      // that end a dissolve's, with no fade handle.
      final before = i > lo ? spans[i - lo - 1]?.$2 : null;
      final after = i + 1 < hi ? spans[i - lo + 1]?.$1 : null;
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
      final into = fadeWidth(true);
      if (!overBefore && into > 0) {
        _paintFade(canvas, size.height, clip, left, left + into, rising: true);
      }
      final out = fadeWidth(false);
      if (!overAfter && out > 0) {
        _paintFade(canvas, size.height, clip, right - out, right, rising: false);
      }
      if (!handles || width < cutFadeHandleMinWidth) continue;
      if ((reveal > 0 || into > 0) && (before == null || before < span.$1)) {
        corners.add((left + into, lit && mark.fade == true, into > 0 ? 1.0 : reveal));
      }
      if ((reveal > 0 || out > 0) && (after == null || after > span.$2)) {
        corners.add((right - out, lit && mark.fade == false, out > 0 ? 1.0 : reveal));
      }
    }
    for (final (x, lit, reveal) in corners) {
      _handle(canvas, x, lit: lit, reveal: reveal);
    }
  }

  void _paintFade(Canvas canvas, double height, BridgeClip clip,
      double left, double right, {required bool rising}) {
    if (right <= left) return;
    final bottom = max(cutClipInset, height - cutClipInset);
    final live = gain.value;
    final db = live != null && live.clip == clip.id.toString() ? live.db : clip.gainDb;
    final top = _isSound(track, clip)
        ? min(bottom, audioClipGainY(db, height))
        : cutClipInset;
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
      _drawWave(canvas, track.id, box, label, gainDb: bus ? 0 : info.audioGainDb);
    }
    final header = own || bus ? _soundHeader(box) : 0.0;
    if (header > 0 || !(own || bus)) {
      _name(canvas, info.name, box,
          ink: face.ink(label, quiet),
          gainDb: 0,
          from: clipEdgeWidth + 4,
          band: header > 0 ? header : null);
    }
    paintSummaryFrames(canvas, box, axis, layerKeyFrames, keyInk,
        shift: bus ? 0 : (start - info.inFrame).toDouble());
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
    text.paint(canvas, at);
    canvas.restore();
    if (!shows) return;
    final left = min(at.dx + text.width + 4, end - chipWide);
    final high = min(level.height + 2, (band ?? box.height) - 2);
    final chip = Rect.fromLTWH(left,
        box.top + ((band ?? box.height) - high) / 2, chipWide, high);
    canvas.drawRRect(RRect.fromRectAndRadius(chip, Radius.circular(radius)),
        Paint()..color = look.m.raised.withValues(alpha: 0.9));
    level.paint(
        canvas, Offset(chip.left + pad, chip.top + (high - level.height) / 2));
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

  void _clipBox(Canvas canvas, BridgeClip clip, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, CutTrack? owner, bool leaving = false, double crop = 0, bool animate = false}) {
    var endCrop = 0.0;
    if (leaving || animate) {
      final view = hScroll.hasClients ? hScroll.offset : box.left;
      final end = hScroll.hasClients ? view + hScroll.position.viewportDimension : box.right;
      endCrop = motion!.hiddenEnd(clip, axis.perFrame, box.left, box.width,
          view, end, leaving: leaving);
      if (endCrop >= box.width) return;
    }
    if (crop > 0 || endCrop > 0) {
      canvas.save();
      canvas.clipRect(Rect.fromLTRB(box.left, box.top, box.right - endCrop, box.bottom));
      box = Rect.fromLTRB(box.left - crop, box.top, box.right, box.bottom);
    }
    _clipBody(canvas, clip, box, held, mark, sound: sound, crop: crop);
    _clipKeys(canvas, owner ?? track, clip, box, sound: sound);
    if (crop > 0 || endCrop > 0) canvas.restore();
  }

  void _clipKeys(Canvas canvas, CutTrack owner, BridgeClip clip, Rect box,
      {required bool sound}) {
    final local = owner.clipKeyFrames(clip, fps);
    if (layerKeyFrames.isEmpty && local.isEmpty) return;
    final origin = axis.frameAtExact(box.left) +
        (sound ? 0 : clip.startExact - clip.startFrame);
    canvas.save();
    canvas.clipRect(box);
    paintSummaryFrames(canvas, box, axis, layerKeyFrames, keyInk);
    paintSummaryFrames(canvas, box, axis, local, keyInk, shift: origin);
    canvas.restore();
  }

  Color _thinColour(BridgeClip clip, Color label) {
    final picked = currentSelection();
    if (picked.isEmpty && selectionMotion?.changing != true) return label;
    final id = clip.id.toString();
    final on = picked.contains(id);
    final amount = selectionMotion?.amount(id, on) ?? (on ? 1.0 : 0.0);
    if (amount == 0) return label;
    return amount == 1 ? look.m.ink : Color.lerp(label, look.m.ink, amount)!;
  }

  void _clipBody(Canvas canvas, BridgeClip clip, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, required double crop}) {
    final id = clip.id.toString();
    // The clip's own colour where it has one, else its angle's, else its
    // track's.
    final label = _labelOf(clip, sound: sound);
    // At the minimum hit width the colour edge fills the entire box. There
    // is still room vertically for audio, including a picture clip's band.
    // Preserve the usual feedback while a clip is being manipulated.
    if (box.width <= clipEdgeWidth && held == null &&
        !(mark?.clips.contains(id) ?? false) && dropOn.value != id &&
        gain.value?.clip != id) {
      canvas.drawRect(box, Paint()..color = _thinColour(clip, label));
      if (sound) {
        if (!spectral) _wave(canvas, clip, box, null, label, header: false);
      } else if (_bandOf(clip, box) case final band when band > 0) {
        _wave(canvas, clip,
            Rect.fromLTRB(box.left, box.bottom - band, box.right, box.bottom),
            null, label, header: false);
      }
      return;
    }
    if (held != null) _reach(canvas, clip, box, held);
    final picked = currentSelection().contains(id);
    final quiet = _quiet(sound: sound);
    final ink = look.ink(label, quiet);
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
        pxPerSecond: fps > 0 ? axis.xOf(fps.round()) - axis.xOf(0) : 0,
        ink: look.m.sunk);
    // The buttons on the clip in hand or under the pointer only. A clip with
    // effects keeps its lit fx in the chips at rest.
    final badges = overClip.value == id || picked
        ? cutBadgesOf(track, clip, box, axis, picture: !sound)
        : const <(CutBadge, Rect)>[];
    final header = strip > 0 ? strip : null;
    final bool compact;
    if (sound) {
      if (!spectral || held != null) _wave(canvas, clip, box, held, label);
      _gainLine(canvas, clip, box);
      compact = header == null;
    } else {
      final band = _bandOf(clip, box);
      if (band > 0) {
        _wave(canvas, clip,
            Rect.fromLTRB(box.left, box.bottom - band, box.right, box.bottom),
            held, label, header: false);
      }
      final above = Rect.fromLTRB(box.left, box.top, box.right, box.bottom - band);
      final view = hScroll.hasClients ? hScroll.offset : above.left;
      final end = hScroll.hasClients
          ? view + hScroll.position.viewportDimension : above.right;
      final fullHeader = cutPictureHeader(above.height) < above.height;
      final visible = Rect.fromLTRB(max(view, above.left),
          above.top + (fullHeader ? strip : 0), min(end, above.right), above.bottom);
      final painted = strips.paint(canvas, track.entry.layer, clip, above, visible,
          axis.perFrame * fps, slip: cutSourceShift(clip, held) / fps + (held == null ? motion?.slip(clip) ?? 0 : 0));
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
    final caption = crop > 0 ? Rect.fromLTRB(box.left + crop, box.top, box.right, box.bottom) : box;
    final from = _glyph(canvas, clip, caption, sound: sound,
        ink: ink, from: clipEdgeWidth + 4, band: header);
    if (!compact) {
      final chips = _chips(canvas, clip, caption,
          from: from, band: header, badges: badges);
      _name(canvas, shownClipStripName(clip), caption,
          ink: ink, gainDb: clip.gainDb, band: header, room: chips, from: from);
    }
    _badges(canvas, clip, badges);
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

  void _badges(Canvas canvas, BridgeClip clip, List<(CutBadge, Rect)> badges) {
    for (final (kind, at) in badges) {
      if (kind != CutBadge.properties) {
        canvas.drawRRect(
            RRect.fromRectAndRadius(at, Radius.circular(look.m.markRadius)),
            Paint()..color = look.m.sunk.withValues(alpha: 0.85));
      }
      switch (kind) {
        case CutBadge.properties:
          continue;
        case CutBadge.fx:
          final lit = clip.hasAppliedEffects && clip.fx;
          final text = nameOf('fx', lit ? look.m.ink : look.m.t.textDisabled);
          text.paint(canvas, at.center - text.size.center(Offset.zero));
        case CutBadge.panCrop:
          final r = at.deflate(at.width * 0.25);
          final arm = r.width * 0.45;
          canvas.drawPath(
              Path()
                ..moveTo(r.left, r.top + arm)
                ..lineTo(r.left, r.top)
                ..lineTo(r.left + arm, r.top)
                ..moveTo(r.right, r.bottom - arm)
                ..lineTo(r.right, r.bottom)
                ..lineTo(r.right - arm, r.bottom),
              Paint()
                ..style = PaintingStyle.stroke
                ..strokeWidth = 1.2
                ..color = look.m.ink);
      }
    }
  }

  /// How tall the band a picture clip's sound is drawn in stands: none for a
  /// clip that is not heard, or has no sound, or on a track too short.
  double _bandOf(BridgeClip clip, Rect box) {
    if (!track.entry.info.switches.audible || !clip.audible) {
      return 0;
    }
    if (!sourceWaves.hasSound(clip.id.toString())) return 0;
    if (box.height < audioClipHeader * 2) return 0;
    return (box.height * 0.4).roundToDouble();
  }

  /// What a clip carries of its own, said at the right of its name line: its
  /// blend mode where it has one, and "fx" where it has effects, faint while
  /// they are bypassed. A sound clip that sits between two frames says how
  /// far past the frame it starts, since at most zooms that is under a pixel
  /// and nothing else shows it. Answers the width they took, which the name
  /// gives up.
  double _chips(Canvas canvas, BridgeClip clip, Rect box,
      {required double from, double? band, List<(CutBadge, Rect)> badges = const []}) {
    final past = clip.startExact - clip.startFrame.toInt();
    final words = <(TextPainter, bool)>[
      if (past.abs() >= 0.005)
        (nameOf('${past > 0 ? '+' : ''}${past.toStringAsFixed(2)}'), true),
      if (clip.blend case final blend? when blend < blendNames.length)
        (nameOf(blendNames[blend]), true),
      if (clip.hasAppliedEffects && badges.isEmpty) (nameOf('fx'), clip.fx),
    ];
    const pad = 4.0;
    const gap = 3.0;
    final tall = band ?? box.height;
    var right = badges.isNotEmpty && badges.last.$2.top < box.top + tall
        ? badges.last.$2.left - gap
        : box.right - pad;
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
    for (final (text, lit) in words.reversed) {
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
          Paint()..color = look.m.raised.withValues(alpha: lit ? 0.9 : 0.5));
      if (!lit) {
        canvas.saveLayer(chip, Paint()..color = look.m.sunk.withValues(alpha: 0.45));
      }
      text.paint(canvas,
          Offset(chip.left + pad, chip.top + (high - text.height) / 2));
      if (!lit) canvas.restore();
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
      paintTimelineChevron(canvas, rect.center,
          openClips.contains('c:${clip.id}'), ink, progress: disclosure?.angle('c:${clip.id}'));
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

  void _drawGlyph(Canvas canvas, CutGlyph glyph, Offset at, double side) {
    canvas.save();
    canvas.translate(at.dx, at.dy);
    canvas.scale(side / glyph.size.width, side / glyph.size.height);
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
      Canvas canvas, BridgeClip clip, Rect box, CutDrag? held, Color label,
      {bool header = true}) {
    if (clipHolds(clip)) return;
    if (axis.perFrame <= 0 || fps <= 0) return;
    // Drawn at the clip's own gain and the layer's, so a clip turned down
    // looks quieter. The line in hand counts before it is let go.
    final live = gain.value;
    final db = live != null && live.clip == clip.id.toString()
        ? live.db
        : clip.gainDb;
    _drawWave(canvas, clip.id.toString(), box, label,
        splitFrom: motion?.waveOrigin(clip, fps),
        slip: cutSourceShift(clip, held) / fps + (held == null ? motion?.slip(clip) ?? 0 : 0), header: header, gainDb: db + track.entry.info.audioGainDb);
  }

  void _drawWave(Canvas canvas, String id, Rect box, Color label,
      {double slip = 0, bool header = true, double gainDb = 0, (String, double)? splitFrom}) {
    if (axis.perFrame <= 0 || fps <= 0 || box.width <= 2) return;
    final area = Rect.fromLTRB(box.left, box.top + (header ? _soundHeader(box) : 1),
        box.right, box.bottom - 1);
    final viewport = hScroll.hasClients ? hScroll.offset : 0.0;
    final right = hScroll.hasClients ? viewport + hScroll.position.viewportDimension : box.right;
    sourceWaves.paint(canvas, id, area, max(box.left, viewport),
        min(box.right, right), 1 / (axis.perFrame * fps), slip, gainDb,
        look.wave(label), style: waveformStyle, colours: look.m.t.waveform,
        columnsOf: busWave?.value, splitFrom: splitFrom);
  }

  @override
  bool shouldRepaint(CutTrackPainter old) =>
      old.selectedCut != selectedCut || old.track != track || old.busWave != busWave ||
      old.waveformStyle != waveformStyle ||
      old.spectral != spectral ||
      old.transitionNames != transitionNames ||
      !setEquals(old.openClips, openClips) ||
      !listEquals(old.layerKeyFrames, layerKeyFrames) ||
      old.keyInk != keyInk ||
      old.index != index ||
      drag.value != null && old.tracks != tracks ||
      old.axis.frames != axis.frames || old.axis.outputFrames != axis.outputFrames ||
      old.axis.width != axis.width ||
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
  CutFlightOverlay(this.pane, this.travel, this.edits, this.drag)
      : super(repaint: Listenable.merge([travel.clock, edits.clock, drag]));

  final CutTrackPane pane;
  final CutDragMotion travel;
  final CutEditMotion edits;
  final ValueListenable<CutDrag?> drag;
  final rows = <int, CutTrackPainter>{};

  @override
  void paint(Canvas canvas, Size size) {
    final held = travel.held;
    if (rows.isEmpty || held == null && !edits.clock.isAnimating) return;
    final lane = rows.values.first;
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
      final paint = rows[owner] ?? rows[b] ?? lane;
      final start = origin == null ? tops[a] :
          origin.$1 + (pane.fromBottom ? tops[pane.end] : pane.origin);
      final top = start + (tops[b] - start) * t + pane.shift;
      final h = origin?.$2 ?? layout.size(tracks[a].id).bar;
      final height = h + (layout.size(tracks[b].id).bar - h) * t;
      final sound = paint._isSound(tracks[owner], clip);
      final shift = held == null ? 0.0 :
          (held.shift + (sound ? held.sub : 0)) * travel.horizontal;
      final span = held == null ? edits.span(clip) :
          (clip.startFrame + shift, clip.endFrame + shift);
      final (left, width) = cutPreviewBox(paint.axis, clip, span, null, sound: sound);
      final box = Rect.fromLTWH(left, top + cutClipInset, width, height - 2 * cutClipInset);
      if (!canvas.getLocalClipBounds().overlaps(box)) return;
      if (held != null && !held.overlap) canvas.drawRect(box, Paint()..color = paint.look.m.sunk);
      paint._clipBox(canvas, clip, box, held, null, sound: sound, owner: tracks[owner]);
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
