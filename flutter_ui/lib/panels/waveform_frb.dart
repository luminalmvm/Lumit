// Drawing a waveform: the single wave, the multiwave stack, and the rule that
// decides which stretch of audio to ask the engine for.
//
// In plain terms: the engine hands back a *summary* of a stretch of sound —
// for each bucket, how far the signal swung down, how far it swung up, and how
// much energy it carried. This file turns that into pixels, and works out what
// to ask for in the first place.
//
// Two things make it more than a for-loop over buckets.
//
// **The resolution follows the zoom.** A summary is only ever as detailed as
// the window it was taken over, so a lane asks for the stretch it is actually
// showing, at one bucket per pixel column. Zoom in and it asks again over a
// shorter stretch, and the wave gains detail instead of growing blocky.
// [WaveformRequest] is that ask, and it deliberately rounds itself off so that
// nudging the scrollbar does not send a fresh request per pointer move.
//
// **The multiwave.** One wave says how loud a moment is and nothing about what
// is in it: a mastered track is a solid block whether it is a kick, a snare or
// a vocal. So the engine can split the sound into three bands and summarise
// each, and [WaveformPainter] draws all three **over one another in the same
// lane** — so a kick and a hi-hat are told apart inside one silhouette, at a
// row height where three separate lanes would each be six pixels tall and say
// nothing.
//
// Two rules make three overlaid waves readable rather than a pile.
//
// **Lightest at the back.** The bands are drawn treble first and bass last, so
// the pale end of the ramp sits behind and each darker band lands in front of
// it. A dark shape on a pale one reads as two shapes; the other way round the
// pale one swallows what is under it.
//
// **Each one a little higher.** Every band after the first is lifted a couple
// of pixels above the one behind it. Perfectly concentric waves hide each
// other wherever they happen to agree — which, for three bands of one sound,
// is most of the time; the offset keeps a sliver of each visible whatever the
// others are doing, the way a fanned hand of cards shows every card.
//
// Overlaid rather than stacked on purpose: the whole point is to see *inside*
// the wave you are already reading, not to read three small waves and add them
// up in your head. The single wave stays available in Settings for anyone who
// wants the plain picture, and is drawn exactly as it always was.
//
// **Where the wave sits** is a second, independent choice ([WaveformStyle]). A
// waveform is symmetrical about silence, so half of a centred one is a mirror
// of the other half and says nothing twice. Folding it onto the floor spends
// the whole row's height on the half that carries the information, which reads
// far better in a short row and is the shape most NLEs draw. Centred is the
// default because it is what the eye expects of a *wave*; from the bottom is
// there for anyone who would rather have the height.
//
// **How much room it has** is the last of it. A waveform lane in the
// Timeline is only ever open under its own **Waveform** twirl, and that twirl's
// own row is empty lane space — so the lane is drawn twice a row tall, standing
// on its own floor and reaching up through the row above. A centred wave then
// sits about the divider between the two, which is where silence actually is,
// and one rising from the floor gets both rows to rise through. Only the
// painting reaches up; the row is the height it always was, so nothing in the
// outline or the lane stack moves.

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/clip_peaks.dart';

import '../state/settings.dart' show WaveformScale;
import '../theme/theme.dart';

/// The most buckets one request may ask for. Mirrors `MAX_PEAK_BUCKETS` on the
/// engine side — the engine clamps too, and asking for what it will not give
/// would mean a lane whose buckets and columns quietly disagree.
const int maxPeakBuckets = 4096;

const double pixelsPerBucket = 1;

/// A lane's ask: which stretch of a source to summarise, and how finely.
///
/// **Rounded on purpose.** The window is snapped outward to a grid a fraction
/// of its own width, and the bucket count to a power of two, so scrolling by a
/// pixel or nudging the zoom leaves the request identical and no new work is
/// started. Only a real move — a zoom step, a scroll of a fair part of the
/// view — changes it.
@immutable
class WaveformRequest {
  final double startSeconds;
  final double endSeconds;
  final int buckets;

  const WaveformRequest({
    required this.startSeconds,
    required this.endSeconds,
    required this.buckets,
  });

