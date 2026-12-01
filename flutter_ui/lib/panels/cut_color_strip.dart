import 'dart:collection';
import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui';
import '../src/rust/api/layer.dart';
import 'graph_maths.dart' show rationalSeconds, evaluateScalar;

String cutColorSource(BridgeClip clip) => '${clip.source}/${clip.angle?.id}';
int cutColorTime(BridgeClip clip, double along) {
  final a = rationalSeconds(clip.sourceIn), b = rationalSeconds(clip.sourceOut);
  final t = clip.retimed
      ? evaluateScalar(clip.retime, along).clamp(math.min(a, b), math.max(a, b))
      : a + along;
  return (math.max(0.0, t) * 48000).round();
}

int cutColorStep(double perFrame) {
  var frames = 1;
  while (frames * perFrame < 18 && frames < 1 << 24) {
    frames *= 2;
  }
  return frames;
}

/// The most populated RGB bin determines the hue. Averaging its members
/// retains subtle changes without mixing opposite scene colors into grey.
Color dominantFrameColor(Uint8List rgba) {
  final bins = Uint16List(512);
  var winner = 0;
  int bin(int i) =>
      (rgba[i] >> 5) << 6 | (rgba[i + 1] >> 5) << 3 | rgba[i + 2] >> 5;
  for (var i = 0; i + 3 < rgba.length; i += 4) {
    if (rgba[i + 3] < 128) continue;
    final b = bin(i);
    bins[b]++;
    if (bins[b] > bins[winner]) winner = b;
  }
  if (bins[winner] == 0) return const Color(0x00000000);
  var r = 0, g = 0, b = 0;
  for (var i = 0; i + 3 < rgba.length; i += 4) {
    if (rgba[i + 3] < 128 || bin(i) != winner) continue;
    r += rgba[i];
    g += rgba[i + 1];
    b += rgba[i + 2];
  }
  final count = bins[winner];
  return Color.fromARGB(
      255, (r / count).round(), (g / count).round(), (b / count).round());
}

class CutColorStrips {
  static final _sessions = Expando<CutColorStrips>();
  static CutColorStrips of(Object session) =>
      _sessions[session] ??= CutColorStrips();
  final _sources = <String, SplayTreeMap<int, Color>>{};
  final _paths = <String, String>{};
  String? pathOf(String source) => _paths[source];
  void bind(String id, String path) {
    if (_paths[id] != path) {
      _paths[id] = path;
      _sources.remove(id);
    }
  }

  bool contains(String source, int stamp) =>
      _sources[source]?.containsKey(stamp) ?? false;
  void put(String source, int stamp, Color color) {
    final data = _sources.remove(source) ?? SplayTreeMap<int, Color>();
    _sources[source] = data;
    data[stamp] = color;
    if (_sources.length > 192) _sources.remove(_sources.keys.first);
  }

  bool paint(
      Canvas canvas, BridgeClip clip, Rect box, Rect view, double pxPerSecond,
      {double slip = 0}) {
    final data = _sources[cutColorSource(clip)];
    if (data == null || data.isEmpty || pxPerSecond <= 0) return false;
    Color at(double x) {
      final t = cutColorTime(clip, (x - box.left) / pxPerSecond + slip);
      if (data[t] case final value?) return value;
      final a = data.lastKeyBefore(t), b = data.firstKeyAfter(t);
      if (a == null) return data[b]!;
      if (b == null) return data[a]!;
      return Color.lerp(data[a], data[b], (t - a) / (b - a))!;
    }

    final count = (view.width / 6).ceil().clamp(1, 4096);
    final colors = [
      for (var i = 0; i <= count; i++) at(view.left + view.width * i / count)
    ];
    canvas.drawRect(
        view,
        Paint()
          ..shader = Gradient.linear(view.centerLeft, view.centerRight, colors,
              [for (var i = 0; i <= count; i++) i / count]));
    return true;
  }
}
