
import 'package:uuid/uuid.dart' show UuidValue;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../state/dock.dart';
import '../state/group_clock.dart';

/// What each text layer turned out to be, by id. A layer is made a caption
/// layer when it is made and never stops being one, so the answer is asked
/// for once per layer rather than on every edit.
final Map<UuidValue, bool> _known = {};

/// Whether [entry] is a caption layer. Asks the engine the first time a text
/// layer is seen, so call it from a listener or a gesture, never a build.
bool isCaptionLayer(BridgeLayerEntry entry) {
  if (entry.info.kind != BridgeLayerKind.text) return false;
  final id = entry.layer.internallayerId;
  final known = _known[id];
  if (known != null) return known;
  try {
    return _known[id] = entry.layer.captions() != null;
  } catch (_) {
    return false;
  }
}

void noteCaptionLayer(LayerReference layer) =>
    _known[layer.internallayerId] = true;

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
  final (start, end) = (cue.start, cue.end);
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
  BridgeCaptions? captions;
  try {
    captions = entry?.layer.captions();
  } catch (_) {}
  if (entry == null || captions == null) return false;
  final clock = clockOf(entry.layer);
  final fps = ui.model.fpsExact;
  final now = ui.playheadFrame.value;
  int? best;
  for (final cue in captions.cues) {
    for (final (:from, :to, backwards: _) in captionSpans(cue, fps, clock)) {
      if (clock != null && from >= to) continue;
      if (forward ? from <= now : from >= now) continue;
      if (best == null || (forward ? from < best : from > best)) best = from;
    }
  }
  if (best == null) return false;
  ui.scrubTo(best);
  return true;
}
