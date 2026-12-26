// A horizontal scroll that holds one frame still while the thing it scrolls
// grows underneath it (docs/07-UI-SPEC.md §4.6).
//
// The offset is corrected in `applyContentDimensions` and not by jumping the
// scroll controller when the zoom changes. A jump lands on an offset that is
// only valid for the *new* width, which has not been laid out yet, so Flutter
// starts springing it back and the scrollbar's thumb twitches.
// `applyContentDimensions` is the one moment where the width and the offset can
// be made to agree, and it is *documented* to return false when it has moved the
// offset, so that layout runs again with the corrected value.

import 'package:flutter/widgets.dart';

/// What a zoom is holding still: a frame, and where on screen it should stay.
///
/// [frames] is how many frames the whole scrollable content spans, which is what
/// turns the two into pixels once the content's width is known.
class ZoomAnchor {
  const ZoomAnchor({
    required this.frame,
    required this.viewportX,
    required this.frames,
    this.pad = 0,
  });

  final double frame;

  /// Where on screen — measured from the viewport's left edge — that frame
  /// should stay.
  final double viewportX;

  final int frames;

  /// The pixels of padding at each end of the content that the frames do
  /// *not* occupy (`TimelineAxis.pad`). Passed in rather than assumed, so this
  /// arithmetic stays a pure function of what it is told; without it every
  /// anchor drifts by up to a padding's width, worst at the two ends.
  final double pad;
}

/// A [ScrollController] that can be asked to hold a frame still through the
/// next layout.
///
/// The anchor is **one-shot**: it is spent by the layout that follows, so an
/// ordinary scroll is never pulled back to where a zoom once was.
class ZoomAnchoredScrollController extends ScrollController {
  ZoomAnchor? _anchor;
  double? _pendingPixels;
  double? get pendingPixels => _pendingPixels;
  void holdPixels(double pixels) => _pendingPixels = pixels;

  void hold(ZoomAnchor anchor) => _anchor = anchor;

  ZoomAnchor? get anchor => _anchor;

  void release() => _anchor = null;

  @override
  ScrollPosition createScrollPosition(
    ScrollPhysics physics,
    ScrollContext context,
    ScrollPosition? oldPosition,
  ) =>
      _ZoomAnchoredScrollPosition(
        physics: physics,
        context: context,
        oldPosition: oldPosition,
        owner: this,
      );
}

/// Where the offset has to be for [anchor]'s frame to land on its point, given
/// the content the viewport has just been told about. Clamped, because the ends
/// of the content are the ends.
double zoomAnchorOffset(
  ZoomAnchor anchor, {
  required double viewportDimension,
  required double minScrollExtent,
  required double maxScrollExtent,
}) {
  if (anchor.frames <= 0) return minScrollExtent;
  final content = viewportDimension + maxScrollExtent;
  final span = content - anchor.pad * 2;
  final perFrame = (span < 0 ? 0 : span) / anchor.frames;
  return (anchor.pad + anchor.frame * perFrame - anchor.viewportX)
      .clamp(minScrollExtent, maxScrollExtent)
      .toDouble();
}

class _ZoomAnchoredScrollPosition extends ScrollPositionWithSingleContext {
  _ZoomAnchoredScrollPosition({
    required super.physics,
    required super.context,
    super.oldPosition,
    required this.owner,
  });

  final ZoomAnchoredScrollController owner;

  @override
  bool applyContentDimensions(double minScrollExtent, double maxScrollExtent) {
    final settled =
        super.applyContentDimensions(minScrollExtent, maxScrollExtent);
    if (owner._pendingPixels case final offset?) {
      owner._pendingPixels = null;
      final want = offset.clamp(minScrollExtent, maxScrollExtent);
      if ((want - pixels).abs() < 0.01) return settled;
      correctPixels(want);
      return false;
    }
    final anchor = owner.anchor;
    if (anchor == null || anchor.frames <= 0 || !hasViewportDimension) {
      return settled;
    }
    // Spent whether or not it moves anything: an anchor left armed would be
    // applied by the next unrelated layout — a window resize, say — and pull
    // the view back to a zoom the reader has since scrolled away from.
    owner.release();
    final want = zoomAnchorOffset(
      anchor,
      viewportDimension: viewportDimension,
      minScrollExtent: minScrollExtent,
      maxScrollExtent: maxScrollExtent,
    );
    // A hair's difference is not worth another layout pass.
    if ((want - pixels).abs() < 0.01) return settled;
    correctPixels(want);
    // False, so the viewport lays out again with the offset it now has. The
    // anchor is spent, so that pass falls through to `super` and settles.
    return false;
  }
}
