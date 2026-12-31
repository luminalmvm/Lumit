import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/shell/export_dialog_frb.dart';
import 'package:lumit_flutter/shell/export_queue_frb.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/remote.dart';
import 'package:lumit_flutter/widgets/controls.dart';

Future<void> showExportDialogFrb({
  required BuildContext context,
  required CompositionReference comp,
  Future<String?> Function()? picker,
  List<double>? region,
  int? queued,
}) {
  final ui = context.read<LumitUiState?>();
  final project = context.read<LumitState?>()?.project;
  return showLumitModal<void>(
    context: context,
    id: 'export',
    builder: (close) => ExportSettingsBody(
      comp: comp,
      project: project,
      colour: ui?.colourSummary ?? noColourConfig,
      picker: picker,
      region: region,
      queued: queued,
      cut: false,
      selection: null,
      onClose: () => close(null),
    ),
  );
}

Future<void> showExportQueueFrb({
  required BuildContext context,
  List<BridgeExportQueueItem> Function()? list,
  void Function({required int id, required int index})? move,
  List<BridgeRemoteJob> Function()? jobs,
  List<BridgeComputer> Function()? computers,
}) =>
    showLumitModal<void>(
      context: context,
      id: 'export-queue',
      builder: (close) => ExportQueueBody(
        list: list,
        move: move,
        jobs: jobs,
        computers: computers,
        onClose: () => close(null),
      ),
    );

BridgeExportSpec plainSpec({
  String codec = 'h264',
  int start = 0,
  int end = -1,
  double fps = 0,
  int audioRate = 48000,
  int audioDepth = 16,
  int audioChannels = 2,
  BridgeCaptionsOut captions = BridgeCaptionsOut.burn,
}) =>
    BridgeExportSpec(
      preset: '',
      captions: captions,
      codec: codec,
      width: 0,
      height: 0,
      bitrateMbps: 0,
      peakMbps: 0,
      bitrateAuto: true,
      constantBitrate: false,
      fps: fps,
      rangeStartFrame: end > 0 ? start : -1,
      rangeEndFrame: end,
      includeAudio: true,
      audioBitRate: 320000,
      audioRate: audioRate,
      audioDepth: audioDepth,
      audioChannels: audioChannels,
      depth: 8,
      alphaChannel: false,
      straightAlpha: false,
      colourSpace: '',
      cropTop: 0,
      cropLeft: 0,
      cropBottom: 0,
      cropRight: 0,
      useRegionOfInterest: false,
      region: Float64List.fromList(const []),
      metadata: const [],
      qualityDivisor: 1,
      effects: true,
      honourSolo: true,
      makeANoise: false,
      openFolder: false,
    );
