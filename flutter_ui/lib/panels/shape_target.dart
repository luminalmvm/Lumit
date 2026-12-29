import 'dart:ui' show Offset;

import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart';
import '../state/layer_bounds.dart' show shapeContentsRect;
import '../state/staged_edit.dart';
import '../state/tools.dart';
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'layer_fold_frb.dart'
    show ShapeValue, shapeItemWith, shapeOutlineAsFill, shapeOutlineFrom, stillColour;
import 'shape_entries.dart';

typedef ShapeTarget = ({
  LayerReference layer,
  List<BridgeShapeEntry> contents,
  Set<UuidValue> items,
});

typedef ShapePaint = ({
  bool fillOn,
  ToolColour fill,
  bool strokeOn,
  ToolColour stroke,
  double width,
});

typedef ShapeEdit = BridgeShapeItem Function(
    BridgeShapeItem item, CompositionReference comp, int frame);

List<ShapeTarget> shapeTargets(LumitUiState ui, {UuidValue? only}) {
  final selected = ui.selectedLayerIds;
  return [
    for (final entry in ui.model.heldLayers)
      if (entry.info.kind == BridgeLayerKind.shape &&
          selected.contains(entry.layer.internallayerId) &&
          (only == null || only == entry.layer.internallayerId) &&
          entry.info.shapeContents.items.isNotEmpty)
        (
          layer: entry.layer,
          contents: entry.info.shapeContents,
          items: _pickedItems(entry.info.shapeContents,
              entry.layer.internallayerId, ui.selectedProperties.value),
        ),
  ];
}

Set<UuidValue> _pickedItems(
    List<BridgeShapeEntry> contents, UuidValue layer, List<String> picks) {
  final named = {
    for (final path in picks)
      if (path.split('/') case [final owner, 'contents', final id, ...]
          when owner == layer.toString())
        id,
  };
  final picked = <UuidValue>{};
  int? within;
  for (final entry in contents) {
    if (within != null && entry.depth <= within) within = null;
    final hit = named.contains(shapeEntryId(entry).toString());
    if (hit && entry.kind is BridgeShapeEntryKind_Group) within ??= entry.depth;
    if ((hit || within != null) && entry.kind is BridgeShapeEntryKind_Item) {
      picked.add(shapeEntryId(entry));
    }
  }
  return picked.isNotEmpty ? picked : {for (final i in contents.items) i.id};
}

BridgeShapeItem shownShape(ShapeTarget target) =>
    target.contents.items.lastWhere((i) => target.items.contains(i.id));

double _now(BridgeScalar s, CompositionReference comp, int frame,
        [LayerReference? on]) =>
    s is BridgeScalar_Static
        ? s.field0
        : sampledScalar(s, timeOfFrame(comp, frame), on: on);

ShapePaint paintOfShape(BridgeShapeItem item, ToolPaint tools,
    LayerReference layer, CompositionReference comp, int frame) {
  ToolColour colour(BridgeColour c) {
    final v = sampledColour(c, timeOfFrame(comp, frame), layer);
    return ToolColour(v[0], v[1], v[2]);
  }
  return (
    fillOn: item.fill != null && !item.fillHidden,
    fill: item.fill == null ? tools.fill : colour(item.fill!),
    strokeOn: item.stroke != null && !item.strokeHidden,
    stroke: item.stroke == null ? tools.stroke : colour(item.stroke!),
    width: _now(item.strokeWidth, comp, frame, layer),
  );
}

ShapePaint paintOfTools(ToolPaint tools) => (
      fillOn: tools.fillOn,
      fill: tools.fill,
      strokeOn: tools.strokeOn,
      stroke: tools.stroke,
      width: tools.strokeWidth,
    );

BridgeScalar _moved(
    BridgeScalar scalar, double to, CompositionReference comp, int frame) {
  if (scalar is BridgeScalar_Expression) return scalar;
  if ((_now(scalar, comp, frame) - to).abs() < 1e-6) return scalar;
  return scalarWithValueAt(scalar, to, comp, frame);
}

BridgeColour _recoloured(
    BridgeColour? was, ToolColour to, CompositionReference comp, int frame) {
  if (was == null) {
    return stillColour(BridgeColourRgba(r: to.r, g: to.g, b: to.b, a: 1));
  }
  final r = _moved(was.r, to.r, comp, frame);
  final g = _moved(was.g, to.g, comp, frame);
  final b = _moved(was.b, to.b, comp, frame);
  return identical(r, was.r) && identical(g, was.g) && identical(b, was.b)
      ? was
      : BridgeColour(r: r, g: g, b: b, a: was.a);
}

ShapeEdit fillColourEdit(ToolColour to) => (item, comp, frame) {
      final fill = _recoloured(item.fill, to, comp, frame);
      return identical(fill, item.fill)
          ? item
          : shapeItemWith(item, fill: fill, fillHidden: false);
    };

ShapeEdit strokeColourEdit(ToolColour to) => (item, comp, frame) {
      final stroke = _recoloured(item.stroke, to, comp, frame);
      return identical(stroke, item.stroke)
          ? item
          : shapeItemWith(item, stroke: stroke, strokeHidden: false);
    };

ShapeEdit fillOnEdit(bool on, ToolColour colour) => (item, comp, frame) {
      if (!on) {
        return item.fill == null || item.fillHidden
            ? item
            : shapeItemWith(item, fillHidden: true);
      }
      if (item.fill != null && !item.fillHidden) return item;
      return shapeItemWith(item,
          fill: item.fill ?? _recoloured(null, colour, comp, frame),
          fillHidden: false);
    };

