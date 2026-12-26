import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/place.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart' show BridgeSourceDrag;
import 'package:lumit_flutter/src/rust/api/project_item.dart';

import '../shell/model_settings_dialog.dart' show modelLightNames;
import '../state/layer_edits.dart' show reportEditFailure;

List<LayerReference> placeItems(
  LumitState app,
  LumitUiState ui,
  CompositionReference comp,
  List<ItemReference> items, {
  int? row,
  int? frame,
  (double, double)? position,
  bool endToEnd = false,
  bool audioOnly = false,
  List<BridgeSourceDrag>? sourceDrags,
}) {
  try {
    return comp.placeItems(
      items: items,
      placement: BridgeLayerPlacement(
        row: row,
        startFrame: frame ?? ui.playheadFrame.value,
        position: position,
        arrival: ui.streamsArrival,
        lightNames: modelLightNames(),
        endToEnd: endToEnd,
        audioOnly: audioOnly,
        sourceDrags: sourceDrags,
      ),
    );
  } on BridgeError catch (error) {
    reportEditFailure(app, error);
    return const [];
  }
}
