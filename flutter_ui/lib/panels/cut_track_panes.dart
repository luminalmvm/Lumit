import 'dart:math';

/// A vertical window into the Cut page's shared track coordinates.
/// The picture stack grows upwards from the divider, sound downwards.
class CutTrackPane {
  final int first, end;
  final double top, viewport, origin, extent;
  final bool fromBottom, audio;
  final double before, after;

  const CutTrackPane(
      this.first, this.end, this.top, this.viewport, this.origin, this.extent,
      {this.fromBottom = false, this.audio = false, this.before = 0, this.after = 0});

  CutTrackPane withSpace(double before, double after) => CutTrackPane(
      first, end, top, viewport, origin, extent, fromBottom: fromBottom,
      audio: audio, before: before, after: after);

  double get leading => fromBottom ? max(before, viewport - extent - after) : before;
  double get height => max(viewport, leading + extent + after);
  double get scrollExtent => height - viewport;
  double pixelsForTop(double top) => fromBottom
      ? scrollExtent - (top + shift)
      : top + shift;
  double get shift => leading - origin;
  double contentTop(double pixels) =>
      (fromBottom ? scrollExtent - pixels : pixels) - shift;
}

List<CutTrackPane> cutTrackPanes(
    List<double> tops, int split, double height, double fraction) {
  final end = tops.length - 1;
  if (split <= 0 || split >= end) {
    return [CutTrackPane(0, end, 0, height, 0, tops.last)];
  }
  final handle = min(8.0, height / 3);
  final free = height - handle;
  final margin = min(24.0, free / 2);
  final video = (free * fraction).clamp(margin, free - margin);
  final boundary = tops[split];
  return [
    CutTrackPane(0, split, 0, video, 0, boundary, fromBottom: true),
    CutTrackPane(split, end, video + handle, free - video, boundary,
        tops.last - boundary,
        audio: true),
  ];
}
