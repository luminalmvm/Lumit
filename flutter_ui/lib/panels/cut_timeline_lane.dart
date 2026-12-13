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
import 'dart:typed_data' show Float32List;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ValueListenable, listEquals, setEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../icons/icons.dart' show iconSize;
import '../state/copies.dart' show shownClipLabel, shownClipStripName;
import 'clip_fades.dart' show clipFadeGain;
import 'copy_ends.dart';
import 'cut_timeline_tracks.dart';
import 'timeline_bar_frb.dart' show BarGrab, SummaryInk, paintSummaryFrames;
import 'timeline_disclosure.dart' show paintTimelineChevron;
import 'graph_painters.dart' show HandleDotPainter;
import 'timeline_clip.dart';
import 'timeline_extras_frb.dart'
    show
        TimelineAxis,
        clipEdgeHoverLift,
        clipEdgeWidth,
        linkedClipMarkMinWidth,
        linkedClipMarkWidth;
import 'audio_timeline_clips_frb.dart'
    show audioClipGainY, audioClipHeader, clipGainWords, clipHolds;
import 'source_waveform.dart';
import 'cut_color_strip.dart';

const double cutClipInset = 2;

/// How faint the outline of a clip's whole source is drawn behind its box
/// while an edge is pulled: the Timeline's own ghost, at the same strength.
const double cutReachAlpha = 0.25;

/// The colours a track is drawn in, read off the theme once by the panel so
/// the painter has no context to ask. [label] is the track's own, and
/// [labels] the palette a clip with a colour of its own takes from.
/// [handle] and [handleFill] are the fade handle's ring and inside, the
/// Audio timeline's own. [full] is a wave column that reaches full scale.
typedef CutLaneColours = ({
  Color label,
  Color soundLabel,
  List<Color> labels,
  Color edge,
  Color picked, Color rising, Color falling,
  Color cross,
  Color lift,
  Color curve,
  Color wedge,
  Color centre,
  Color handle,
  Color handleFill,
  Color plate,
  Color quiet,
  Color drop,
  Color full,
});

/// The composition glyph as a picture the painters can draw, made once by
/// the panel in the name colour, for the clips that play a composition.
typedef CutGlyph = ({ui.Picture picture, Size size, Color? tint});

/// The edges the pointer is over: the hovered clip's own and, while Linked is
/// on, the same edge of the clips linked to it, so it is plain both will
/// move. Over a fade handle [fade] says which end's, the start's when true,
/// and the handle is marked rather than the edge.
typedef CutHover = ({Set<String> clips, BarGrab grab, bool? fade});

class CutTrackPainter extends CustomPainter {
  final CutTrack track;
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
  final ValueListenable<SourceWaveQuery?>? busWave;

  /// The clips on picture tracks that play something with no picture, by
  /// id. They draw as sound clips do.
  final Set<String> soundOnPicture;

  final CutGlyph? compGlyph;
  final CutGlyph? linkGlyph;

  /// A laid-out name, cached by the panel across every track.
  final TextPainter Function(String name, [Color? ink]) nameOf;

  final Map<String, String> transitionNames;

  /// Whether the fade handles are drawn: with the Select tool, which is the
  /// one that drags them.
  final bool handles;

  /// The clip an effect or a preset in hand is over, by id, which is ringed
  /// so it is plain where the drop will land.
  final ValueListenable<String?> dropOn;

  final ValueListenable<({String clip, double db})?> gain;

  final List<String> blendNames;

  final CutLaneColours colours;
  final ClipLook look;
  final ClipLook soundLook;
  final BoxDecoration chip;
  final double radius;

