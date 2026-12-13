import 'dart:ui' show Size;

import '../src/rust/api/composition.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/project_item.dart';
import '../src/rust/api/solid.dart';

ItemReference? clipPictureSource(CompositionReference host, BridgeClip clip) {
  if (clip.sourceIsAdjustment) return null;
  final project = host.internalproject;
  if (clip.sourceIsComp) {
    return ItemReference.composition(CompositionReference(
        internalproject: project, internalid: clip.source));
  }
  if (clip.solid != null) {
    return ItemReference.solid(SolidReference(
        internalproject: project, internalid: clip.source));
  }
  return ItemReference.footage(FootageReference(
      internalproject: project, internalid: clip.source));
}

Future<Size> clipPictureSize(CompositionReference host, ItemReference? source) async {
  try {
    switch (source) {
      case ItemReference_Footage(:final field0):
        final info = await field0.mediaInfo();
        if (info != null && info.width > 0 && info.height > 0) {
          return Size(info.width.toDouble(), info.height.toDouble());
        }
      case ItemReference_Composition(:final field0):
        final size = field0.getSize();
        return Size(size.width.toDouble(), size.height.toDouble());
      case ItemReference_Solid(:final field0):
        final size = field0.getDefinition();
        return Size(size.width.toDouble(), size.height.toDouble());
      default:
    }
  } catch (_) {}
  final size = host.getSize();
  return Size(size.width.toDouble(), size.height.toDouble());
}
