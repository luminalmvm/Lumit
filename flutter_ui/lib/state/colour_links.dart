import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../src/rust/api/layer.dart';
import 'ui_state.dart' show LumitUiState;

bool colourLinked(
        BuildContext context, LayerReference layer, UuidValue owner, String slot) =>
    context
        .read<LumitUiState>()
        .model
        .byId(layer.internallayerId)
        ?.info
        .linkedColours
        .any((spot) => spot.owner == owner && spot.slot == slot) ??
    false;
