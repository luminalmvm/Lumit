import 'package:lumit_flutter/src/rust/api/layer.dart';

class TimelineClipWindow {
  static final _known = Expando<TimelineClipWindow>();

  factory TimelineClipWindow.of(List<BridgeClip> source) =>
      _known[source] ??= _read(source);

  static TimelineClipWindow _read(List<BridgeClip> clips) {
    for (var i = 1; i < clips.length; i++) {
      if (clips[i - 1].startFrame > clips[i].startFrame) {
        clips = [...clips]
          ..sort((a, b) => a.startFrame.compareTo(b.startFrame));
        break;
      }
    }
    return TimelineClipWindow._(clips);
  }

  final List<BridgeClip> clips;
  final List<int> _reach;
  late final bool hasOverlaps = _overlaps();
  TimelineClipWindow._(this.clips)
      : _reach = List<int>.filled(clips.length, 0) {
    var far = 0;
    for (var i = 0; i < clips.length; i++) {
      final end = clips[i].endFrame.toInt();
      if (i == 0 || end > far) far = end;
      _reach[i] = far;
    }
  }

  bool _overlaps() {
    for (var i = 1; i < clips.length; i++) {
      if (clips[i].startFrame < _reach[i - 1]) return true;
    }
    return false;
  }

  (int, int) window(int from, int to) {
    if (clips.isEmpty) return (0, 0);
    var lo = 0;
    var hi = clips.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (_reach[mid] < from) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    final first = lo;
    lo = first;
    hi = clips.length;
    while (lo < hi) {
      final mid = (lo + hi) >> 1;
      if (clips[mid].startFrame.toInt() <= to) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    return first < lo ? (first, lo) : (0, 0);
  }
}
