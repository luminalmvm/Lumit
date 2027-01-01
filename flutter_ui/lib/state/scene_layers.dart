import 'package:lumit_flutter/src/rust/api/layer.dart';

const Set<BridgeLayerKind> sceneKinds = {
  BridgeLayerKind.particles,
  BridgeLayerKind.smoke,
  BridgeLayerKind.cloud,
};

const Map<String, BridgeLayerKind> sceneLayerActions = {
  'layer.new.particles': BridgeLayerKind.particles,
  'layer.new.smoke': BridgeLayerKind.smoke,
  'layer.new.cloud': BridgeLayerKind.cloud,
};

bool isPlace(BridgeLayerKind kind) =>
    kind == BridgeLayerKind.nullLayer || sceneKinds.contains(kind);

bool hasNoSurface(BridgeLayerKind kind) =>
    isPlace(kind) && kind != BridgeLayerKind.particles;
