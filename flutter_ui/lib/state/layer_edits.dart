import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/layer_edit.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../l10n/strings.dart';
import 'app_state.dart';

List<LayerReference>? editLayers(LumitState app, CompositionReference comp,
    Iterable<LayerReference> targets, BridgeLayerEdit action, int? revision) {
  try {
    final ids = targets.map((t) => t.internallayerId).toList();
    return comp.editLayers(layers: ids, action: action, revision: revision);
  } on BridgeError catch (error) {
    reportEditFailure(app, error);
    return null;
  }
}

void reportEditFailure(LumitState app, BridgeError error) {
  app.postNotice(switch (error.editFailure()) {
    BridgeEditFailure.locked => l10n.cutRefusedLocked,
    BridgeEditFailure.stale => l10n.cutRefusedStale,
    BridgeEditFailure.route => l10n.audioRouteRefused,
    BridgeEditFailure.invalid => l10n.layerEditRefused,
    BridgeEditFailure.nestingLoop => l10n.cutRefusedNestingLoop,
    BridgeEditFailure.source => l10n.replaceSourceRefused,
  });
}