  /// The request for a lane showing `[start, end)` seconds across `pixels`
  /// pixels, padded either side so a small scroll stays inside what has
  /// already been fetched.
  ///
  /// Returns null when there is nothing to draw — a zero-width lane, or a
  /// window with no time in it.
  static WaveformRequest? forView({
    required double startSeconds,
    required double endSeconds,
    required double pixels,
  }) {
    if (!(endSeconds > startSeconds) || !(pixels > 0)) return null;
    final span = endSeconds - startSeconds;
    // Half a view either side: enough that ordinary scrolling never outruns
    // the fetched window, cheap enough that it is one request either way.
    final pad = span * 0.5;
    final grid = span * 0.25;
    // The start snaps to the grid and the *width* is a whole number of grid
    // steps — rather than snapping both ends, which would round two boundaries
    // and change the window twice as often for no more coverage.
    final from = ((startSeconds - pad) / grid).floorToDouble() * grid;
    final to = from + ((span + pad * 2) / grid).ceilToDouble() * grid;
    final wanted = pixels / pixelsPerBucket * (to - from) / span;
    final buckets = _roundUpToPowerOfTwo(wanted.ceil()).clamp(64, maxPeakBuckets);
    return WaveformRequest(startSeconds: from, endSeconds: to, buckets: buckets);
  }

  /// Keep Cut windows on a time grid independent of clip width. Panning
  /// changes the window in blocks, while nearby zoom levels share the same
  /// time per bucket. Leave some room beyond both visible edges.
  static WaveformRequest? forCutView({
    required double startSeconds,
    required double endSeconds,
    required double secondsPerPixel,
    double? durationSeconds,
  }) {
    final span = endSeconds - startSeconds;
    if (!(span > 0) || !(secondsPerPixel > 0)) return null;
    final wanted = math.max(secondsPerPixel / 2, span / (maxPeakBuckets - 512));
    final step = math.pow(2, (math.log(wanted) / math.ln2).ceil()).toDouble();
    final block = step * 128;
    var start = (startSeconds / block).floor() * block - block;
    var end = (endSeconds / block).ceil() * block + block;
    if (durationSeconds != null) {
      start = math.max(0, start);
      end = math.min(durationSeconds, end);
    }
    if (!(end > start)) return null;
    return WaveformRequest(
      startSeconds: start,
      endSeconds: end,
      buckets: ((end - start) / step).ceil().clamp(1, maxPeakBuckets),
    );
  }

  /// The key this request files its answer under: two requests with the same
  /// key would fetch the same summary, so the second is never sent.
  String get key => '${startSeconds.toStringAsFixed(4)}'
      '|${endSeconds.toStringAsFixed(4)}|$buckets';

  @override
  bool operator ==(Object other) =>
      other is WaveformRequest &&
      other.startSeconds == startSeconds &&
      other.endSeconds == endSeconds &&
      other.buckets == buckets;

  @override
  int get hashCode => Object.hash(startSeconds, endSeconds, buckets);
}

/// The rate the engine takes a wave's samples at, as it takes its peaks.
const double waveSampleRate = 48000;

bool waveWantsSamples(double secondsPerPixel) =>
    secondsPerPixel > 0 && secondsPerPixel * waveSampleRate < 1;

/// The samples kept with the peaks they were fetched alongside, so every
/// painter handed those peaks draws them and no lane holds a map of its own.
final Expando<BridgeAudioSamples> _samplesOf = Expando('wave samples');

/// [peaks] with the samples over [request]'s window kept beside them, where
/// a wave drawn at [secondsPerPixel] has passed one sample per pixel.
/// [fetch] asks the engine for them, off the build as the peaks are; a
/// refusal leaves the peaks as they are.
Future<BridgeAudioPeaks> withSamples(
    BridgeAudioPeaks peaks,
    double secondsPerPixel,
    WaveformRequest request,
    Future<BridgeAudioSamples> Function(double start, double end) fetch) async {
  if (!waveWantsSamples(secondsPerPixel)) return peaks;
  try {
    final samples = await fetch(request.startSeconds, request.endSeconds);
    if (samples.frames > 0) _samplesOf[peaks] = samples;
  } catch (_) {
  }
  return peaks;
}

/// The height a level is drawn at on [scale], its sign kept, so the curve is
/// the same either side of silence. Logarithmic puts -60 dB at the centre and
/// 0 dB at the edge.
double _level(double v, WaveformScale scale) {
  final a = v.abs();
  final h = switch (scale) {
    WaveformScale.linear => a,
    WaveformScale.squareRoot => math.sqrt(a),
    WaveformScale.logarithmic =>
      a <= 0.001 ? 0.0 : (1 + math.log(a) / math.ln10 / 3).clamp(0.0, 1.0),
  };
  return v < 0 ? -h : h;
}

