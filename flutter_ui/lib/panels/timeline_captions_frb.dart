import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/state/caption_tracks.dart';

import 'timeline_extras_frb.dart';

class CaptionMarksPainter extends CustomPainter {
  final CaptionTrack track;
  final TimelineAxis axis;

  /// The bar's own left edge, in the pixels [axis] speaks.
  final double left;
  final Color ink;

  const CaptionMarksPainter({
    required this.track,
    required this.axis,
    required this.left,
    required this.ink,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final gap = Paint()..color = ink.withValues(alpha: 0.45);
    final seam = Paint()..color = ink.withValues(alpha: 0.55);
    var x = 0.0;
    var before = double.negativeInfinity;
    for (var i = 0; i < track.length; i++) {
      final start = axis.xOf(track.starts[i]) - left;
      final end = axis.xOf(track.ends[i]) - left;
      if (end < 0) {
        x = math.max(x, end);
        continue;
      }
      if (start > size.width) break;
      if (start > x + 0.5) {
        canvas.drawRect(Rect.fromLTRB(x, 0, start, size.height), gap);
      } else if (start - before >= captionSeamRoom) {
        canvas.drawRect(Rect.fromLTWH(start, 0, 1, size.height), seam);
      }
      before = start;
      x = math.max(x, end);
    }
    if (x < size.width) {
      canvas.drawRect(Rect.fromLTRB(x, 0, size.width, size.height), gap);
    }
  }

  @override
  bool shouldRepaint(CaptionMarksPainter old) =>
      old.track != track ||
      old.left != left ||
      old.ink != ink ||
      old.axis.perFrame != axis.perFrame;

  @override
  bool? hitTest(Offset position) => false;
}

const double captionSeamRoom = 6;
