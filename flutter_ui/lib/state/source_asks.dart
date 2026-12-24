import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/composition.dart' show BridgeLayerEntry;
import '../src/rust/api/layer.dart' show BridgeLayerKind;
import '../src/rust/api/project_item.dart' show ItemReference;
import 'app_state.dart' show LumitState;

class SourceAsks {
  final Map<String, (int, ItemReference?, int)> _asked = {};

  bool due(BuildContext context, BridgeLayerEntry entry,
      {bool? settled}) {
    final id = entry.layer.internallayerId.toString();
    final app = Provider.of<LumitState?>(context, listen: false);
    final nested = settled != null &&
        (entry.info.kind == BridgeLayerKind.precomp ||
            entry.info.kind == BridgeLayerKind.sequence);
    final now = (
      app?.itemsRevision ?? 0,
      entry.info.source,
      nested
          ? app?.changesOutside(entry.layer.internalcompId.toString()) ?? 0
          : 0
    );
    final was = _asked[id];
    if (was == now || (settled == true && was?.$2 == now.$2)) return false;
    _asked[id] = now;
    return true;
  }
}
