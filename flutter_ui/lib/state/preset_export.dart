
import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/export/opens.dart';

import 'export_plan.dart' show exportIsLone;

Future<void> readExportSettings() async {
  try {
    await exportSettingsRefresh();
  } catch (_) {
  }
}

BridgeExportSpec? presetFor(CompositionReference comp, String name) =>
    name.isEmpty ? null : exportPresetGet(name: name, comp: comp);

Future<void> rememberPreset(CompositionReference comp, BridgeExportSpec spec,
    {String? base, int resolution = 1}) async {
  if (exportIsLone(spec.codec)) return;
  try {
    await comp.exportRemember(
      opening: BridgeExportOpening(
          spec: spec, base: base ?? spec.preset, resolution: resolution),
      asDefault: false,
    );
  } catch (_) {
  }
}

/// The dialogue's fields as [stored], the preset called [preset], fills
/// them, over frames [start] to [end]. Its
/// own ticks are off, the Viewer's region is not in it, and its size is the
/// preset's, where nought is the composition's own.
BridgeExportSpec presetExportSpec({
  required String preset,
  required BridgeExportSpec stored,
  required int start,
  required int end,
}) {
  return BridgeExportSpec(
    preset: preset,
    codec: stored.codec,
    width: stored.width,
    height: stored.height,
    bitrateMbps: stored.bitrateMbps,
    peakMbps: stored.peakMbps,
    maxBytes: stored.maxBytes,
    bitrateAuto: stored.bitrateAuto,
    constantBitrate: stored.constantBitrate,
    fps: stored.fps,
    rangeStartFrame: start,
    rangeEndFrame: end,
    includeAudio: stored.includeAudio,
    audioBitRate: stored.audioBitRate,
    audioRate: stored.audioRate,
    audioDepth: stored.audioDepth,
    audioChannels: stored.audioChannels,
    depth: stored.depth,
    alphaChannel: stored.alphaChannel,
    straightAlpha: stored.straightAlpha,
    colourSpace: stored.colourSpace,
    resample: stored.resample,
    fill: stored.fill,
    cropTop: stored.cropTop,
    cropLeft: stored.cropLeft,
    cropBottom: stored.cropBottom,
    cropRight: stored.cropRight,
    useRegionOfInterest: false,
    region: Float64List(0),
    metadata: const [],
    qualityDivisor: stored.qualityDivisor,
    effects: stored.effects,
    honourSolo: stored.honourSolo,
    renderGuides: stored.renderGuides,
    captions: stored.captions,
    motionBlur: stored.motionBlur,
    retimeBlend: stored.retimeBlend,
    useProxies: stored.useProxies,
    makeANoise: false,
    openFolder: false,
    gifDither: stored.gifDither,
    gifPalettePerFrame: stored.gifPalettePerFrame,
    gifPlays: stored.gifPlays,
    loudness: stored.loudness,
  );
}