ShapeEdit strokeOnEdit(bool on, ToolColour colour) => (item, comp, frame) {
      if (!on) {
        return item.stroke == null || item.strokeHidden
            ? item
            : shapeItemWith(item, strokeHidden: true);
      }
      if (item.stroke != null && !item.strokeHidden) return item;
      return shapeItemWith(item,
          stroke: item.stroke ?? _recoloured(null, colour, comp, frame),
          strokeHidden: false);
    };

ShapeEdit strokeWidthEdit(double to, ToolColour colour) => (item, comp, frame) {
      final width = _moved(item.strokeWidth, to, comp, frame);
      final gains = item.stroke == null &&
          to > 0 &&
          _now(item.strokeWidth, comp, frame) == 0;
      if (identical(width, item.strokeWidth) && !gains) return item;
      return shapeItemWith(item,
          value: ShapeValue.strokeWidth,
          to: width,
          stroke: gains ? _recoloured(null, colour, comp, frame) : null);
    };

List<BridgeShapeEntry>? editedContents(List<BridgeShapeEntry> contents,
    Set<UuidValue> items, ShapeEdit edit, CompositionReference comp, int frame) {
  var changed = false;
  var next = contents;
  for (final item in contents.items) {
    if (!items.contains(item.id)) continue;
    final to = edit(item, comp, frame);
    if (identical(to, item)) continue;
    changed = true;
    next = next.withItem(item.id, (_) => to);
  }
  return changed ? next : null;
}

bool commitShapes(LumitState state, LumitUiState ui, List<ShapeTarget> targets,
    ShapeEdit edit) {
  final comp = ui.selectedComp;
  if (comp == null) return false;
  final group = targets.length > 1 ? state.project : null;
  var wrote = false;
  group?.beginUndoGroup();
  try {
    for (final target in targets) {
      try {
        final next = editedContents(
            target.layer.getShapeContents(), target.items, edit, onClock(comp, target.layer),
            ui.playheadFrame.value);
        if (next == null) continue;
        target.layer.setShapeContents(contents: next, at: null);
        wrote = true;
      } catch (_) {
      }
    }
  } finally {
    group?.endUndoGroup();
    _shapeTick.cancel();
  }
  if (!wrote) return false;
  state.notifyDocumentChanged();
  ui.model.refresh();
  return true;
}

final StagedEdit _shapeTick = StagedEdit();

void dropShapePreview() => _shapeTick.cancel();

void previewShapes(LumitUiState ui, List<ShapeTarget> targets, ShapeEdit? edit) {
  final comp = ui.selectedComp;
  if (edit == null || comp == null || targets.isEmpty) {
    _shapeTick.cancel();
    return;
  }
  _shapeTick.tick(
      ProjectReference(internalid: targets.first.layer.internalprojectId), () {
    for (final target in targets) {
      final next = editedContents(
          target.layer.getShapeContents(), target.items, edit, onClock(comp, target.layer),
            ui.playheadFrame.value);
      if (next != null) target.layer.setShapeContents(contents: next, at: null);
    }
  });
}

BridgeShapeItem shapeAimed(BridgeShapeItem i, int kind) {
  if (kind == 0) return shapeItemWith(i, gradient: kind);
  final box = shapeContentsRect(
      [BridgeShapeEntry(depth: 0, kind: BridgeShapeEntryKind.item(i))]);
  final down = box == null
      ? null
      : (Offset(box.center.dx, box.top), Offset(box.center.dx, box.bottom));
  final out = box == null
      ? null
      : (box.center, Offset(box.right, box.center.dy));
  final ends = kind == 2 || kind == 4 ? out : down;
  bool at((Offset, Offset)? laid) =>
      laid != null &&
      i.gradientStartX == BridgeScalar.static_(laid.$1.dx) &&
      i.gradientStartY == BridgeScalar.static_(laid.$1.dy) &&
      i.gradientEndX == BridgeScalar.static_(laid.$2.dx) &&
      i.gradientEndY == BridgeScalar.static_(laid.$2.dy);
  final unaimed = at((Offset.zero, Offset.zero)) || at(down) || at(out);
  if (ends == null || !unaimed) return shapeItemWith(i, gradient: kind);
  return shapeItemWith(
    i,
    gradient: kind,
    gradientStartX: BridgeScalar.static_(ends.$1.dx),
    gradientStartY: BridgeScalar.static_(ends.$1.dy),
    gradientEndX: BridgeScalar.static_(ends.$2.dx),
    gradientEndY: BridgeScalar.static_(ends.$2.dy),
  );
}

int _nextKind(BridgeShapeItem item, {required bool outline}) {
  final order = outline ? const [0, 1, 2, 4, 3] : const [0, 1, 2, 4];
  final now = outline ? item.strokeGradient?.kind ?? 0 : item.gradient;
  return order[(order.indexOf(now) + 1) % order.length];
}

BridgeShapeItem _withKind(BridgeShapeItem item, int kind,
        {required bool outline}) =>
    outline
        ? shapeOutlineFrom(item, shapeAimed(shapeOutlineAsFill(item), kind))
        : shapeAimed(item, kind);

BridgeShapeItem shapeNextGradient(BridgeShapeItem item,
        {required bool outline}) =>
    _withKind(item, _nextKind(item, outline: outline), outline: outline);

ShapeEdit nextGradientEdit(BridgeShapeItem shown, {required bool outline}) {
  final kind = _nextKind(shown, outline: outline);
  return (item, comp, frame) => (outline ? item.stroke : item.fill) == null
      ? item
      : _withKind(item, kind, outline: outline);
}