int _roundUpToPowerOfTwo(int n) {
  var p = 64;
  while (p < n && p < maxPeakBuckets) {
    p *= 2;
  }
  return p;
}

/// What every open lane has been given to draw, and the word the lanes wait
/// on.
///
/// A summary is fetched off the build and arrives whenever it arrives. The
/// panel used to answer each arrival with a `setState` of its own, so opening
/// ten lanes, or scrolling them, rebuilt the whole Timeline once per lane per
/// window — the panel-wide rebuild docs/impl/ui-performance.md §4.4 rules out.
/// The lanes listen here instead: an answer repaints the open waveform lanes
/// and touches nothing else in the table.
///
/// The maps are written in place and the word is said once at the end of a
/// pass, because a pass over the layers usually settles several of them.
class AudioLaneSummaries extends ChangeNotifier {
  final Map<String, BridgeAudioPeaks> peaks = {};

  /// Each spectral-mode lane's spectrogram window, the same bargain for the
  /// other picture. A layer holds one or the other, never both.
  final Map<String, BridgeSpectrogram> spectra = {};

  void changed() => notifyListeners();
}

@immutable
class WaveformStyle {
  final bool multiwave;

  /// Stand the wave on the floor of its row, rectified, instead of centring it
  /// about silence. Each column then reaches up by how far the signal swung
  /// *either* way, so the whole row's height carries signal rather than half
  /// of it mirroring the other half.
  final bool fromBottom;

  /// How the height follows the level. A mix sits well below full scale for
  /// most of its length, so a linear wave spends the box on room nothing
  /// reaches into; the square root and decibels lift the quiet end. The sign
  /// rides through, so a centred wave still swings both ways.
  final WaveformScale scale;
  final bool pixelEnvelope;

  const WaveformStyle({
    this.multiwave = true,
    this.fromBottom = false,
    this.scale = WaveformScale.linear,
    this.pixelEnvelope = false,
  });

  /// What the peaks are fetched for. Only [multiwave] reaches the engine —
  /// where the wave sits is a drawing decision, so switching it repaints
  /// without asking for anything.
  bool get needsBands => multiwave;

  @override
  bool operator ==(Object other) =>
      other is WaveformStyle &&
      other.multiwave == multiwave &&
      other.fromBottom == fromBottom &&
      other.scale == scale &&
      other.pixelEnvelope == pixelEnvelope;

  @override
  int get hashCode => Object.hash(multiwave, fromBottom, scale, pixelEnvelope);
}

/// The waveform of one span of audio, drawn a pixel column at a time.
///
/// The peaks carry their own clock — source seconds for a layer, clip-local
/// seconds for a Sequence clip — and the painter is told how to get from a
/// canvas x to that clock: `time(x) = originSeconds + x * secondsPerPixel`.
/// Both callers are straight lines in x, which is what lets a bar be dragged
/// or a clip slid with the wave following it and nothing refetched.
/// One channel of [peaks] alone, for a lane that draws them stacked.
BridgeAudioPeaks peaksChannel(BridgeAudioPeaks peaks, int channel) {
  final size = peaks.bands * peaks.buckets * 3;
  return BridgeAudioPeaks(
    durationSeconds: peaks.durationSeconds,
    startSeconds: peaks.startSeconds,
    endSeconds: peaks.endSeconds,
    bands: peaks.bands,
    buckets: peaks.buckets,
    values: Float32List.sublistView(
        peaks.values, channel * size, (channel + 1) * size),
    channels: 1,
  );
}

class WaveformPainter extends CustomPainter {
  final BridgeAudioPeaks? peaks;

  /// The peaks' own clock at canvas x = 0.
  final double originSeconds;
  final double secondsPerPixel;

  final double left;
  final double right;

  final WaveformColours colours;

  final WaveformStyle style;

  final double inset;

  /// How tall to draw, when that is taller than the row the painter sits in.
  /// The wave is anchored to the **bottom** of `size` and reaches up past its
  /// top; null means the row's own height, which is what a clip uses.
  ///
  /// The Timeline's lane passes twice a row here. A waveform row is
  /// only ever there under its own **Waveform** twirl, and that twirl's row is
  /// empty lane space — so the wave is given both rows and a centred one is
  /// drawn about the divider between them, which is the line silence actually
  /// sits on. Nothing about the layout moves: the row is the height it always
  /// was, and only the painting reaches above it.
  final double? height;

