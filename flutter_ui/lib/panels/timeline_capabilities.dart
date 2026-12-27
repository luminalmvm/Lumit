import 'package:lumit_flutter/src/rust/api/layer.dart';

extension TimelineCapabilities on BridgeLayerInfo {
  bool get ownsClipLane =>
      kind == BridgeLayerKind.sequence ||
      kind == BridgeLayerKind.audio && clips.isNotEmpty;

  bool get carriesPictureSound =>
      switches.audible &&
      sourceSound != false &&
      switch (kind) {
        BridgeLayerKind.footage || BridgeLayerKind.precomp => true,
        BridgeLayerKind.sequence => clips.any((clip) => clip.audible),
        _ => false,
      };

  bool canDetachClip(BridgeClip clip) =>
      !switches.locked &&
      carriesPictureSound &&
      clip.audible &&
      !clip.retimed &&
      !clip.sourceIsComp &&
      clip.solid == null &&
      !clip.sourceIsAdjustment;
}
