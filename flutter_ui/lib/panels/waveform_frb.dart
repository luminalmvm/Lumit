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
// **Centred, they share one centre.** Every band is drawn about the same line
// of silence, bass at the back and treble in front, so the band that usually
// swings widest sits behind and the narrower ones land on top of it rather
// than under it.
//
// **From the bottom, each one a little higher.** Every band after the first is
// lifted a couple of pixels above the one behind it, treble at the back. Waves
// standing on one floor hide each other wherever they happen to agree; the
// offset keeps a sliver of each visible whatever the others are doing, the way
// a fanned hand of cards shows every card.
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

import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart'
    show BridgeLayerEntry;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/clip_peaks.dart';
import 'package:provider/provider.dart';

import '../state/settings.dart' show InterfaceSettings, WaveformScale;
import '../state/app_state.dart' show LumitState;
import '../theme/theme.dart';
import 'waveform_reveal.dart';

String waveSource(BuildContext context, BridgeLayerEntry entry,
    [BridgeClip? clip]) {
  final items =
      Provider.of<LumitState?>(context, listen: false)?.itemsRevision;
  final shown = clip == null
      ? entry.info.source
      : (clip.source, clip.sourceIn, clip.angle?.id, clip.retime);
  return '$items|${shown.hashCode}';
}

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

/// Keep the newest waiting viewport per lane. A running bridge call can finish
/// on its worker while intermediate wheel and scroll positions are replaced.
class WaveformReads {
  final _pending = <String, Future<void> Function()>{};
  final _running = <String>{};

  void request<T>(String lane, Future<T> Function() read, void Function(T) apply,
      {required VoidCallback onError}) {
    _pending[lane] = () async {
      late T result;
      try {
        result = await read();
      } catch (_) {
        onError();
        return;
      }
      apply(result);
    };
    _pump();
  }

  bool forget(String lane) => _pending.remove(lane) != null;

  void clear() => _pending.clear();

  void _pump() {
    while (_running.length < 2) {
      final lane = _pending.keys.where((id) => !_running.contains(id)).firstOrNull;
      if (lane == null) return;
      final read = _pending.remove(lane)!;
      _running.add(lane);
      unawaited(Future.sync(read).whenComplete(() {
        _running.remove(lane);
        _pump();
      }));
    }
  }
}

