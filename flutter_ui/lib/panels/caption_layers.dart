
import 'package:lumit_flutter/src/rust/api/captions.dart' show BridgeCue;
import 'package:uuid/uuid.dart' show UuidValue;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

import '../state/dock.dart';
import '../state/group_clock.dart';

bool isCaptionLayer(BridgeLayerEntry? entry) =>
    entry != null && entry.info.captionRow && entry.info.textSource != null;

List<BridgeLayerEntry> captionLayersIn(LumitUiState ui) => [
      for (final entry in ui.model.layers)
        if (isCaptionLayer(entry)) entry,
    ];

/// The caption layer the Captions panel shows: the selected layer when it is
/// one, then [picked] when it is still there, then the top one.
BridgeLayerEntry? shownCaptionLayer(
    LumitUiState ui, List<BridgeLayerEntry> layers,
    {UuidValue? picked}) {
  if (layers.isEmpty) return null;
  final selected = ui.selectedLayer.value?.internallayerId;
  for (final id in [selected, picked]) {
    if (id == null) continue;
    for (final entry in layers) {
      if (entry.layer.internallayerId == id) return entry;
    }
  }
  return layers.first;
}

/// The first frame that shows a caption starting at comp time [t].
/// Worked out here because a two-hour layer has thousands of captions and a
/// question to the engine for each would stall the panel.
int captionFrame(BridgeRational t, (int, int) fps) {
  final b = t.den * fps.$2;
  if (b <= 0) return 0;
  return (t.num * fps.$1 / b - 1e-3).ceil();
}

typedef CaptionSpan = ({int from, int to, bool backwards});

List<CaptionSpan> captionSpans(
    BridgeCue cue, (int, int) fps, GroupClock? clock) {
  return captionRangeSpans(cue.start, cue.end, fps, clock);
}

List<CaptionSpan> captionRangeSpans(BridgeRational? start, BridgeRational? end,
    (int, int) fps, GroupClock? clock) {
  if (start == null || end == null) return const [];
  if (clock == null) {
    return [
      (
        from: captionFrame(start, fps),
        to: captionFrame(end, fps),
        backwards: false
      ),
    ];
  }
  double own(BridgeRational t) => t.num / t.den * fps.$1 / fps.$2;
  int first(double frame) => (frame - 1e-3).ceil();
  int past(double frame) => (frame + 1e-3).floor() + 1;
  return [
    for (final s in clock.spansOrEdge(own(start), own(end)))
      (
        from: s.backwards && s.atOut ? past(s.from) : first(s.from),
        to: s.backwards && s.atIn ? past(s.to) : first(s.to),
        backwards: s.backwards
      ),
  ];
}

void frontCaptionsPanel(LumitUiState ui) {
  setPanelVisible(ui.split, Panel.captions, true);
  activatePanelTab(ui.split, Panel.captions);
  ui.activePane.value = Panel.captions.pane();
  ui.panelsChanged();
}

bool stepToCaption(LumitUiState ui, {required bool forward}) {
  final comp = ui.selectedComp;
  if (comp == null) return false;
  final entry = shownCaptionLayer(ui, captionLayersIn(ui),
      picked: ui.captionSelection.layer);
  if (entry == null) return false;
  final tracks = ui.captionTracks;
  final id = entry.layer.internallayerId.toString();
  if (!tracks.has(id)) tracks.reread(entry.layer);
  final track = tracks.track(id);
  if (track == null) return false;
  final now = ui.playheadFrame.value;
  final clock = clockOf(entry.layer);
  if (clock != null) {
    int? best;
    for (final cue in track.cues) {
      for (final (:from, :to, backwards: _)
          in captionSpans(cue, ui.model.fpsExact, clock)) {
        if (from >= to || (forward ? from <= now : from >= now)) continue;
        if (best == null || (forward ? from < best : from > best)) best = from;
      }
    }
    if (best == null) return false;
    ui.scrubTo(best);
    return true;
  }
  final at = forward ? track.before(now + 1.0) : track.before(now.toDouble()) - 1;
  if (at < 0 || at >= track.length) return false;
  ui.scrubTo(track.starts[at].toInt());
  return true;
}