  CutTrackPainter({
    required this.track,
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
    required this.colours,
    required this.look,
    required this.soundLook,
    required this.chip,
    required this.radius,
    required Listenable repaint,
  }) : super(repaint: repaint);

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
    if (dropOn.value == track.id) {
      final left = hScroll.hasClients ? hScroll.offset : 0.0;
      final width = hScroll.hasClients ? hScroll.position.viewportDimension : size.width;
      canvas.drawRect(Rect.fromLTWH(left, 0, width, size.height).deflate(0.5),
          Paint()..color = colours.drop..style = PaintingStyle.stroke);
    }
    canvas.restore();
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
        (held.shift != 0 || held.sub != 0 || held.trackShift != 0);
    // A dragged clip may be entering from outside the window, so the window
    // is widened by the travel.
    final slack = held == null ? 0 : held.shift.abs();
    final from = axis.frameAtExact(viewLeft).floor() - slack;
    final to = axis.frameAtExact(viewLeft + viewWidth).ceil() + slack;
    // A move across tracks: the travelling clips of the grabbed clip's kind
    // leave their own track and are drawn on the one they will land on.
    // Sound crossing between a sound track and a picture track takes the
    // grabbed clip's track alone.
    final moving = held != null &&
        held.trackShift != 0 &&
        held.grab == BarGrab.move &&
        held.tool != CutTool.slide &&
        held.track != null;
    final origin = held?.track ?? index;
    final target = moving ? origin + held.trackShift : origin;
    final crossing = moving && moveRows.moved(origin, target, index) != index;
    final incoming = !moving ? null : tracks[origin].kind == tracks[target].kind
        ? (crossing ? moveRows.moved(target, origin, index) : null)
        : (index == target ? origin : null);
    final mark = hover.value;
    if (track.clips.isEmpty && (!track.takesClips || track.layerWave)) {
      _plainBar(canvas, size, held, rippleHeld);
    } else {
      final (lo, hi) = track.window(from, to);
      if (held == null && mark == null && dropOn.value == null &&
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
      final spans = <(int, int)?>[
        for (var i = lo; i < hi; i++)
          crossing && held.clips.contains(track.clips[i].id.toString())
              ? null
              : cutDraggedSpan(track.clips[i], held, locked: rippleHeld),
      ];
      // Where the right clip carries straight on from the left in the same
      // source, the join is a through edit, a cut with nothing changed
      // across it: a seam, with no corners rounded at it. While a drag has
      // parted them there is no seam.
      bool seam(int i) {
        if (i < lo || i + 1 >= hi) return false;
        final (a, b) = (spans[i - lo], spans[i - lo + 1]);
        return a != null &&
            b != null &&
            a.$2 == b.$1 &&
            track.throughAt[i + 1];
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
      late final seamPaint = _seamPaint();
      for (final i in order) {
        final clip = track.clips[i];
        final span = spans[i - lo];
        if (span == null) continue;
        final sound = _isSound(track, clip);
        final (left, width) = cutPreviewBox(axis, clip, span, held, sound: sound);
        if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
        final box = Rect.fromLTWH(
            left, cutClipInset, width, size.height - cutClipInset * 2);
        if (overwrite && held.clips.contains(clip.id.toString())) {
          canvas.drawRect(box, Paint()..color = colours.edge);
        }
        final seamLeft = seam(i - 1);
        _clipBox(canvas, clip, box, held, mark,
            sound: sound, seamLeft: seamLeft, seamRight: seam(i));
        // A dotted through edit is one painted stripe. Recording each dash
        // separately used to fill the display list when fitting many cuts.
        if (seamLeft && box.height > 3) {
          canvas.drawRect(Rect.fromLTRB(box.left - .5, box.top + 2,
              box.left + .5, box.bottom - 1), seamPaint);
        }
      }
      // Where two clips overlap the overlap is the transition, a dissolve
      // on a picture track and a crossfade on a sound track: the join,
      // drawn as an X across the stretch both play, each side in the curve
      // it takes. A dissolve shows the outgoing picture at what the incoming
      // one leaves, so both its sides follow the incoming clip's shape.
      final paint = Paint()
        ..color = colours.cross
        ..strokeWidth = 1
        ..style = PaintingStyle.stroke;
      final top = cutClipInset + 3;
      final foot = size.height - cutClipInset - 3;
      for (var i = lo; i < hi - 1; i++) {
        final (_, end) = spans[i - lo] ?? (0, 0);
        final (next, _) = spans[i - lo + 1] ?? (0, 0);
        if (next >= end) continue;
        // A dragged clip dropped over a neighbour overwrites it unless Auto
        // crossfade is on, so there is no transition to draw.
        if (held != null &&
            held.grab == BarGrab.move &&
            held.tool != CutTool.slip &&
            (held.shift != 0 || held.trackShift != 0) &&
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
              Paint()..color = colours.cross.withValues(alpha: 0.18));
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
      if (!held.clips.contains(clip.id.toString())) continue;
      final sound = _isSound(other, clip);
      final (left, width) =
          cutPreviewBox(axis, clip, cutDraggedSpan(clip, held), held, sound: sound);
      if (left > viewLeft + viewWidth || left + width < viewLeft) continue;
      final box = Rect.fromLTWH(
          left, cutClipInset, width, size.height - cutClipInset * 2);
      if (overwrite) canvas.drawRect(box, Paint()..color = colours.edge);
      _clipBox(canvas, clip, box, held, null, sound: sound, owner: other);
    }
  }

  /// Whether [clip] on [on] draws as sound: every clip on a sound track,
  /// and one that plays no picture on a picture track.
  bool _isSound(CutTrack on, BridgeClip clip) =>
      on.sound || soundOnPicture.contains(clip.id.toString());

  Paint _seamPaint() {
    final clear = colours.cross.withValues(alpha: 0);
    return Paint()
      ..shader = ui.Gradient.linear(
          const Offset(0, cutClipInset + 2), const Offset(0, cutClipInset + 6),
          [colours.cross, colours.cross, clear, clear], const [0, .5, .5, 1],
          ui.TileMode.repeated);
  }

  Color _labelOf(BridgeClip clip, {bool sound = false}) => switch (shownClipLabel(clip)) {
    final own? => colours.labels[own % colours.labels.length],
    null => sound ? colours.soundLabel : colours.label,
  };

  /// At this scale an idle picture clip consists entirely of its colour edge.
  /// Join touching rectangles of the same colour, preserving gaps, selected
  /// clips and through-edit marks. Audio bands use the ordinary painter.
  void _paintColourEdges(Canvas canvas, double height, int lo, int hi, double viewLeft) {
    if (lo == hi) return;
    canvas.save();
    canvas.translate(viewLeft, 0);
    final paint = Paint();
    final seams = Float32List((hi - lo) * 4);
    var count = 0;
    Color? colour;
    var left = 0.0, right = 0.0;
    for (var i = lo; i < hi; i++) {
      final clip = track.clips[i];
      final x = axis.xOf(clip.startFrame) - viewLeft;
      final next = currentSelection().isNotEmpty && currentSelection().contains(clip.id.toString())
          ? colours.picked : _labelOf(clip);
      if (next != colour || x > right) {
        if (colour != null) {
          canvas.drawRect(Rect.fromLTRB(left, cutClipInset, min(x, right),
              height - cutClipInset), paint..color = colour);
        }
        colour = next;
        left = x;
      }
      right = x + clipEdgeWidth;
      if (i > lo && track.throughAt[i]) {
        seams[count++] = x;
        seams[count++] = cutClipInset + 2;
        seams[count++] = x;
        seams[count++] = height - cutClipInset - 1;
      }
    }
    canvas.drawRect(Rect.fromLTRB(left, cutClipInset, right, height - cutClipInset),
        paint..color = colour!);
    if (count > 0 && height > 2 * cutClipInset + 3) {
      canvas.drawRawPoints(ui.PointMode.lines,
          Float32List.sublistView(seams, 0, count), _seamPaint()..strokeWidth = 1);
    }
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
      List<(int, int)?> spans, CutDrag? held, CutHover? mark) {
    if (fps <= 0) return;
    if (held == null && !track.hasFades &&
        (!handles || track.longestClip * axis.perFrame < cutFadeHandleMinWidth)) {
      return;
    }
    final corners = <(double, bool)>[];
    for (var i = lo; i < hi; i++) {
      final clip = track.clips[i];
      final span = spans[i - lo];
      if (span == null) continue;
      final (start, end) = span;
      final id = clip.id.toString();
      final mine = held != null && held.clips.contains(id);
      // The neighbours either side, by their dragged spans: the one before
      // overlaps the start when it ends after it, the one after overlaps
      // the end when it starts before it; a neighbour meeting an end makes
      // that end a dissolve's, with no fade handle.
      final before = i > lo ? spans[i - lo - 1]?.$2 : null;
      final after = i + 1 < hi ? spans[i - lo + 1]?.$1 : null;
      final overBefore = before != null && before > start;
      final overAfter = after != null && after < end;
      final into = cutFadeFrames(clip, fps,
          into: true, shift: mine && held.fade == true ? held.shift : 0);
      if (!overBefore && into > 0) {
        _paintFade(canvas, size.height, clip, start, start + into, rising: true);
      }
      final out = cutFadeFrames(clip, fps,
          into: false, shift: mine && held.fade == false ? held.shift : 0);
      if (!overAfter && out > 0) {
        _paintFade(canvas, size.height, clip, end - out, end, rising: false);
      }
      if (!handles || axis.xOf(end) - axis.xOf(start) < cutFadeHandleMinWidth) {
        continue;
      }
      final lit = mark != null && mark.clips.contains(id);
      if (before == null || before < start) {
        corners.add((axis.xOf(start + into), lit && mark.fade == true));
      }
      if (after == null || after > end) {
        corners.add((axis.xOf(end - out), lit && mark.fade == false));
      }
    }
    for (final (x, lit) in corners) {
      _handle(canvas, x, lit: lit);
    }
  }

  void _paintFade(Canvas canvas, double height, BridgeClip clip,
      num from, num to, {required bool rising}) {
    final left = axis.xOf(from);
    final right = axis.xOf(to);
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
    final colour = rising ? colours.rising : colours.falling;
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

  /// A fade handle's mark, the Audio timeline's: a small square stood on its
  /// corner, three pixels down from the handle's top. Hovered, its outline
  /// is lifted to the text colour, as a hovered edge is lifted.
  void _handle(Canvas canvas, double x, {required bool lit}) {
    final side = lit ? 9.0 : 7.0;
    canvas.save();
    canvas.translate(x - side / 2, 5.5 - side / 2);
    HandleDotPainter(
      colour: lit ? colours.lift : colours.handle,
      fill: lit ? colours.lift : colours.handleFill,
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
    var end = bus ? axis.frames : info.outFrame.toInt();
    final ripple = locked || bus ? 0 : cutRippleOf(held);
    if (ripple != 0 && start >= held!.rippleFrom!) {
      start += ripple;
      end += ripple;
    }
    final (left, width) = cutClipBox(axis, start, end);
    final box =
        Rect.fromLTWH(left, cutClipInset, width, size.height - cutClipInset * 2);
    final label = track.below ? colours.soundLabel : colours.label;
    final quiet = _quiet(sound: track.below);
    final face = track.below ? soundLook : look;
    face.fill(canvas, box, label, muted: quiet);
    face.marks(canvas, box, label, muted: quiet);
    // A layer's own sound row: its wave under its name. The peaks are on the
    // layer's clock, which starts where its source does. A bus's mix is on
    // the comp's.
    final own = track.layerWave;
    if ((own || bus) && !spectral) {
      _drawWave(canvas, track.id, box, label, gainDb: bus ? 0 : info.audioGainDb);
    }
    final header = own || bus ? _soundHeader(box) : 0.0;
    _name(canvas, info.name, box,
        ink: _ink(colours.label, quiet),
        gainDb: 0,
        from: clipEdgeWidth + 4,
        band: header > 0 ? header : null);
  }

  bool _quiet({required bool sound}) {
    final s = track.entry.info.switches;
    return !(sound ? s.audible : s.visible);
  }

  Color _ink(Color label, bool quiet) =>
      quiet ? colours.quiet : look.m.barLabel(label);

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
        ..color = colours.label.withValues(alpha: cutReachAlpha),
    );
  }

  /// The edge under the pointer, and the same edge of the clips linked to
  /// it: the leading edge lifted a step toward the text colour, as a hovered
  /// bar's is in the Timeline, and the trailing edge given the same strip.
  void _hoverEdge(Canvas canvas, Rect box, CutHover mark, Color label) {
    final left =
        mark.grab == BarGrab.trimIn ? box.left : box.right - clipEdgeWidth;
    canvas.drawRect(
      Rect.fromLTWH(left, box.top, clipEdgeWidth, box.height),
      Paint()
        ..color = Color.lerp(label, colours.lift, clipEdgeHoverLift)!,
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
      double room = 0,
      bool ground = false}) {
    final end = box.right - 1 - room;
    if (name.isEmpty || end - box.left - from < 12) return;
    final text = nameOf(name, ink);
    final level =
        gainDb.abs() >= 0.05 ? nameOf(clipGainWords(gainDb)) : null;
    const pad = 4.0;
    final chipWide = level == null ? 0.0 : level.width + pad * 2;
    final shows = level != null && end - box.left - from >= chipWide + 16;
    final at = Offset(
        box.left + from, box.top + ((band ?? box.height) - text.height) / 2);
    final nameEnd = shows ? end - chipWide - 3 : end;
    canvas.save();
    canvas.clipRect(
        Rect.fromLTRB(box.left + 1, box.top + 1, nameEnd, box.bottom - 1));
    // A sound clip on a track too short for a header has its name over its
    // wave, so the name stands on a ground of its own.
    if (ground) {
      canvas.drawRRect(
          RRect.fromRectAndRadius(
              Rect.fromLTWH(at.dx - 3, at.dy, text.width + 6, text.height),
              Radius.circular(radius)),
          Paint()..color = colours.plate.withValues(alpha: 0.75));
    }
    text.paint(canvas, at);
    canvas.restore();
    if (!shows) return;
    final left = min(at.dx + text.width + 4, end - chipWide);
    final high = min(level.height + 2, (band ?? box.height) - 2);
    final chip = Rect.fromLTWH(left,
        box.top + ((band ?? box.height) - high) / 2, chipWide, high);
    canvas.drawRRect(RRect.fromRectAndRadius(chip, Radius.circular(radius)),
        Paint()..color = colours.plate.withValues(alpha: 0.9));
    level.paint(
        canvas, Offset(chip.left + pad, chip.top + (high - level.height) / 2));
  }

  /// The header a sound clip keeps for its name above its wave, the Audio
  /// timeline's own, or none on a row too short to hold both.
  double _soundHeader(Rect box) =>
      box.height >= audioClipHeader * 2 ? audioClipHeader : 0;

  void _clipBox(Canvas canvas, BridgeClip clip, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, bool seamLeft = false, bool seamRight = false,
      CutTrack? owner}) {
    _clipBody(canvas, clip, box, held, mark,
        sound: sound, seamLeft: seamLeft, seamRight: seamRight);
    _clipKeys(canvas, owner ?? track, clip, box, sound: sound);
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

  void _clipBody(Canvas canvas, BridgeClip clip, Rect box, CutDrag? held,
      CutHover? mark,
      {required bool sound, required bool seamLeft, required bool seamRight}) {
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
      final picked = currentSelection().contains(id);
      canvas.drawRect(box, Paint()..color = picked ? colours.picked : label);
      if (sound) {
        if (!spectral) _wave(canvas, clip, box, null, label, header: false);
      } else if (_bandOf(clip, box) case final band when band > 0) {
        _wave(canvas, clip,
            Rect.fromLTRB(box.left, box.bottom - band, box.right, box.bottom),
            null, label, header: false);
      }
      return;
    }
    // A copy of a graphics template goes by what its first text control
    // says, so twenty lower thirds read as twenty names.
    final name = shownClipStripName(clip);
    if (held != null) _reach(canvas, clip, box, held);
    final picked = currentSelection().contains(id);
    final quiet = _quiet(sound: sound);
    final ink = _ink(label, quiet);
    final face = sound ? soundLook : look;
    final strip =
        sound ? _soundHeader(box) : min(clipStripHeight, box.height);
    face.fill(canvas, box, label,
        selected: picked,
        muted: quiet,
        squareLeft: seamLeft,
        squareRight: seamRight,
        strip: strip);
    paintCopyEnds(canvas, box, clip.copy,
        pxPerSecond: fps > 0 ? axis.xOf(fps.round()) - axis.xOf(0) : 0,
        ink: colours.edge);
    // The buttons on the clip in hand or under the pointer only. A clip with
    // effects keeps its lit fx in the chips at rest.
    final badges = overClip.value == id || picked
        ? cutBadgesOf(track, clip, box, axis, picture: !sound)
        : const <(CutBadge, Rect)>[];
    void over() {
      face.marks(canvas, box, label,
          selected: picked,
          muted: quiet,
          squareLeft: seamLeft,
          squareRight: seamRight);
      if (mark != null && mark.fade == null && mark.clips.contains(id)) {
        _hoverEdge(canvas, box, mark, label);
      }
      if (dropOn.value == id) {
        canvas.drawRRect(
            RRect.fromRectAndRadius(box.deflate(1), Radius.circular(radius)),
            Paint()
              ..style = PaintingStyle.stroke
              ..strokeWidth = 2
              ..color = colours.drop);
      }
    }

    if (sound) {
      final header = _soundHeader(box);
      if (!spectral || held != null) _wave(canvas, clip, box, held, label);
      _gainLine(canvas, clip, box);
      over();
      final chips = _chips(canvas, clip, box,
          band: header > 0 ? header : null, badges: badges);
      _name(canvas, name, box,
          ink: ink,
          gainDb: clip.gainDb,
          band: header > 0 ? header : null,
          ground: header == 0,
          room: chips,
          from: _glyph(canvas, clip, box,
              ink: ink,
              from: clipEdgeWidth + 4,
              band: header > 0 ? header : null,
              ground: header == 0));
      _badges(canvas, clip, badges);
      return;
    }
    // A picture clip that is heard has its sound in a band along the foot
    // of the box, and its picture above it, under the name's strip.
    final band = _bandOf(clip, box);
    if (band > 0) {
      _wave(
          canvas,
          clip,
          Rect.fromLTRB(box.left, box.bottom - band, box.right, box.bottom),
          held,
          label,
          header: false);
    }
    final above =
        Rect.fromLTRB(box.left, box.top, box.right, box.bottom - band);
    final view = hScroll.hasClients ? hScroll.offset : above.left;
    final end = hScroll.hasClients ? view + hScroll.position.viewportDimension : above.right;
    final visible = above.deflate(1).intersect(Rect.fromLTRB(view, above.top, end, above.bottom));
    final painted = !visible.isEmpty && strips.paint(canvas, track.entry.layer, clip, above, visible,
        axis.perFrame * fps,
        slip: cutSourceShift(clip, held) / fps);
    // The name keeps to the top band whether the buttons show or not, so it
    // stays put as the pointer comes and goes.
    over();
    final chips = _chips(canvas, clip, box, band: strip, badges: badges);
    _name(canvas, name, box,
        ink: ink,
        gainDb: clip.gainDb,
        band: strip,
        ground:painted,
        room: chips,
        from: _glyph(canvas, clip, box,
            ink: ink, from: clipEdgeWidth + 4, band: strip,ground:painted));
    _badges(canvas, clip, badges);
    _opacityLine(canvas, clip, box);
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
          ..color = colours.curve);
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
          ..color = colours.curve);
  }

  void _badges(Canvas canvas, BridgeClip clip, List<(CutBadge, Rect)> badges) {
    for (final (kind, at) in badges) {
      if (kind != CutBadge.properties || openClips.contains('c:${clip.id}')) {
        canvas.drawRRect(RRect.fromRectAndRadius(at, Radius.circular(radius)),
            Paint()..color = colours.handleFill.withValues(alpha: 0.85));
      }
      switch (kind) {
        case CutBadge.properties:
          final c = at.center;
          final open = openClips.contains('c:${clip.id}');
          paintTimelineChevron(canvas, c, open, open ? colours.picked : colours.handle);
        case CutBadge.fx:
          final text = nameOf('fx');
          final lit = clip.effects.isNotEmpty && clip.fx;
          if (!lit) {
            canvas.saveLayer(
                at, Paint()..color = colours.edge.withValues(alpha: 0.5));
          }
          text.paint(
              canvas,
              Offset(at.center.dx - text.width / 2,
                  at.center.dy - text.height / 2));
          if (!lit) canvas.restore();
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
                ..color = colours.handle);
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
      {double? band, List<(CutBadge, Rect)> badges = const []}) {
    final past = clip.startExact - clip.startFrame.toInt();
    final words = <(TextPainter, bool)>[
      if (past.abs() >= 0.005)
        (nameOf('${past > 0 ? '+' : ''}${past.toStringAsFixed(2)}'), true),
      if (clip.blend case final blend? when blend < blendNames.length)
        (nameOf(blendNames[blend]), true),
      if (clip.effects.isNotEmpty && badges.isEmpty) (nameOf('fx'), clip.fx),
    ];
    const pad = 4.0;
    const gap = 3.0;
    final start = badges.isEmpty ? box.right - pad : badges.last.$2.left - gap;
    final tall = band ?? box.height;
    var right = start;
    final glyph = linkGlyph;
    if (clip.link != null && box.width >= linkedClipMarkMinWidth &&
        tall >= linkedClipMarkWidth && glyph != null && !glyph.size.isEmpty) {
      final side = linkedClipMarkWidth;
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
      if (right - wide < box.left + clipEdgeWidth + 4) break;
      final high = min(text.height + 2, tall - 2);
      final chip = Rect.fromLTWH(
          right - wide, box.top + (tall - high) / 2, wide, high);
      canvas.drawRRect(
          RRect.fromRectAndRadius(chip, Radius.circular(radius)),
          Paint()..color = colours.plate.withValues(alpha: lit ? 0.9 : 0.5));
      if (!lit) {
        canvas.saveLayer(chip, Paint()..color = colours.edge.withValues(alpha: 0.45));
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
      {required Color ink, required double from, double? band, bool ground = false}) {
    if (cutClipChevron(box) case final rect? when handles) {
      _badges(canvas, clip, [(CutBadge.properties, rect)]);
      from = rect.right - box.left + 2;
    }
    if (clipHolds(clip)) {
      return _mark(canvas, clip, box, from, band,
          ink: ink, ground: ground, draw: _bars);
    }
    if (clip.angle != null) {
      return _mark(canvas, clip, box, from, band,
          ink: ink, ground: ground, draw: _squares);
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

  /// A mark before the name, drawn by [draw] on a 16-unit grid in the name's
  /// colour, on the name's ground where it has one: a hold's pause bars, a
  /// multicam clip's squares. Answers where the name then starts.
  double _mark(
      Canvas canvas, BridgeClip clip, Rect box, double from, double? band,
      {required bool ground,
      required Color ink,
      required void Function(Canvas canvas, double side, Paint paint) draw}) {
    final tall = band ?? box.height;
    final side = min(iconSize, tall - 4);
    if (box.width - from < side + 12) return from;
    final name = nameOf(clip.sourceName);
    final top = box.top + (tall - side) / 2;
    if (ground) {
      final y = box.top + (tall - name.height) / 2;
      canvas.drawRRect(
          // Square on the right, where the name's own ground carries on.
          RRect.fromRectAndCorners(
              Rect.fromLTWH(box.left + from - 3, y, side + 3, name.height),
              topLeft: Radius.circular(radius),
              bottomLeft: Radius.circular(radius)),
          Paint()..color = colours.plate.withValues(alpha: 0.75));
    }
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
        slip: cutSourceShift(clip, held) / fps, header: header, gainDb: db + track.entry.info.audioGainDb);
  }

  void _drawWave(Canvas canvas, String id, Rect box, Color label,
      {double slip = 0, bool header = true, double gainDb = 0}) {
    if (axis.perFrame <= 0 || fps <= 0 || box.width <= 2) return;
    final area = Rect.fromLTRB(box.left, box.top + (header ? _soundHeader(box) : 1),
        box.right, box.bottom - 1);
    final viewport = hScroll.hasClients ? hScroll.offset : 0.0;
    final right = hScroll.hasClients ? viewport + hScroll.position.viewportDimension : box.right;
    // Keep source samples under the one-pixel clip border in the overview.
    // At fit zoom that pixel can hold many seconds of audio.
    canvas.save();
    canvas.clipRect(Rect.fromLTRB(box.left + 1, area.top, box.right - 1, area.bottom));
    sourceWaves.paint(canvas, id, area, max(box.left, viewport),
        min(box.right, right), 1 / (axis.perFrame * fps), slip, gainDb,
        Color.lerp(label, colours.lift, 0.78)!,columnsOf:busWave?.value);
    canvas.restore();
  }

  @override
  bool shouldRepaint(CutTrackPainter old) =>
      old.track != track || old.busWave != busWave ||
      old.spectral != spectral ||
      old.transitionNames != transitionNames ||
      !setEquals(old.openClips, openClips) ||
      !listEquals(old.layerKeyFrames, layerKeyFrames) ||
      old.keyInk != keyInk ||
      old.index != index ||
      drag.value != null && old.tracks != tracks ||
      old.axis.frames != axis.frames ||
      old.axis.width != axis.width ||
      old.fps != fps ||
      !setEquals(old.selected, selected) ||
      !setEquals(old.soundOnPicture, soundOnPicture) ||
      old.compGlyph != compGlyph ||
      old.linkGlyph != linkGlyph ||
      old.handles != handles ||
      old.blendNames != blendNames ||
      old.colours != colours ||
      old.look != look ||
      old.soundLook != soundLook ||
      old.chip != chip ||

      old.radius != radius;
}
