// The Cut timeline's bus tracks: a Bus layer stands below the line after the
// sound tracks, takes no clips, and draws the mix it carries.

import 'dart:ui' show Offset;

import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart';
import 'cut_timeline_tracks.dart';

bool cutIsBusLayer(List<CutTrack> tracks, LayerReference layer) => tracks.any(
    (t) => t.bus && t.entry.layer.internallayerId == layer.internallayerId);

void cutRefuseOnBus(LumitState app) => app.postNotice(l10n.cutRefusedWrongLayer);

bool cutOverBus(List<CutTrack> tracks, List<double> tops, Offset? at) {
  final index = at == null ? null : cutTrackAt(tracks, at.dy, tops);
  return index != null && tracks[index].bus;
}
