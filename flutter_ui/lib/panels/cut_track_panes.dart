import 'dart:math';

class CutTrackPane {
  final int first, end;
  final double top, viewport, origin, extent;
  final bool fromBottom, audio;
  final double leadingPad;

  const CutTrackPane(
      this.first, this.end, this.top, this.viewport, this.origin, this.extent,
      {this.fromBottom = false, this.audio = false, this.leadingPad = 0});

  double get leading => fromBottom ? max(leadingPad, viewport - extent) : leadingPad;
  double get height => max(viewport, extent + leading);
  double get scrollExtent => height - viewport;
  double pixelsForTop(double top) => fromBottom
      ? scrollExtent - (top + shift)
      : top + shift;
  double get shift => leading - origin;
  double contentTop(double pixels) =>
      (fromBottom ? scrollExtent - pixels : pixels) - shift;
}

List<CutTrackPane> cutTrackPanes(
    List<double> tops, int split, double height, double? fraction,
    {double pictureLeading = 0, double forwardLeading = 0, ({double video, double audio})? trackHeights}) {
  final end = tops.length - 1;
  if (split <= 0 || split >= end) {
    final videoOnly = end > 0 && split == end;
    return [
      CutTrackPane(0, end, 0, height, 0, tops.last,
          fromBottom: videoOnly, leadingPad: videoOnly ? pictureLeading : forwardLeading),
    ];
  }
  final handle = min(8.0, height / 3);
  final free = height - handle;
  final margin = min(24.0, free / 2);
  final boundary = tops[split];
  final videoEnd = trackHeights?.video ?? boundary;
  final audioStart = free - (trackHeights?.audio ?? tops.last - boundary);
  final target = fraction == null
      ? (free * .55).clamp(min(videoEnd, audioStart), max(videoEnd, audioStart))
      : free * fraction;
  final video = target.clamp(margin, free - margin).toDouble();
  return [
    CutTrackPane(0, split, 0, video, 0, boundary,
        fromBottom: true, leadingPad: pictureLeading),
    CutTrackPane(split, end, video + handle, free - video, boundary,
        tops.last - boundary,
        audio: true, leadingPad: forwardLeading),
  ];
}
