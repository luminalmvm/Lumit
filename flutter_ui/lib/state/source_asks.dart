import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/composition.dart' show BridgeLayerEntry;
import '../src/rust/api/project_item.dart' show ItemReference;
import 'app_state.dart' show LumitState;

class SourceAsks {
  final Map<String, (int, ItemReference?)> _asked = {};

  bool due(BuildContext context, BridgeLayerEntry entry,
      {bool settled = false}) {
    final id = entry.layer.internallayerId.toString();
    final now = (
      Provider.of<LumitState?>(context, listen: false)?.itemsRevision ?? 0,
      entry.info.source
    );
    final was = _asked[id];
    if (was == now || (settled && was?.$2 == now.$2)) return false;
    _asked[id] = now;
    return true;
  }
}