  /// The gain the sound is played at, in dB: the clip's and the layer's, which
  /// the wave is drawn after. Volume has its own line and stays out of it.
  final double gainDb;

  /// The colour of a column whose gained peak reaches full scale, null to
  /// leave it in the band's own.
  final Color? full;

  const WaveformPainter({
    required this.peaks,
    required this.originSeconds,
    required this.secondsPerPixel,
    required this.left,
    required this.right,
    required this.colours,
    this.style = const WaveformStyle(),
    this.inset = 1,
    this.height,
    this.gainDb = 0,
    this.full,
  });

  /// The bands to draw, back to front: which slice of the answer each one is,
  /// and what colour it takes.
  ///
  /// Treble first and bass last — the band order reversed, so the palest end
  /// of the ramp sits behind and each darker band lands in front of it. A dark
  /// shape on a pale one reads as two shapes; the other way round the pale one
  /// swallows what is under it. Fixed by band rather than worked out from the
  /// colours, so the picture is the same whatever a theme makes of them.
  List<({int band, Color colour})> get _bandOrder =>
      switch (peaks?.bands ?? 0) {
        3 => [
            (band: 2, colour: colours.high),
            (band: 1, colour: colours.mid),
            (band: 0, colour: colours.low),
          ],
        _ => [(band: 0, colour: colours.rest)],
      };

