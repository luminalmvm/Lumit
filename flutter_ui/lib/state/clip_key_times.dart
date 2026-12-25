import '../src/rust/api/layer.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api.dart' show BridgeError;

extension ClipKeyTimes on BridgeClip {
  static final _frames = Expando<({double fps, List<double> frames})>();
  static final _visits = Expando<List<BridgeRational>>();

  bool get hasStripKeys => keyTimes != null || retimed || _visits[this] != null;

  Iterable<double> programmeKeys(double fps, {bool sound = false}) sync* {
    final origin = sound ? startFrame.toDouble() : startExact;
    for (final local in stripFrames(fps)) {
      if (local > endFrame - startFrame) break;
      if (local >= 0) yield origin + local;
    }
  }

  List<double> stripFrames(double fps) {
    if (!hasStripKeys) return const [];
    final cached = _frames[this];
    if (cached != null && cached.fps == fps) return cached.frames;
    final times = <double>{};
    void add(BridgeRational time) {
      if (time.den > 0) times.add(time.num / time.den * fps);
    }

    keyTimes?.forEach(add);
    _visits[this]?.forEach(add);
    if (retimed) {
      final keys = switch (retime) {
        BridgeScalar_Keyframed(:final field0) => field0,
        BridgeScalar_Expression(:final field2) => field2,
        _ => null,
      };
      for (final k in keys ?? const <BridgeKeyframe>[]) {
        add(k.time);
      }
    }
    final result = times.toList()..sort();
    _frames[this] = (fps: fps, frames: result);
    return result;
  }

  Future<bool> resolveStripKeys(bool Function() live) async {
    final map = sourceMap;
    final pending = map?.pendingKeys;
    if (map == null || pending == null || !live()) return false;
    try {
      final scan = map.clock.searchKeys(times: pending);
      final times = <BridgeRational>[];
      try {
        while (live()) {
          final (visits, done, total) = await scan.readPage();
          if (!live()) return false;
          for (final v in visits) {
            times.add(v.first);
            if (!v.endExclusive && v.last != v.first) times.add(v.last);
          }
          if (done == total) {
            if (times.isEmpty) return false;
            _visits[this] = times;
            _frames[this] = null;
            return true;
          }
        }
      } finally {
        scan.dispose();
      }
    } on BridgeError {
      return false;
    }
    return false;
  }
}