/// Poll a mix that's still preparing promptly, backing off for a silent bus.
Duration waveMixRetry(int attempt) =>
    Duration(milliseconds: 32 << (attempt - 1).clamp(0, 6));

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
double waveformAmplitude(double v, WaveformScale scale) {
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
  final bool combined;

  /// How the height follows the level. A mix sits well below full scale for
  /// most of its length, so a linear wave spends the box on room nothing
  /// reaches into; the square root and decibels lift the quiet end. The sign
  /// rides through, so a centred wave still swings both ways.
  final WaveformScale scale;

  factory WaveformStyle.fromSettings(InterfaceSettings settings,
          {bool? multiwave}) =>
      WaveformStyle(
        multiwave: multiwave ?? settings.multiwaveWaveforms,
        fromBottom: settings.waveformsFromBottom,
        combined: settings.combineWaveformChannels,
        scale: settings.waveformScale,
      );

  const WaveformStyle({
    this.multiwave = true,
    this.fromBottom = false,
    this.combined = false,
    this.scale = WaveformScale.linear,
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
      other.combined == combined &&
      other.scale == scale;

  @override
  int get hashCode => Object.hash(multiwave, fromBottom, combined, scale);

  int rows(int channels) => channels == 2 && !combined ? 2 : 1;
}

/// The waveform of one span of audio, drawn a pixel column at a time.
///
/// The peaks carry their own clock — source seconds for a layer, clip-local
/// seconds for a Sequence clip — and the painter is told how to get from a
/// canvas x to that clock: `time(x) = originSeconds + x * secondsPerPixel`.
/// Both callers are straight lines in x, which is what lets a bar be dragged
/// or a clip slid with the wave following it and nothing refetched.
typedef _WaveStroke = ({Float32List points, Paint paint, double anchor});

/// The cached vertical lines are ordered by x, including sparse peak and
/// overload bands. Only copy the handful of lines still unfolding.
void _drawGrowingStroke(Canvas canvas, _WaveStroke stroke, Wavefront front) {
  final points = stroke.points;
  if (front.head <= points.first) return;
  if (front.tail >= points[points.length - 4]) {
    canvas.drawRawPoints(ui.PointMode.lines, points, stroke.paint);
    return;
  }
  final count = points.length ~/ 4;
  int firstAt(double x) {
    var low = 0, high = count;
    while (low < high) {
      final mid = (low + high) ~/ 2;
      if (points[mid * 4] < x) {
        low = mid + 1;
      } else {
        high = mid;
      }
    }
    return low * 4;
  }

  final first = firstAt(front.tail);
  if (first > 0) {
    canvas.drawRawPoints(ui.PointMode.lines,
        Float32List.sublistView(points, 0, first), stroke.paint);
  }
  final end = firstAt(front.head);
  if (end <= first) return;
  final growing = points.sublist(first, end);
  final anchor = stroke.anchor;
  for (var i = 0; i < growing.length; i += 4) {
    final growth = front.growthAt(growing[i]);
    growing[i + 1] = anchor + (growing[i + 1] - anchor) * growth;
    growing[i + 3] = anchor + (growing[i + 3] - anchor) * growth;
  }
  canvas.drawRawPoints(ui.PointMode.lines, growing,
      front.ink(stroke.paint.color)..strokeWidth = stroke.paint.strokeWidth);
}

/// A playhead or hover repaint commonly carries the same peaks and geometry.
/// The cache belongs to the peaks, so replacing a window releases its drawing.
final _strokesOf = Expando<({Object key, List<_WaveStroke> strokes})>('waveform strokes');

class WaveformPainter extends CustomPainter {
  final BridgeAudioPeaks? peaks;
  /// Distance travelled by the leading edge, in logical pixels.
  final Animation<double>? reveal;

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

  final Color? centre;

  const WaveformPainter({
    required this.peaks,
    this.reveal,
    required this.originSeconds,
    required this.secondsPerPixel,
    required this.left,
    required this.right,
    required this.colours,
    this.style = const WaveformStyle(),
    this.inset = 1,
    this.height,
    this.gainDb = 0,
    this.full,this.centre,
  }) : super(repaint: reveal);

  /// The bands to draw, back to front: which slice of the answer each one is,
  /// and what colour it takes.
  ///
  /// Centred, bass first and treble last, so the widest swing sits behind.
  /// From the bottom, treble first, so the palest end of the ramp sits behind
  /// and each darker band lands in front of it, lifted a little. Fixed by band
  /// rather than worked out from the colours, so the picture is the same
  /// whatever a theme makes of them.
  List<({int band, Color colour})> get _bandOrder =>
      switch (peaks?.bands ?? 0) {
        3 when !style.fromBottom => [
            (band: 0, colour: colours.low),
            (band: 1, colour: colours.mid),
            (band: 2, colour: colours.high),
          ],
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
    if (centre case final rule? when !style.fromBottom) {
      final rows = style.rows(held.channels);
      for(var channel=0;channel<rows;channel++){
        final y=(((channel+1)*size.height-(height??size.height)/2)/rows).floorToDouble()+0.5;
        canvas.drawLine(Offset(math.max(0.0,left),y),Offset(math.min(size.width,right),y),Paint()..color=rule);
      }
    }
    final samples = _samplesOf[held];
    if (samples != null && waveWantsSamples(secondsPerPixel)) {
      _paintSamples(canvas, size, samples);
      return;
    }
    if (held.buckets == 0 || held.values.isEmpty) return;
    if (!(held.endSeconds > held.startSeconds)) return;
    // No zoom is no mapping from a column to a moment, so there is no wave to
    // draw — the spectral lane refuses the same reading.
    if (!(secondsPerPixel > 0)) return;
    // Nothing outside the fetched window is drawn, so nothing outside it is
    // walked either. The summary covers the visible stretch and half a view
    // each side; the bar it sits in can be dozens of screenfuls wide once the
    // zoom is in, and walking all of that to fill one screenful is most of the
    // work a close-in lane was doing.
    final clip = canvas.getLocalClipBounds();
    final from = math.max(
        math.max(math.max(0.0, left), clip.left), (held.startSeconds - originSeconds) / secondsPerPixel);
    final to = math.min(
        math.min(math.min(size.width, right), clip.right),
        (held.endSeconds - originSeconds) / secondsPerPixel);
    if (!(to > from)) return;

    final key = (from, to, originSeconds, secondsPerPixel, size.height, height,
        inset, gainDb, style, colours.rest, colours.low, colours.mid, colours.high, full);
    var drawing = _strokesOf[held];
    if (drawing == null || drawing.key != key) {
      final strokes = <_WaveStroke>[];
      final rows = style.rows(held.channels);
      if (held.channels < 1 || held.values.length < held.channels * held.bands * held.buckets * 3) return;
      for (var c = 0; c < rows; c++) {
        _buildStrokes(held, from, to, size.height, c, rows, strokes);
      }
      drawing = (key: key, strokes: strokes);
      _strokesOf[held] = drawing;
    }
    canvas.save();
    final area = Rect.fromLTRB(from, size.height - (height ?? size.height), to, size.height);
    canvas.clipRect(area);
    final distance = reveal?.value;
    if (distance != null && !(reveal?.isCompleted ?? true) &&
        distance < area.width + waveFeatherPixels) {
      final front = Wavefront(from + distance, waveFeatherPixels);
      for (final stroke in drawing.strokes) {
        _drawGrowingStroke(canvas, stroke, front);
      }
    } else {
      for (final stroke in drawing.strokes) {
        canvas.drawRawPoints(ui.PointMode.lines, stroke.points, stroke.paint);
      }
    }
    canvas.restore();
  }

  void _buildStrokes(BridgeAudioPeaks held, double from, double to,
      double laneHeight, int channel, int rows, List<_WaveStroke> strokes) {
    final bands = _bandOrder;
    // One lane, whichever this is: the stack is drawn *through* the wave, not
    // beside it.
    final stacked = bands.length > 1;
    // The band the wave is drawn in: as tall as [height] asks for, standing on
    // the bottom of the row and reaching up from there. Equal to the row
    // itself unless a lane has borrowed the empty row above it.
    final tall = (height ?? laneHeight) / rows;
    final top = (channel + 1) * laneHeight / rows - tall;
    // Centred about silence, or stood on the floor of the band. Standing on the
    // floor spends the whole height on one rectified half, so `reach` is twice
    // what a centred wave's is.
    final baseline = style.fromBottom ? top + tall - inset : top + tall / 2;
    // How far each band from the floor sits above the one behind it, and how
    // much room that costs the wave. Proportional to the band so a tall clip
    // fans wider than a 22 px lane, and capped at both ends: below a pixel the
    // offset is invisible, above a few it eats more amplitude than it earns.
    final step =
        stacked && style.fromBottom ? (tall * 0.08).clamp(1.0, 4.0) : 0.0;
    final fan = step * (bands.length - 1);
    final reach = math.max(
      0.5,
      (style.fromBottom ? tall - inset * 2 : tall / 2 - inset) - fan,
    );
    final buckets = held.buckets;
    final span = held.endSeconds - held.startSeconds;
    final curved = style.scale;
    final gain = gainDb == 0 ? 1.0 : math.pow(10, gainDb / 20).toDouble();
    // Every column of a band goes into one list and is drawn in one call.
    // A line at a time is a draw call per column per band, and a lane is a
    // couple of thousand columns wide: ten stacked lanes came to sixty
    // thousand calls a frame, which is what made the Audio workspace crawl.
    // The picture is the same one, said in a way the rasteriser can take in a
    // single bite.
    // A cached overview can cover millions of virtual pixels for the frame
    // between zooming and receiving detail. Draw each old bucket at most once
    // when it is this wide; no buffer scales with the virtual canvas width.
    final width = math.max(1.0, (to - from) / buckets);
    final columns = ((to - from) / width).ceil().clamp(1, buckets);
    final room = columns * 4;
    final fullColour = full;

    for (var drawn = 0; drawn < bands.length; drawn++) {
      final bodyLines = Float32List(room);
      final coreLines = stacked ? null : Float32List(room);
      final fullLines = fullColour == null ? null : Float32List(room);
      final band = bands[drawn].band;
      final colour = bands[drawn].colour;
      final floor = baseline - step * drawn;
      final anchor = style.fromBottom ? floor : top + tall * .86;
      // The single wave keeps its softened envelope and its solid energy core
      // — the shape people already read. A band in the stack is drawn solid
      // and coreless instead: three softened envelopes over one another blend
      // into a wash, where three solid ones let the brightest reach through.
      final body = Paint()
        ..color = stacked ? colour : colour.withValues(alpha: colour.a * 0.8)
        ..strokeWidth = width;
      final core = Paint()
        ..color = colour
        ..strokeWidth = width;
      var bodyAt = 0;
      var coreAt = 0;
      var fullAt = 0;

      final offset = (channel * held.bands + band) * buckets;
      for (var column = 0; column < columns; column++) {
        final x = from + column * width;
        final begin = (originSeconds + x * secondsPerPixel - held.startSeconds) * buckets / span;
        final end = (originSeconds + math.min(to, x + width) * secondsPerPixel - held.startSeconds) * buckets / span;
        final first = begin.floor().clamp(0, buckets - 1);
        final last = end.ceil().clamp(first + 1, buckets);
        var rawLo = double.infinity, rawHi = double.negativeInfinity;
        var squares = 0.0;
        final count = style.combined ? held.channels : 1;
        for (var c = 0; c < count; c++) {
          var base = 3 * (offset + c * held.bands * buckets + first);
          for (var i = first; i < last; i++, base += 3) {
            rawLo = math.min(rawLo, held.values[base]);
            rawHi = math.max(rawHi, held.values[base + 1]);
            final rms = held.values[base + 2];
            squares += rms * rms;
          }
        }
        squares /= count;
        rawLo *= gain;
        rawHi *= gain;
        final lo = waveformAmplitude(rawLo.clamp(-1.0, 1.0), curved);
        final hi = waveformAmplitude(rawHi.clamp(-1.0, 1.0), curved);
        final rms = waveformAmplitude((gain * math.sqrt(squares / (last - first))).clamp(0.0, 1.0), curved);
        if (lo == 0 && hi == 0 && rms == 0) continue;
        // A column that reaches full scale once gained is drawn whole in
        // [full], the error colour its callers pass, core and all.
        final over = fullLines != null && (rawHi >= 1 || rawLo <= -1);
        final lines = over ? fullLines : bodyLines;
        var n = over ? fullAt : bodyAt;
        lines[n++] = x + width / 2;
        if (style.fromBottom) {
          final amp = math.max(hi.abs(), lo.abs());
          lines[n++] = floor;
          lines[n++] = x + width / 2;
          lines[n++] = floor - amp * reach;
        } else {
          lines[n++] = floor - hi * reach;
          lines[n++] = x + width / 2;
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
          coreLines[coreAt++] = x + width / 2;
          coreLines[coreAt++] = floor - rms * reach;
          coreLines[coreAt++] = x + width / 2;
          coreLines[coreAt++] =
              style.fromBottom ? floor : floor + rms * reach;
        }
      }
      if (bodyAt > 0) {
        strokes.add((points: Float32List.sublistView(bodyLines, 0, bodyAt), paint: body, anchor: anchor));
      }
      if (coreLines != null && coreAt > 0) {
        strokes.add((points: Float32List.sublistView(coreLines, 0, coreAt), paint: core, anchor: anchor));
      }
      if (fullLines != null && fullColour != null && fullAt > 0) {
        strokes.add((points: Float32List.sublistView(fullLines, 0, fullAt),
            paint: Paint()..color = fullColour..strokeWidth = width, anchor: anchor));
      }
    }
  }

  /// Past one sample per pixel: the samples joined by a line, each a dot
  /// once they are more than four pixels apart. Placed and gained as the
  /// summary is, with both channels sharing a baseline when combined.
  void _paintSamples(Canvas canvas, Size size, BridgeAudioSamples samples) {
    final n = samples.frames;
    final step = (samples.endSeconds - samples.startSeconds) / n;
    if (n == 0 || !(step > 0)) return;
    final rows = style.rows(samples.channels);
    if (samples.channels < 1 || samples.values.length < n * samples.channels) return;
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
    for (var c = 0; c < samples.channels; c++) {
      final top = row * (c % rows + 1) - tall;
      final baseline = style.fromBottom ? top + tall - inset : top + tall / 2;
      final reach =
          math.max(0.5, style.fromBottom ? tall - inset * 2 : tall / 2 - inset);
      final points = Float32List((last - first + 1) * 2);
      final over = <double>[];
      var k = 0;
      for (var i = first; i <= last; i++) {
        final raw = samples.values[c * n + i] * gain;
        final h = waveformAmplitude(raw.clamp(-1.0, 1.0), style.scale);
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
      old.reveal != reveal ||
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
      old.full != full ||
      old.centre != centre;

  /// A background painter's default is to absorb hits across its whole rect,
  /// which would eat the keyframe marquee underneath. The lane is a picture,
  /// not a control.
  @override
  bool? hitTest(Offset position) => false;
}
