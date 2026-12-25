/// The span playback loops round for a run started at `playhead`, or null when
/// this run does not loop and plays out to the composition's end instead.
///
/// `workStart`/`workEnd` are the stored work area in frames, both null when the
/// comp has never been narrowed — which reads as the whole comp, `lastFrame`
/// being its final frame.
({int start, int end})? playbackLoop({
  required int? workStart,
  required int? workEnd,
  required int playhead,
  required int lastFrame,
}) {
  final start = workStart ?? 0;
  // The out point names the frame after the last one the work area holds, so
  // the loop turns on the frame before it, where the export stops too. A work
  // area out at the comp's end turns on the last frame: the playhead never
  // reaches a frame the comp does not have.
  final end = workEnd == null || workEnd > lastFrame ? lastFrame : workEnd - 1;
  // A span with no room in it is not a loop — it would restart on every frame.
  if (end <= start) return null;
  // Parked past the end: preview from there, do not snap back inside.
  if (playhead > end) return null;
  return (start: start, end: end);
}

/// Where the playhead stands `sinceAnchorMicros` after the engine last showed
/// `anchorFrame`, for an adaptive run at `fps`, never past `end`.
///
/// Adaptive playback keeps time by skipping frames, so a playhead moved only
/// by the pictures jumped in steps of however many frames each render cost.
/// Counting on from the last picture at the comp's rate is what fills the
/// gaps, and every picture that arrives re-anchors the count so it never drifts.
///
/// A `reverse` leg counts down instead, and `end` is then the frame the leg
/// runs down to.
int clockFrame({
  required int anchorFrame,
  required int sinceAnchorMicros,
  required double fps,
  required int end,
  bool reverse = false,
}) {
  final ahead = (sinceAnchorMicros * fps / 1e6).floor();
  if (reverse) {
    return (anchorFrame - ahead)
        .clamp(end > anchorFrame ? anchorFrame : end, anchorFrame);
  }
  return (anchorFrame + ahead)
      .clamp(anchorFrame, end < anchorFrame ? anchorFrame : end);
}