  @override
  void paint(Canvas canvas, Size size) {
    final held = peaks;
    if (held == null) return;
    final samples = _samplesOf[held];
    if (samples != null && waveWantsSamples(secondsPerPixel)) {
      _paintSamples(canvas, size, samples);
      return;
    }
    if (held.buckets == 0 || held.values.isEmpty) return;
    if (held.channels == 2) {
      final half = Size(size.width, size.height / 2);
      for (var c = 0; c < 2; c++) {
        canvas.save();
        canvas.translate(0, half.height * c);
        WaveformPainter(
          peaks: peaksChannel(held, c),
          originSeconds: originSeconds,
          secondsPerPixel: secondsPerPixel,
          left: left,
          right: right,
          colours: colours,
          style: style,
          inset: inset,
          height: height == null ? null : height! / 2,
          gainDb: gainDb,
          full: full,
        ).paint(canvas, half);
        canvas.restore();
      }
      return;
    }
    if (!(held.endSeconds > held.startSeconds)) return;
    // No zoom is no mapping from a column to a moment, so there is no wave to
    // draw — the spectral lane refuses the same reading.
    if (!(secondsPerPixel > 0)) return;
    // Nothing outside the fetched window is drawn, so nothing outside it is
    // walked either. The summary covers the visible stretch and half a view
    // each side; the bar it sits in can be dozens of screenfuls wide once the
    // zoom is in, and walking all of that to fill one screenful is most of the
    // work a close-in lane was doing.
    final from = math.max(
        math.max(0.0, left), (held.startSeconds - originSeconds) / secondsPerPixel);
    final to = math.min(
        math.min(size.width, right),
        (held.endSeconds - originSeconds) / secondsPerPixel);
    if (!(to > from)) return;

    final bands = _bandOrder;
    // One lane, whichever this is: the stack is drawn *through* the wave, not
    // beside it.
    final stacked = bands.length > 1;
    // The band the wave is drawn in: as tall as [height] asks for, standing on
    // the bottom of the row and reaching up from there. Equal to the row
    // itself unless a lane has borrowed the empty row above it.
    final tall = height ?? size.height;
    final top = size.height - tall;
    // Centred about silence, or stood on the floor of the band. Standing on the
    // floor spends the whole height on one rectified half, so `reach` is twice
    // what a centred wave's is.
    final baseline = style.fromBottom ? top + tall - inset : top + tall / 2;
    // How far each band sits above the one behind it, and how much room that
    // costs the wave itself. Proportional to the band so a tall clip fans wider
    // than a 22 px lane, and capped at both ends: below a pixel the offset is
    // invisible, above a few it eats more amplitude than it earns.
    final step = stacked ? (tall * 0.08).clamp(1.0, 4.0) : 0.0;
    final fan = step * (bands.length - 1);
    final reach = math.max(
      0.5,
      (style.fromBottom ? tall - inset * 2 : tall / 2 - inset) - fan,
    );
    final buckets = held.buckets;
    final span = held.endSeconds - held.startSeconds;
    final curved = style.scale;
    final gain = gainDb == 0 ? 1.0 : math.pow(10, gainDb / 20).toDouble();
    final bucketWidth = secondsPerPixel * buckets / span;
    // Every column of a band goes into one list and is drawn in one call.
    // A line at a time is a draw call per column per band, and a lane is a
    // couple of thousand columns wide: ten stacked lanes came to sixty
    // thousand calls a frame, which is what made the Audio workspace crawl.
    // The picture is the same one, said in a way the rasteriser can take in a
    // single bite.
    final room = (to.ceil() - from.floor() + 1) * 4;
    final bodyLines = Float32List(room);
    final coreLines = stacked ? null : Float32List(room);
    final fullColour = full;
    final fullLines = fullColour == null ? null : Float32List(room);

    for (var drawn = 0; drawn < bands.length; drawn++) {
      final band = bands[drawn].band;
      final colour = bands[drawn].colour;
      final floor = baseline - step * drawn;
      // The single wave keeps its softened envelope and its solid energy core
      // — the shape people already read. A band in the stack is drawn solid
      // and coreless instead: three softened envelopes over one another blend
      // into a wash, where three solid ones let the brightest reach through.
      final body = Paint()
        ..color = stacked ? colour : colour.withValues(alpha: colour.a * (style.pixelEnvelope ? 0.5 : 0.8))
        ..strokeWidth = 1;
      final core = Paint()
        ..color = colour
        ..strokeWidth = 1;
      var bodyAt = 0;
      var coreAt = 0;
      var fullAt = 0;

      for (var x = from.floorToDouble(); x < to; x += 1) {
        final seconds = originSeconds + (x + 0.5) * secondsPerPixel;
        final at = (seconds - held.startSeconds) / span * buckets;
        if (at < 0 || at >= buckets) continue;
        final first = style.pixelEnvelope
            ? math.max(0, (at - bucketWidth / 2).floor())
            : at.floor();
        final end = style.pixelEnvelope
            ? math.min(buckets, (at + bucketWidth / 2).ceil())
            : first + 1;
        var rawLo = double.infinity;
        var rawHi = -double.infinity;
        var energy = 0.0;
        var weight = 0.0;
        for (var bucket = first; bucket < end; bucket++) {
          final base = 3 * (band * buckets + bucket);
          if (base + 2 >= held.values.length) break;
          rawLo = math.min(rawLo, held.values[base]);
          rawHi = math.max(rawHi, held.values[base + 1]);
          final w = style.pixelEnvelope
              ? math.min(bucket + 1, at + bucketWidth / 2) -
                  math.max(bucket, at - bucketWidth / 2)
              : 1.0;
          final rms = held.values[base + 2];
          energy += rms * rms * w;
          weight += w;
        }
        if (weight <= 0) continue;
        rawLo *= gain;
        rawHi *= gain;
        final lo = _level(rawLo.clamp(-1.0, 1.0), curved);
        final hi = _level(rawHi.clamp(-1.0, 1.0), curved);
        final rms = _level(
            (math.sqrt(energy / weight) * gain).clamp(0.0, 1.0), curved);
        if (lo == 0 && hi == 0 && rms == 0) continue;
        // A column that reaches full scale once gained is drawn whole in
        // [full], the error colour its callers pass, core and all.
        final over = fullLines != null && (rawHi >= 1 || rawLo <= -1);
        final lines = over ? fullLines : bodyLines;
        var n = over ? fullAt : bodyAt;
        lines[n++] = x + 0.5;
        if (style.fromBottom) {
          final amp = math.max(hi.abs(), lo.abs());
          lines[n++] = floor;
          lines[n++] = x + 0.5;
          lines[n++] = floor - amp * reach;
        } else {
          lines[n++] = floor - hi * reach;
          lines[n++] = x + 0.5;
          lines[n++] = floor - lo * reach;
        }
        if (over) {
          fullAt = n;
          continue;
        }
        bodyAt = n;
        // The energy inside the envelope: what tells a sustained note from a
        // spike that happens to reach the same height. The stack says that
        // with its own brightness, so only the single wave draws it.
        if (coreLines != null && rms > 0) {
          coreLines[coreAt++] = x + 0.5;
          coreLines[coreAt++] = floor - rms * reach;
          coreLines[coreAt++] = x + 0.5;
          coreLines[coreAt++] =
              style.fromBottom ? floor : floor + rms * reach;
        }
      }
      if (bodyAt > 0) {
        canvas.drawRawPoints(ui.PointMode.lines,
            Float32List.view(bodyLines.buffer, 0, bodyAt), body);
      }
      if (coreLines != null && coreAt > 0) {
        canvas.drawRawPoints(ui.PointMode.lines,
            Float32List.view(coreLines.buffer, 0, coreAt), core);
      }
      if (fullLines != null && fullColour != null && fullAt > 0) {
        canvas.drawRawPoints(
            ui.PointMode.lines,
            Float32List.view(fullLines.buffer, 0, fullAt),
            Paint()
              ..color = fullColour
              ..strokeWidth = 1);
      }
    }
  }

