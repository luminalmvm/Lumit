import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart' show Color;
import 'package:uuid/uuid.dart';

import '../src/rust/api/layer.dart' show BridgeMask;
import '../theme/theme.dart' show documentColour;

final ValueNotifier<(UuidValue, int)?> maskColourInHand = ValueNotifier(null);

Color maskColour(BridgeMask mask, Color unset) {
  final held = maskColourInHand.value;
  final rgb = held != null && held.$1 == mask.id ? held.$2 : mask.colour;
  return rgb == null
      ? unset
      : documentColour(rgb >> 16 & 255, rgb >> 8 & 255, rgb & 255, 255);
}
