// The Cut timeline's bus tracks: a Bus layer stands below the line after the
// sound tracks, takes no clips, and draws the mix it carries.

import 'dart:ui' show Offset;

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/app_state.dart';
import 'cut_timeline_tracks.dart';

Future<BridgeAudioPeaks> busMixPeaks(CompositionReference comp, UuidValue bus,
        {required double startSeconds,
        required double endSeconds,
        required int buckets}) =>
    comp.audioMixPeaks(
        startSeconds: startSeconds,
        endSeconds: endSeconds,
        buckets: buckets,
        bus: bus);

bool cutIsBusLayer(List<CutTrack> tracks, LayerReference layer) => tracks.any(
    (t) => t.bus && t.entry.layer.internallayerId == layer.internallayerId);

void cutRefuseOnBus(LumitState app) => app.postNotice(l10n.cutRefusedBusTrack);

bool cutOverBus(List<CutTrack> tracks, List<double> tops, Offset? at) {
  final index = at == null ? null : cutTrackAt(tracks, at.dy, tops);
  return index != null && tracks[index].bus;
}