  /// Past one sample per pixel: the samples joined by a line, each a dot
  /// once they are more than four pixels apart. Placed and gained as the
  /// summary is, two channels left over right.
  void _paintSamples(Canvas canvas, Size size, BridgeAudioSamples samples) {
    final n = samples.frames;
    final step = (samples.endSeconds - samples.startSeconds) / n;
    if (n == 0 || !(step > 0)) return;
    final rows = samples.channels == 2 ? 2 : 1;
    if (samples.values.length < n * rows) return;
    final x0 = math.max(0.0, left);
    final x1 = math.min(size.width, right);
    if (!(x1 > x0)) return;
    // The frames under the visible columns, and one either side so the line
    // runs off the edge rather than stopping short of it.
    final first = math.max(0,
        ((originSeconds + x0 * secondsPerPixel - samples.startSeconds) / step)
                .floor() -
            1);
    final last = math.min(n - 1,
        ((originSeconds + x1 * secondsPerPixel - samples.startSeconds) / step)
                .ceil() +
            1);
    if (last < first) return;
    final gain = gainDb == 0 ? 1.0 : math.pow(10, gainDb / 20).toDouble();
    final dotted = step / secondsPerPixel > 4;
    final row = size.height / rows;
    final tall = (height ?? size.height) / rows;
    final line = Paint()
      ..color = colours.rest
      ..strokeWidth = 1;
    final dot = Paint()
      ..color = colours.rest
      ..strokeWidth = 3
      ..strokeCap = StrokeCap.round;
    final fullColour = full;
    for (var c = 0; c < rows; c++) {
      final top = row * (c + 1) - tall;
      final baseline = style.fromBottom ? top + tall - inset : top + tall / 2;
      final reach =
          math.max(0.5, style.fromBottom ? tall - inset * 2 : tall / 2 - inset);
      final points = Float32List((last - first + 1) * 2);
      final over = <double>[];
      var k = 0;
      for (var i = first; i <= last; i++) {
        final raw = samples.values[c * n + i] * gain;
        final h = _level(raw.clamp(-1.0, 1.0), style.scale);
        final x =
            (samples.startSeconds + i * step - originSeconds) / secondsPerPixel;
        final y = style.fromBottom ? baseline - h.abs() * reach : baseline - h * reach;
        points[k++] = x;
        points[k++] = y;
        if (fullColour != null && raw.abs() >= 1) over.addAll([x, y]);
      }
      canvas.save();
      canvas.clipRect(Rect.fromLTRB(x0, top, x1, row * (c + 1)));
      canvas.drawRawPoints(ui.PointMode.polygon, points, line);
      if (dotted) canvas.drawRawPoints(ui.PointMode.points, points, dot);
      if (fullColour != null && over.isNotEmpty) {
        canvas.drawRawPoints(ui.PointMode.points, Float32List.fromList(over),
            Paint()
              ..color = fullColour
              ..strokeWidth = dotted ? 3 : 1
              ..strokeCap = StrokeCap.round);
      }
      canvas.restore();
    }
  }

  @override
  bool shouldRepaint(WaveformPainter old) =>
      !identical(old.peaks, peaks) ||
      old.originSeconds != originSeconds ||
      old.secondsPerPixel != secondsPerPixel ||
      old.left != left ||
      old.right != right ||
      old.colours != colours ||
      old.style != style ||
      old.inset != inset ||
      old.height != height ||
      old.gainDb != gainDb ||
      old.full != full;

  /// A background painter's default is to absorb hits across its whole rect,
  /// which would eat the keyframe marquee underneath. The lane is a picture,
  /// not a control.
  @override
  bool? hitTest(Offset position) => false;
}
