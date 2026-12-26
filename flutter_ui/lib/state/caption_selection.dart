import 'package:flutter/foundation.dart';
import 'package:uuid/uuid.dart' show UuidValue;

/// The captions picked out on a caption layer. The Captions panel and the
/// Timeline's captions row share this one choice, so picking in either shows
/// in both.
///
/// Captions are named by their place in the layer's own list, as the bridge
/// names them.
class CaptionSelection extends ChangeNotifier {
  UuidValue? layer;
  UuidValue? timelineLayer;

  Set<int> cues = const {};

  void choose(UuidValue? layer, Set<int> cues) {
    if (this.layer == layer && setEquals(this.cues, cues)) return;
    if (layer != timelineLayer || cues.isEmpty) timelineLayer = null;
    this.layer = layer;
    this.cues = Set.unmodifiable(cues);
    notifyListeners();
  }
}
