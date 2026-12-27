import 'dart:math' as math;
import 'package:flutter/foundation.dart' show ValueListenable;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/l10n/engine_labels.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart' show shapesSubject;
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/template_controls.dart' show ControlRow;
import '../state/timeline_columns.dart';
import '../state/layer_bounds.dart' show shapeContentsRect;
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'text_animator_rows_frb.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/state/staged_edit.dart';
import 'content_expression.dart';
import 'control_rows.dart' show ControlMark, shapeControlRow;
import 'clip_artwork_binding.dart';
import 'gradient_stops_popover.dart';
import 'effect_param_row_frb.dart' show contentExpressionField;
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';
import 'reaction_marks.dart' show ReactionMark, shapePort;
import 'layer_fold_frb.dart';
import 'shape_entries.dart';
import 'timeline_mask_rows_frb.dart';

/// One piece of a shape layer's art in the Timeline, on the shared
/// [ItemOpacityRow] with no opacity of its own: a shape's opacity keys, so it
/// is a row under the item. The engine takes the whole contents list, so every
/// edit is "the list, with this item changed".
class ShapeItemRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;
  final BridgeShapeItem item;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  final CompositionReference comp;

  final bool open;
  final VoidCallback? onToggle;

  final VoidCallback? onLabelTap;
  final VoidCallback? onDeletePicked;

  const ShapeItemRow({super.key, 
    required this.layer,
    required this.item,
    required this.valueColumn,
    required this.onChanged,
    required this.comp,
    this.artwork,
    this.open = false,
    this.onToggle,
    this.onLabelTap,
    this.onDeletePicked,
  });

  void _write(
      {String? name,
      bool delete = false,
      BridgeShapeItem Function(BridgeShapeItem)? change}) {
    _writeEntries((entries) => delete
        ? entries.without(item.id)
        : entries.withItem(item.id,
            (other) => change?.call(other) ?? shapeItemWith(other, name: name)));
  }

  void _writeEntries(
      List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change) {
    writeShapeEntries(layer, onChanged, change, artwork: artwork);
  }

  /// The menu's Add and Remove, each a list of what it can act on and left
  /// off where that list is empty, then the moves. A taper narrows an
  /// outline, so an item with none is not offered one, and an item combined
  /// into the one above lends its path and nothing else, so it is not either.
  /// A fill or an outline is offered where the item has none, and taken away
  /// where it has one.
  /// What can be added to this item: everything but a fill, outline or taper
  /// it already has, or one it is not offered.
  List<ShapeAdd> get _adds {
    final paints = item.combine == 0;
    final tapers = item.stroke != null && paints;
    bool has(ShapeAdd add) => switch (add) {
          ShapeAdd.fill => item.fill != null,
          ShapeAdd.stroke => item.stroke != null,
          _ => item.taper != null,
        };
    bool offered(ShapeAdd add) =>
        add == ShapeAdd.taper ? tapers : (paints || !isItemAdd(add));
    return [
      for (final add in ShapeAdd.values)
        if (add != ShapeAdd.morph &&
            (!isItemAdd(add) || (offered(add) && !has(add))))
          add,
    ];
  }

  List<Widget> _opRows(VoidCallback close, BuildContext context) {
    final paints = item.combine == 0;
    final tapers = item.stroke != null && paints;
    bool has(ShapeAdd add) => switch (add) {
          ShapeAdd.fill => item.fill != null,
          ShapeAdd.stroke => item.stroke != null,
          _ => item.taper != null,
        };
    bool offered(ShapeAdd add) =>
        add == ShapeAdd.taper ? tapers : (paints || !isItemAdd(add));
    final adds = _adds;
    final removes = [
      for (final add in ShapeAdd.values)
        if (isItemAdd(add) && offered(add) && has(add)) add,
    ];
    return [
      shapeAddSubmenu(close, item.id, adds,
          (add) => _writeEntries(
              (e) => addedToShape(e, item.id, add, item: item, own: true))),
      if (removes.isNotEmpty)
        shapeAddSubmenu(
            close,
            item.id,
            removes,
            (add) => _write(
                change: (i) => shapeItemWith(i,
                    removeTaper: add == ShapeAdd.taper,
                    removeFill: add == ShapeAdd.fill,
                    removeStroke: add == ShapeAdd.stroke)),
            remove: true),
      if (item.primitive != null)
        MenuRow(
          key: ValueKey<String>('tl-shape-to-path-${item.id}'),
          onPressed: () {
            close();
            _convertToPath(context);
          },
          child: Text(l10n.shapeConvertToPath),
        ),
      ...shapeMoveRows(close, layer, item.id, _writeEntries),
    ];
  }

  void _convertToPath(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    try {
      final scope = artwork;
      final time = comp.timeOfFrame(frame: scope?.playhead.value ?? ui.playheadFrame.value);
      if (scope == null) {
        layer.convertShapeToPath(id: item.id, time: time);
      } else {
        scope.editShapeEntry(item.id,
            (content, id) => content.convertShapeToPath(id: id, time: time));
      }
      onChanged();
    } catch (_) {
    }
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ItemOpacityRow(
      icon: LumitIcon.rectangle,
      name: item.name,
      keyPrefix: 'tl-shape',
      id: item.id.toString(),
      open: open,
      onToggle: onToggle,
      renameRequest: ui.renameItemRequest,
      onLabelTap: onLabelTap,
      opacity: null,
      valueColumn: valueColumn,
      onRename: (name) => _write(name: name),
      onDelete: () => _write(delete: true),
      onDeletePicked: onDeletePicked,
      deleteLabel: l10n.deleteShape,
      menuRows: (close) => _opRows(close, context),
      addRows: (close) => shapeAddRows(close, item.id, _adds,
          (add) => _writeEntries(
              (e) => addedToShape(e, item.id, add, item: item, own: true))),
    );
  }
}

bool deleteShapeEntriesAt(LumitUiState ui, Iterable<String> paths) {
  final wanted = <String, Set<String>>{};
  for (final path in paths) {
    final layerId = layerIdOfPath(path);
    if (layerId == null) continue;
    final stem = '${contentsPath(layerId)}/';
    if (!path.startsWith(stem)) continue;
    final id = path.substring(stem.length);
    if (id.isEmpty || id.contains('/')) continue;
    (wanted[layerId] ??= {}).add(id);
  }
  var deleted = false;
  for (final entry in ui.model.layers) {
    final ids = wanted[entry.layer.internallayerId.toString()];
    if (ids == null) continue;
    try {
      var contents = entry.layer.getShapeContents();
      final before = contents.length;
      for (final id in ids) {
        contents = contents.without(UuidValue.fromString(id));
      }
      if (contents.length == before) continue;
      entry.layer.setShapeContents(contents: contents, at: null);
      deleted = true;
    } catch (_) {
      // Gone between the draw and the press; nothing left to delete.
    }
  }
  return deleted;
}

/// Read the layer's contents, change the list, and write it back whole: one
/// op and one undo step, which is how every shape edit is written.
void writeShapeEntries(LayerReference layer, VoidCallback onChanged,
    List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change,
    {ClipArtworkBinding? artwork}) {
  try {
    if (artwork == null) {
      layer.setShapeContents(
          contents: change(layer.getShapeContents()), at: null);
    } else {
      artwork.editShapeContents(change);
    }
    onChanged();
  } catch (_) {
  }
}

List<Widget> shapeAddRows(VoidCallback dismiss, UuidValue id,
        List<ShapeAdd> adds, void Function(ShapeAdd) pick,
        {bool remove = false}) =>
    [
      for (final add in adds)
        MenuRow(
          key: ValueKey<String>(
              'tl-shape-${remove ? 'remove' : 'add'}-${add.name}-$id'),
          onPressed: () {
            dismiss();
            pick(add);
          },
          child: Text(shapeAddLabel(add)),
        ),
    ];

Widget shapeAddSubmenu(VoidCallback close, UuidValue id, List<ShapeAdd> adds,
        void Function(ShapeAdd) pick,
        {bool remove = false}) =>
    SubmenuRow(
      key: ValueKey<String>('tl-shape-${remove ? 'remove' : 'add'}-$id'),
      closeParent: close,
      submenu: (dismiss) => FloatSurface(
        width: 150,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: shapeAddRows(dismiss, id, adds, pick, remove: remove),
        ),
      ),
      child: Text(remove ? l10n.shapeOpRemove : l10n.shapeOpAdd),
    );

/// Move up and Move down, swapping the entry with its neighbour at its own
/// depth. A modifier moved past an item changes what it acts on.
///
/// An entry already at that end of its list has nowhere to go, so the row greys.
List<Widget> shapeMoveRows(VoidCallback close, LayerReference layer, UuidValue id,
    void Function(List<BridgeShapeEntry> Function(List<BridgeShapeEntry>))
        write) {
  final now = layer.getShapeContents();
  return [
      const MenuDivider(),
      for (final (by, label) in [(-1, l10n.moveUp), (1, l10n.moveDown)])
        MenuRow(
          key: ValueKey<String>('tl-shape-move-${by < 0 ? 'up' : 'down'}-$id'),
          enabled: !identical(now.movedKeepingGlobals(id, by), now),
          onPressed: () {
            close();
            write((entries) => entries.movedKeepingGlobals(id, by));
          },
          child: Text(label),
        ),
    ];
}

ShapeAdd shapeAddOf(BridgeShapeModifier modifier) => switch (modifier.kind) {
      BridgeShapeModifierKind_Repeat() => ShapeAdd.repeater,
      BridgeShapeModifierKind_Trim() => ShapeAdd.trim,
      BridgeShapeModifierKind_Offset() => ShapeAdd.offset,
      BridgeShapeModifierKind_Twist() => ShapeAdd.twist,
      BridgeShapeModifierKind_Deform() => ShapeAdd.deform,
      BridgeShapeModifierKind_Smooth() => ShapeAdd.smooth,
      BridgeShapeModifierKind_Morph() => ShapeAdd.morph,
    };

/// [entries] with [add] given at the entry [at]: a stroke taper on the item
/// itself, a group round the entry, or a modifier entry after it (inside it,
/// for a group), named for its kind and numbered after any already there.
///
/// A new modifier shows it has done something: a twist starts at 10 degrees
/// in the middle of the item's own points, so it turns the shape in place; a
/// repeater steps one width to the right, so its copies sit beside the shape;
/// an offset pushes out by ten. A trim starts whole, which is what After
/// Effects does too.
List<BridgeShapeEntry> addedToShape(
    List<BridgeShapeEntry> entries, UuidValue at, ShapeAdd add,
    {BridgeShapeItem? item, bool own = false}) {
  switch (add) {
    case ShapeAdd.fill:
      return entries.withItem(
          at,
          (i) => shapeItemWith(i,
              fill: const BridgeColour(
                r: BridgeScalar.static_(1),
                g: BridgeScalar.static_(1),
                b: BridgeScalar.static_(1),
                a: BridgeScalar.static_(1),
              )));
    case ShapeAdd.stroke:
      return entries.withItem(
          at,
          (i) => shapeItemWith(i,
              stroke: const BridgeColour(
                r: BridgeScalar.static_(0),
                g: BridgeScalar.static_(0),
                b: BridgeScalar.static_(0),
                a: BridgeScalar.static_(1),
              ),
              value: ShapeValue.strokeWidth,
              to: switch (i.strokeWidth) {
                BridgeScalar_Static(:final field0) when field0 <= 0 =>
                  const BridgeScalar.static_(2),
                final width => width,
              }));
    case ShapeAdd.taper:
      return entries.withItem(
          at,
          (i) => shapeItemWith(i,
              taper: const BridgeShapeTaper(
                start: BridgeScalar.static_(100),
                end: BridgeScalar.static_(100),
                startLength: BridgeScalar.static_(50),
                endLength: BridgeScalar.static_(50),
                ease: BridgeScalar.static_(0),
                scope: 0,
              )));
    case ShapeAdd.group:
      return entries.grouped(at, shapeAddLabel(add));
    default:
      final box = item == null ? null : shapeContentsRect([
          BridgeShapeEntry(depth: 0, kind: BridgeShapeEntryKind.item(item))
        ]);
      final modifier = newShapeModifier(entries, add, box, own: own);
      final inside = entries.any((e) =>
          e.kind is BridgeShapeEntryKind_Group && shapeEntryId(e) == at);
      return inside
          ? entries.appendedInto(at, modifier)
          : entries.insertedAfter(at, modifier);
  }
}

/// [entries] with [add] put at the end as a global modifier, one that acts
/// on every shape in the layer. The whole art's box places it the way an
/// item's own box places one added to the item.
List<BridgeShapeEntry> addedGlobally(
        List<BridgeShapeEntry> entries, ShapeAdd add) =>
    [
      ...entries,
      BridgeShapeEntry(
          depth: 0,
          kind: newShapeModifier(entries, add, shapeContentsRect(entries))),
    ];

BridgeShapeEntryKind newShapeModifier(
    List<BridgeShapeEntry> entries, ShapeAdd add, Rect? box,
    {bool own = false}) {
      final centre = box?.center ?? Offset.zero;
      final kind = switch (add) {
        ShapeAdd.repeater =>
          BridgeShapeModifierKind.repeat(BridgeShapeRepeater(
            copies: const BridgeScalar.static_(3),
            offset: const BridgeScalar.static_(0),
            anchorX: const BridgeScalar.static_(0),
            anchorY: const BridgeScalar.static_(0),
            positionX: BridgeScalar.static_(box?.width ?? 100),
            positionY: const BridgeScalar.static_(0),
            rotation: const BridgeScalar.static_(0),
            scale: const BridgeScalar.static_(100),
            startOpacity: const BridgeScalar.static_(100),
            endOpacity: const BridgeScalar.static_(100),
          )),
        ShapeAdd.trim => const BridgeShapeModifierKind.trim(BridgeShapeTrim(
            start: BridgeScalar.static_(0),
            end: BridgeScalar.static_(100),
            offset: BridgeScalar.static_(0),
          )),
        ShapeAdd.offset =>
          const BridgeShapeModifierKind.offset(BridgeScalar.static_(10)),
        ShapeAdd.twist => BridgeShapeModifierKind.twist(BridgeShapeTwist(
            angle: const BridgeScalar.static_(10),
            rotation: const BridgeScalar.static_(0),
            axis: const BridgeScalar.static_(0),
            centreX: BridgeScalar.static_(centre.dx),
            centreY: BridgeScalar.static_(centre.dy),
          )),
        ShapeAdd.deform =>
          const BridgeShapeModifierKind.deform(BridgeShapeDeform(
            mode: 0,
            amount: BridgeScalar.static_(10),
            scale: BridgeScalar.static_(100),
            evolution: BridgeScalar.static_(0),
            seed: BridgeScalar.static_(0),
            detail: BridgeScalar.static_(4),
          )),
        ShapeAdd.morph => const BridgeShapeModifierKind.morph(BridgeShapeMorph(
            mix: BridgeScalar.static_(0),
            offset: BridgeScalar.static_(0),
          )),
        _ => const BridgeShapeModifierKind.smooth(BridgeScalar.static_(10)),
      };
      final alike = entries.modifiers.where((m) => shapeAddOf(m) == add).length;
      final name = alike == 0
          ? shapeAddLabel(add)
          : '${shapeAddLabel(add)} ${alike + 1}';
      return BridgeShapeEntryKind.modifier(BridgeShapeModifier(
          id: UuidValue.fromString(const Uuid().v4()),
          name: name,
          kind: kind,
          hidden: false,
          own: own && add != ShapeAdd.morph));
}

/// A modifier entry in the Timeline: a repeater, a trim, an offset, a twist,
/// a deform or a smooth, on the shared [ItemOpacityRow]. It acts on the rows
/// above it, and its numbers sit under it.
class ShapeModifierRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;
  final BridgeShapeModifier modifier;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;
  final bool open;
  final VoidCallback? onToggle;
  final VoidCallback? onLabelTap;
  final VoidCallback? onDeletePicked;

  const ShapeModifierRow({
    super.key,
    required this.layer,
    required this.modifier,
    this.artwork,
    required this.valueColumn,
    required this.onChanged,
    this.open = false,
    this.onToggle,
    this.onLabelTap,
    this.onDeletePicked,
  });

  void _write(
          List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change) =>
      writeShapeEntries(layer, onChanged, change, artwork: artwork);

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final adds = [
      for (final add in ShapeAdd.values)
        if (!isItemAdd(add) && add != ShapeAdd.group) add,
    ];
    return ItemOpacityRow(
      icon: LumitIcon.fx,
      name: modifier.name,
      keyPrefix: 'tl-shape',
      id: modifier.id.toString(),
      open: open,
      onToggle: onToggle,
      renameRequest: ui.renameItemRequest,
      onLabelTap: onLabelTap,
      opacity: null,
      valueColumn: valueColumn,
      onRename: (name) => _write((e) => e.withModifier(
          modifier.id,
          (m) => BridgeShapeModifier(
              id: m.id,
              name: name,
              kind: m.kind,
              hidden: m.hidden,
              own: m.own))),
      onDelete: () => _write((e) => e.without(modifier.id)),
      onDeletePicked: onDeletePicked,
      deleteLabel: l10n.deleteShapeModifier,
      removeButton: true,
      menuRows: (close) => [
        shapeAddSubmenu(close, modifier.id, adds,
            (add) => _write((e) =>
                addedToShape(e, modifier.id, add, own: modifier.own))),
        if (modifier.kind is BridgeShapeModifierKind_Repeat)
          shapeExpandSubmenu(
              close, 'tl-shape-expand-${modifier.id}', l10n.shapeExpandCopies,
              (intoLayers) => expandShapeCopies(
                  ui, layer, onChanged, modifier.id, intoLayers, artwork: artwork)),
        ...shapeMoveRows(close, layer, modifier.id, _write),
      ],
    );
  }
}

/// Make a repeater's copies real: [repeater]'s, or every repeater's when
/// null. Keyed numbers are read at the playhead. One op, one undo step.
void expandShapeCopies(LumitUiState ui, LayerReference layer,
    VoidCallback onChanged, UuidValue? repeater, bool intoLayers,
    {ClipArtworkBinding? artwork}) {
  final comp = artwork?.source ?? ui.selectedComp;
  if (comp == null) return;
  try {
    final time = artwork == null
        ? ui.timeOn(layer, comp)
        : comp.timeOfFrame(frame: artwork.playhead.value);
    void expand(LayerReference target, UuidValue? id) =>
        target.expandShapeCopies(repeater: id, time: time, intoLayers: intoLayers);
    if (artwork == null) {
      expand(layer, repeater);
    } else if (repeater == null) {
      artwork.edit((content) => expand(content, null));
    } else {
      artwork.editShapeEntry(repeater, expand);
    }
    onChanged();
  } catch (_) {
  }
}

Widget shapeExpandSubmenu(VoidCallback close, String key, String label,
        void Function(bool intoLayers) pick) =>
    SubmenuRow(
      key: ValueKey<String>(key),
      closeParent: close,
      submenu: (dismiss) => FloatSurface(
        width: 150,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            for (final (intoLayers, row) in [
              (false, l10n.shapeExpandIntoLayer),
              (true, l10n.shapeExpandIntoLayers),
            ])
              MenuRow(
                key: ValueKey<String>('$key-${intoLayers ? 'layers' : 'layer'}'),
                onPressed: () {
                  dismiss();
                  pick(intoLayers);
                },
                child: Text(row),
              ),
          ],
        ),
      ),
      child: Text(label),
    );

/// A group in the Timeline, on the shared [ItemOpacityRow]: its entries sit
/// under it, one deeper, and a modifier inside it acts inside it alone.
class ShapeGroupRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;
  final BridgeShapeGroup group;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;
  final bool open;
  final VoidCallback? onToggle;
  final VoidCallback? onLabelTap;
  final VoidCallback? onDeletePicked;

  const ShapeGroupRow({
    super.key,
    required this.layer,
    required this.group,
    this.artwork,
    required this.valueColumn,
    required this.onChanged,
    this.open = false,
    this.onToggle,
    this.onLabelTap,
    this.onDeletePicked,
  });

  void _write(
          List<BridgeShapeEntry> Function(List<BridgeShapeEntry>) change) =>
      writeShapeEntries(layer, onChanged, change, artwork: artwork);

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final adds = [
      for (final add in ShapeAdd.values)
        if (!isItemAdd(add)) add,
    ];
    return ItemOpacityRow(
      icon: LumitIcon.folder,
      name: group.name,
      keyPrefix: 'tl-shape',
      id: group.id.toString(),
      open: open,
      onToggle: onToggle,
      renameRequest: ui.renameItemRequest,
      onLabelTap: onLabelTap,
      opacity: null,
      valueColumn: valueColumn,
      onRename: (name) => _write((e) => e.withGroupName(group.id, name)),
      onDelete: () => _write((e) => e.without(group.id)),
      onDeletePicked: onDeletePicked,
      deleteLabel: l10n.deleteShapeGroup,
      addRows: (close) => shapeAddRows(close, group.id, adds,
          (add) => _write((e) => addedToShape(e, group.id, add))),
      menuRows: (close) => [
        shapeAddSubmenu(close, group.id, adds,
            (add) => _write((e) => addedToShape(e, group.id, add))),
        MenuRow(
          key: ValueKey<String>('tl-shape-ungroup-${group.id}'),
          onPressed: () {
            close();
            _write((e) => e.ungrouped(group.id));
          },
          child: Text(l10n.shapeUngroup),
        ),
        ...shapeMoveRows(close, layer, group.id, _write),
      ],
    );
  }
}

/// One paint stroke in the Timeline, on the shared [ItemOpacityRow].
/// The engine takes the whole stroke, so every edit is "this stroke, with one
/// field changed" — and its name is not renamed here, so the row shows it
/// plain.
class StrokeRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;
  final BridgeStroke stroke;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  final CompositionReference comp;

  const StrokeRow({super.key, 
    required this.layer,
    required this.stroke,
    required this.valueColumn,
    required this.onChanged,
    required this.comp,
    this.artwork,
  });

  static BridgeStroke _with(BridgeStroke s, {UuidValue? id, double? opacity, int? blend}) =>
      BridgeStroke(
        id: id ?? s.id,
        name: s.name,
        points: s.points,
        colour: s.colour,
        width: s.width,
        hardness: s.hardness,
        shape: s.shape,
        opacity: opacity ?? s.opacity,
        start: s.start,
        end: s.end,
        mode: s.mode,
        blend: blend ?? s.blend,
        cloneOffsetX: s.cloneOffsetX,
        cloneOffsetY: s.cloneOffsetY,
      );

  LumitIcon get _icon => switch (stroke.mode) {
        BridgePaintMode.erase => LumitIcon.eraser,
        BridgePaintMode.clone => LumitIcon.cloneStamp,
        BridgePaintMode.paint => LumitIcon.brush,
      };

  @override
  Widget build(BuildContext context) {
    void edit(void Function(LayerReference, UuidValue) write, {bool preview = false}) {
      try {
        if (artwork case final binding?) {
          binding.editToolItem(stroke.id, write);
        } else {
          write(layer, stroke.id);
        }
        if (!preview) onChanged();
      } catch (_) {}
    }

    return ItemOpacityRow(
      icon: _icon,
      name: stroke.name,
      keyPrefix: 'tl-stroke',
      id: stroke.id.toString(),
      opacity: stroke.opacity,
      valueColumn: valueColumn,
      onPreview: (opacity) => edit((layer, id) =>
          layer.setStroke(stroke: _with(stroke, id: id, opacity: opacity)),
          preview: true),
      onCommit: (opacity) => edit((layer, id) =>
          layer.setStroke(stroke: _with(stroke, id: id, opacity: opacity))),
      onDelete: () => edit((layer, id) => layer.deleteStroke(id: id)),
      deleteLabel: l10n.deleteStroke,
      // The layer blend list, on a stroke — the same words, from the
      // same engine table, so a mark blends by the name it blends by
      // everywhere else.
      extra: _StrokeBlendPicker(
        stroke: stroke,
        onChanged: (blend) => edit((layer, id) =>
            layer.setStroke(stroke: _with(stroke, id: id, blend: blend))),
      ),
    );
  }
}

/// A stroke's blend mode, on the stroke's own Timeline row.
///
/// The engine's list, read once and held: `listBlendModes` is a table of
/// English words the engine owns, and every one of them has a translation
/// entry already because a layer's own picker shows the same list.
class _StrokeBlendPicker extends StatelessWidget {
  final BridgeStroke stroke;
  final ValueChanged<int> onChanged;

  const _StrokeBlendPicker({
    required this.stroke,
    required this.onChanged,
  });

  static List<String>? _modes;

  @override
  Widget build(BuildContext context) {
    final modes = _modes ??= listBlendModes();
    return SizedBox(
      width: 96,
      child: BareDropdown<int>(
        key: ValueKey<String>('tl-stroke-blend-${stroke.id}'),
        value: stroke.blend < modes.length ? stroke.blend : 0,
        options: [for (var i = 0; i < modes.length; i++) i],
        label: (i) => engineLabel(modes[i]),
        onChanged: onChanged,
      ),
    );
  }
}

/// A stroke's Start or End — the pair that draws a stroke on.
///
/// The same shape as [MaskValueRow], and for the same reasons: the value is
/// staged and previewed through the paint preview while it is dragged, the
/// release commits one op, and an edit on an animated one lands on the key
/// under the playhead rather than flattening the curve.
class StrokeValueRow extends StatefulWidget {
  final ClipArtworkBinding? artwork;
  final CompositionReference comp;
  final LayerReference layer;
  final BridgeStroke stroke;
  final StrokeValue value;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final String? nameGroup;

  const StrokeValueRow({
    super.key,
    this.nameGroup,
    required this.comp,
    required this.layer,
    required this.stroke,
    required this.value,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.artwork,
  });

  @override
  State<StrokeValueRow> createState() => _StrokeValueRowState();
}

class _StrokeValueRowState extends State<StrokeValueRow> {
  double? _staged;

  BridgeScalar get _scalar => strokeScalarOf(widget.stroke, widget.value);

  String get _rowKey => 'tl-stroke-${widget.value.name}-${widget.stroke.id}';

  void _apply(BridgeScalar v) {
    if (widget.artwork case final artwork?) {
      artwork.editToolItem(widget.stroke.id, (layer, id) =>
          layer.setStroke(stroke: strokeWithScalar(widget.stroke, widget.value, v, id: id)));
    } else {
      widget.layer.setStroke(stroke: strokeWithScalar(widget.stroke, widget.value, v));
    }
  }

  void _write(BridgeScalar v) {
    setState(() => _staged = null);
    try {
      _apply(v);
      widget.onChanged();
    } catch (_) {
    }
  }

  void _commitStatic(num v) => _write(BridgeScalar.static_(v.toDouble()));

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final keys = KeyframeControlsFrb(
      scalars: [_scalar],
      onWrite: (s) => _write(s.first),
      comp: widget.comp,
      onSeek: widget.onSeek,
      rowKey: _rowKey,
      playheadOverride: widget.artwork?.playhead,
      navigatorApart: true,
    );
    return ParamRowMenu(
      menu: scalarRowMenu(context, keys,
          defaults: [widget.value == StrokeValue.end ? 100 : 0]),
      child: Row(
        children: [
          keys,
          const SizedBox(width: 4),
          Expanded(
            child: Row(children: [
              propertyLabel(t, widget.nameGroup, Text(t.propertyCase(strokeValueLabel(widget.value)),
                  style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis)),
            ]),
          ),
          if (keys.trailingNavigator case final nav?) nav,
          SizedBox(
            width: widget.valueColumn.width,
            child: Align(
              alignment: Alignment.centerLeft,
              child: SizedBox(width: 72, child: _field()),
            ),
          ),
          SizedBox(width: widget.valueColumn.rightInset),
        ],
      ),
    );
  }

  Widget _field() {
    final key = ValueKey<String>(_rowKey);
    final scalar = _scalar;
    if (scalar is BridgeScalar_Expression) {
      return contentExpressionField(scalar,
          layer: widget.layer,
          comp: widget.comp,
          frame: widget.playheadFrame,
          onWrite: _write);
    }
    if (scalar is! BridgeScalar_Keyframed) {
      final stored =
          _staged ?? (scalar is BridgeScalar_Static ? scalar.field0 : 0.0);
      return DragValueField(
        key: key,
        value: stored,
        min: 0,
        max: 100,
        decimals: 1,
        suffix: '%',
        onChanged: _commitStatic,
        onChangeLive: (v) => setState(() => _staged = v.toDouble()),
        onChangeEnd: _commitStatic,
          onStage: (v) => _apply(BridgeScalar.static_(v.toDouble())),
        onDragCancel: () => setState(() => _staged = null),
      );
    }
    return PlayheadKeyedField(
      fieldKey: key,
      scalar: scalar,
      comp: widget.comp,
      min: 0,
      max: 100,
      suffix: '%',
      onWrite: _write,
      playheadOverride: widget.artwork?.playhead,
    );
  }
}

/// One of an animator's numbers in the Timeline — a range end, a push,
/// a fade — on the same shape of row a stroke's write-on uses.
///
/// **No live preview while it drags**, unlike the mask and stroke rows beside
/// it: a text document has no preview call of its own, so the value is staged
/// on the row and the picture catches up when the drag is let go. The op, the
/// undo step and the committed value are the same either way; only the
/// in-flight picture is.
class AnimatorValueRow extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final int index;
  final BridgeTextAnimator animator;
  final TextAnimatorValue value;

  /// Which of the animator's selectors a selector's number is on.
  final int selector;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final VoidCallback? onLabelTap;
  final ClipArtworkBinding? artwork;

  final String? nameGroup;

  const AnimatorValueRow({
    super.key,
    this.nameGroup,
    required this.comp,
    required this.layer,
    required this.index,
    required this.animator,
    required this.value,
    this.selector = 0,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.onLabelTap,
    this.artwork,
  });

  @override
  State<AnimatorValueRow> createState() => _AnimatorValueRowState();
}

class _AnimatorValueRowState extends State<AnimatorValueRow> {
  double? _staged;

  BridgeScalar get _scalar => textAnimatorScalarOf(widget.animator, widget.value,
      selector: widget.selector);

  String get _rowKey => widget.selector == 0
      ? 'tl-anim-${widget.index}-${widget.value.name}'
      : 'tl-anim-${widget.index}-s${widget.selector}-${widget.value.name}';

  /// A Stagger's Delay shown in frames is kept in seconds.
  double get _scale => widget.value == TextAnimatorValue.staggerDelay
      ? delayScale(selectorAt(widget.animator, widget.selector), widget.comp)
      : 1;

  void _live(double stored) => showLiveSelector(
      widget.layer,
      widget.index,
      widget.selector,
      selectorAt(
          animatorWithScalar(
              widget.animator, widget.value, BridgeScalar.static_(stored),
              selector: widget.selector),
          widget.selector));

  void _write(BridgeScalar v) {
    setState(() => _staged = null);
    liveSelector.value = null;
    try {
      void write(LayerReference layer) => writeTextAnimatorScalar(
            layer: layer,
            index: widget.index,
            value: widget.value,
            to: v,
            selector: widget.selector,
          );
      if (widget.artwork case final artwork?) {
        artwork.edit(write);
      } else {
        write(widget.layer);
      }
      widget.onChanged();
    } catch (_) {
    }
  }

  void _commitStatic(num v) =>
      _write(BridgeScalar.static_(v.toDouble() / _scale));

  void _remove() {
    void remove(LayerReference layer) {
      if (removeTextAnimatorValue(layer, widget.index, widget.value)) {
        widget.onChanged();
      }
    }

    if (widget.artwork case final artwork?) {
      artwork.edit(remove);
    } else {
      remove(widget.layer);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final keys = KeyframeControlsFrb(
      scalars: [_scalar],
      onWrite: (s) => _write(s.first),
      comp: widget.comp,
      onSeek: widget.onSeek,
      playheadOverride: widget.artwork?.playhead,
      steps: widget.artwork?.canSeek ?? true,
      rowKey: _rowKey,
      navigatorApart: true,
    );
    // A row that does nothing as the selector stands is drawn faint.
    final idle = isSelectorValue(widget.value) &&
        selectorItemIdle(selectorAt(widget.animator, widget.selector),
            SelectorValueItem(widget.value));
    final row = ParamRowMenu(
      menu: scalarRowMenu(context, keys,
          defaults: [textAnimatorDefault(widget.value)], scale: _scale),
      child: Row(
        children: [
          keys,
          const SizedBox(width: 4),
          Expanded(
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              key: ValueKey<String>('$_rowKey-label'),
              onTap: widget.onLabelTap,
              child: Row(children: [
                propertyLabel(t, widget.nameGroup, Text(
                    t.propertyCase(textAnimatorValueLabel(widget.value, widget.animator)),
                    style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis)),
              ]),
            ),
          ),
          if (keys.trailingNavigator case final nav?) nav,
          SizedBox(
            width: widget.valueColumn.width,
            child: Align(
              alignment: Alignment.centerLeft,
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  SizedBox(width: 72, child: _field()),
                  if (textAnimatorAxisIndex(widget.value) != null)
                    HouseButton(
                      key: ValueKey<String>('$_rowKey-remove'),
                      small: true,
                      frameless: true,
                      onPressed: _remove,
                      child: const Text('×'),
                    ),
                ],
              ),
            ),
          ),
          SizedBox(width: widget.valueColumn.rightInset),
        ],
      ),
    );
    return idle ? Opacity(opacity: 0.4, child: row) : row;
  }

  Widget _field() {
    final key = ValueKey<String>(_rowKey);
    final scalar = _scalar;
    if (scalar is BridgeScalar_Expression) {
      return contentExpressionField(scalar,
          layer: widget.layer,
          comp: widget.comp,
          frame: widget.playheadFrame,
          onWrite: _write);
    }
    if (scalar is! BridgeScalar_Keyframed) {
      final stored = _staged ??
          (scalar is BridgeScalar_Static ? scalar.field0 * _scale : 0.0);
      return DragValueField(
        key: key,
        value: stored,
        min: -100000,
        max: 100000,
        resetTo: textAnimatorDefault(widget.value) * _scale,
        decimals: textAnimatorValueDecimals(widget.value),
        onChanged: _commitStatic,
        onChangeLive: (v) {
          setState(() => _staged = v.toDouble());
          _live(v.toDouble() / _scale);
        },
        onChangeEnd: _commitStatic,
        onDragCancel: () {
          setState(() => _staged = null);
          liveSelector.value = null;
        },
      );
    }
    return PlayheadKeyedField(
      fieldKey: key,
      scalar: scalar,
      comp: widget.comp,
      playheadOverride: widget.artwork?.playhead,
      min: -100000,
      max: 100000,
      resetTo: textAnimatorDefault(widget.value) * _scale,
      decimals: textAnimatorValueDecimals(widget.value),
      scale: _scale,
      onWrite: _write,
      onLive: _live,
      onEnd: () => liveSelector.value = null,
    );
  }
}

/// One of a shape item's animatable numbers in the Timeline, or one of a
/// modifier entry's, on the same shape of row a stroke's write-on uses.
///
/// The whole contents list is sent for every write, because a shape layer's art
/// is stored and committed as a whole list: a preview shaped differently
/// from the op would be a second description of the same thing.
class ShapeValueRow extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;

  final BridgeShapeItem? item;
  final BridgeShapeModifier? modifier;
  final ShapeValue value;

  final int stop;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final ClipArtworkBinding? artwork;

  final String? nameGroup;

  const ShapeValueRow({
    super.key,
    this.nameGroup,
    required this.comp,
    required this.layer,
    required this.item,
    this.modifier,
    required this.value,
    this.stop = 0,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.artwork,
  });

  @override
  State<ShapeValueRow> createState() => _ShapeValueRowState();
}

class _ShapeValueRowState extends State<ShapeValueRow> {
  double? _staged;

  BridgeScalar get _scalar => switch (widget.modifier) {
        final m? => modifierScalarOf(m, widget.value),
        null => shapeScalarOf(widget.item!, widget.value, stop: widget.stop),
      };

  bool get _isColour => isColourValue(widget.value);

  /// What the stopwatch keys: a colour's red, green and blue together, the
  /// one number otherwise.
  List<BridgeScalar> get _scalars => _isColour && widget.item != null
      ? [
          for (final channel in const [0, 1, 2])
            shapeScalarOf(widget.item!, widget.value,
                stop: shapeSlot(widget.value, widget.stop, channel)),
        ]
      : [_scalar];

  BridgeShapeItem _with(BridgeShapeItem i, List<BridgeScalar> to) {
    if (!_isColour) {
      return shapeWithScalar(i, widget.value, to.first, stop: widget.stop);
    }
    if (to.length < 3) return i;
    final alpha = shapeColourOf(i, widget.value, stop: widget.stop)?.a ??
        const BridgeScalar.static_(1);
    return shapeWithColour(i, widget.value,
        BridgeColour(r: to[0], g: to[1], b: to[2], a: alpha),
        stop: widget.stop);
  }

  String get _rowKey =>
      'tl-shape-${widget.value.name}-${widget.modifier?.id ?? widget.item!.id}'
      '${isGradientStopValue(widget.value) ? '-${widget.stop}' : ''}';

  List<BridgeShapeEntry> _entriesWith(
          List<BridgeShapeEntry> entries, List<BridgeScalar> to) =>
      switch (widget.modifier) {
        final m? => entries.withModifier(
            m.id, (was) => modifierWith(was, value: widget.value, to: to.first)),
        null => entries.withItem(widget.item!.id, (was) => _with(was, to)),
      };

  List<double> _colourAt(BridgeRational time) => sampledColour(
          BridgeColour(
              r: _scalars[0],
              g: _scalars[1],
              b: _scalars[2],
              a: const BridgeScalar.static_(1)),
          time,
          widget.layer)
      .sublist(0, 3);

  /// The colour as it reads under the playhead. Picking one writes each keyed
  /// channel a key there and sets a still one, as an effect's colour does.
  Widget _swatch(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final playhead = widget.artwork?.playhead ?? ui.playheadFrame;
    final rgb = _scalars;
    Widget swatch() {
      final frame = playhead.value;
      final now = _colourAt(timeOfFrame(widget.comp, frame));
      final exact = PickedColour(now[0], now[1], now[2]);
      return ColourSwatchButton(
        key: ValueKey<String>(_rowKey),
        colour: exact.clipped,
        initial: exact,
        max: now.fold(1.0, math.max),
        // A shape's colours are scene-linear, so the picker counts in 0—1
        // rather than in bytes.
        linear: true,
        scale: ColourScale.unit,
        onPicked: (p) => _writeAll([
          for (final (channel, v) in [p.r, p.g, p.b].indexed)
            rgb[channel] is BridgeScalar_Static
                ? BridgeScalar.static_(v)
                : scalarWithValueAt(rgb[channel], v, widget.comp, frame),
        ]),
      );
    }

    if (rgb.every((s) => s is BridgeScalar_Static)) return swatch();
    return ValueListenableBuilder<int>(
      valueListenable: playhead,
      builder: (context, _, __) => swatch(),
    );
  }

  /// The trim's two ends are a per cent of the path's own length; its offset is
  /// degrees, because degrees go round; the dashes are lengths in layer pixels.
  bool get _isPath => widget.value == ShapeValue.path;

  (double, double, String) get _units => switch (widget.value) {
        ShapeValue.path ||
        ShapeValue.fillColour ||
        ShapeValue.gradientColour ||
        ShapeValue.gradientStopColour ||
        ShapeValue.strokeColour ||
        ShapeValue.strokeGradientColour ||
        ShapeValue.strokeGradientStopColour =>
          (0, 0, ''),
        ShapeValue.strokeWidth => (0, 1000, ' px'),
        ShapeValue.mitreLimit => (1, 100, ''),
        // A parametric shape's size and place in the art's own pixels, the
        // corners of a polygon or a star per cent of round.
        ShapeValue.shapeWidth ||
        ShapeValue.shapeHeight ||
        ShapeValue.outerRadius ||
        ShapeValue.innerRadius ||
        ShapeValue.roundness =>
          (0, 10000, ' px'),
        ShapeValue.shapePositionX ||
        ShapeValue.shapePositionY =>
          (-10000, 10000, ' px'),
        ShapeValue.points => (3, 100, ''),
        ShapeValue.shapeRotation => (-3600, 3600, '°'),
        ShapeValue.outerRoundness ||
        ShapeValue.innerRoundness =>
          (-1000, 1000, '%'),
        ShapeValue.opacity => (0, 100, '%'),
        // Out or in, in layer pixels.
        ShapeValue.offsetPath => (-1000, 1000, ' px'),
        // Where the ramp starts and ends, in the art's own coordinates.
        ShapeValue.gradientStartX ||
        ShapeValue.gradientStartY ||
        ShapeValue.gradientEndX ||
        ShapeValue.gradientEndY ||
        ShapeValue.strokeGradientStartX ||
        ShapeValue.strokeGradientStartY ||
        ShapeValue.strokeGradientEndX ||
        ShapeValue.strokeGradientEndY =>
          (-10000, 10000, ' px'),
        ShapeValue.gradientStartOpacity ||
        ShapeValue.gradientEndOpacity ||
        ShapeValue.gradientStopPosition ||
        ShapeValue.gradientStopOpacity ||
        ShapeValue.strokeGradientStartOpacity ||
        ShapeValue.strokeGradientEndOpacity ||
        ShapeValue.strokeGradientStopPosition ||
        ShapeValue.strokeGradientStopOpacity =>
          (0, 100, '%'),
        // Per cent of the radius off the start point, either way.
        ShapeValue.gradientHighlight ||
        ShapeValue.strokeGradientHighlight =>
          (-100, 100, '%'),
        ShapeValue.gradientHighlightAngle ||
        ShapeValue.strokeGradientHighlightAngle =>
          (-3600, 3600, '°'),
        ShapeValue.smoothAmount => (0, 1000, ' px'),
        ShapeValue.morphMix => (0, 100, ''),
        ShapeValue.morphOffset => (-3600, 3600, '°'),
        ShapeValue.twistAngle ||
        ShapeValue.twistRotation ||
        ShapeValue.twistAxis =>
          (-3600, 3600, '°'),
        ShapeValue.twistCentreX ||
        ShapeValue.twistCentreY =>
          (-10000, 10000, ' px'),
        // Pixels pushed out, or a per cent of the distance from the middle.
        ShapeValue.deformAmount => switch (widget.modifier?.kind) {
            BridgeShapeModifierKind_Deform(:final field0) when field0.mode == 1 =>
              (-1000, 1000, '%'),
            _ => (-1000, 1000, ' px'),
          },
        ShapeValue.deformScale => (1, 10000, ' px'),
        ShapeValue.deformEvolution => (-3600, 3600, '°'),
        ShapeValue.deformSeed => (0, 100000, ''),
        ShapeValue.deformDetail => (0.1, 100, ''),
        ShapeValue.trimStart || ShapeValue.trimEnd => (0, 100, '%'),
        ShapeValue.trimOffset => (-3600, 3600, '°'),
        ShapeValue.dash || ShapeValue.gap => (0, 1000, ' px'),
        ShapeValue.dashOffset => (-1000, 1000, ' px'),
        ShapeValue.taperStart ||
        ShapeValue.taperEnd ||
        ShapeValue.taperStartLength ||
        ShapeValue.taperEndLength ||
        ShapeValue.taperEase ||
        ShapeValue.capRoundness =>
          (0, 100, '%'),
        // The repeater: the count and which copy the original is are whole
        // things, and the step is read in the units the layer's own transform
        // is — pixels, degrees, per cent.
        ShapeValue.repeatCopies => (1, maxShapeCopies, ''),
        ShapeValue.repeatOffset => (-maxShapeCopies, maxShapeCopies, ''),
        ShapeValue.repeatAnchorX ||
        ShapeValue.repeatAnchorY ||
        ShapeValue.repeatPositionX ||
        ShapeValue.repeatPositionY =>
          (-10000, 10000, ' px'),
        ShapeValue.repeatRotation => (-3600, 3600, '°'),
        ShapeValue.repeatScale => (-1000, 1000, '%'),
        ShapeValue.repeatStartOpacity || ShapeValue.repeatEndOpacity => (
            0,
            100,
            '%'
          ),
      };
  double get _min => _units.$1;
  double get _max => _units.$2;
  String get _suffix => _units.$3;

  void _write(BridgeScalar v) => _writeAll([v]);

  void _apply(List<BridgeScalar> v) {
    final artwork = widget.artwork;
    // Not a shape edit: a keyed path is carried through untouched.
    void write(LayerReference layer) =>
        layer.setShapeContents(contents: _entriesWith(layer.getShapeContents(), v), at: null);
    if (artwork == null) {
      write(widget.layer);
    } else {
      artwork.editShapeContents((contents) => _entriesWith(contents, v));
    }
  }

  void _writeAll(List<BridgeScalar> v) {
    setState(() => _staged = null);
    try {
      _apply(v);
      widget.onChanged();
    } catch (_) {
    }
  }

  void _commitStatic(num v) => _write(BridgeScalar.static_(v.toDouble()));

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final artwork = widget.artwork;
    final keys = KeyframeControlsFrb(
      scalars: _scalars,
      onWrite: _writeAll,
      comp: widget.comp,
      onSeek: widget.onSeek,
      rowKey: artwork?.keyOf(_rowKey) ?? _rowKey,
      playheadOverride: artwork?.playhead,
      steps: artwork?.canSeek ?? true,
      navigatorApart: true,
      valuesAt: _scalars.length == 3 &&
              !_scalars.any((s) => s is BridgeScalar_Expression)
          ? _colourAt
          : null,
      blended: _scalars.length == 3,
    );
    final pathKeys = !_isPath
        ? null
        : PathKeyframesFrb(
            keys: widget.item!.pathKeys,
            rowKey: _rowKey,
            onToggleKey: (time) => _editPath((layer, id) =>
                layer.toggleShapePathKey(id: id, time: time)),
            onClear: (time) => _editPath((layer, id) =>
                layer.clearShapePathKeys(id: id, time: time)),
            comp: widget.comp,
            playheadOverride: artwork?.playhead,
            onSeek: widget.onSeek,
            onChanged: widget.onChanged,
            navigatorApart: true,
          );
    final RowKeys lead = pathKeys ?? keys;
    final control = switch (widget.item) {
      final item? when widget.modifier == null && artwork == null => shapeControlRow(
          widget.layer.internallayerId, item.id, widget.value),
      _ => null,
    };
    final reacts = _isPath || artwork != null || isGradientStopValue(widget.value)
        ? null
        : shapePort(widget.modifier?.id ?? widget.item!.id, widget.value);
    final row = Row(
      children: [
        pathKeys ?? keys,
        const SizedBox(width: 4),
        Expanded(
          child: Row(children: [
            propertyLabel(t, widget.nameGroup, Text(
                  t.propertyCase(
                      shapeValueLabel(widget.value, stop: widget.stop)),
                  style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis)),
            ControlMark(control),
            if (reacts != null)
              ReactionMark(
                key: ValueKey<String>('$_rowKey-reacts'),
                layer: widget.layer,
                effect: shapesSubject(),
                params: [reacts],
              ),
          ]),
        ),
        if (lead.trailingNavigator case final nav?) nav,
        SizedBox(
          width: widget.valueColumn.width,
          child: Align(
            alignment: Alignment.centerLeft,
            child: _isPath
                ? widget.item!.pathExpression == null
                    ? const SizedBox.shrink()
                    : ContentExpression(
                        artwork: artwork,
                        comp: widget.comp,
                        layer: widget.layer,
                        item: widget.item,
                        expression: widget.item!.pathExpression,
                        onChanged: widget.onChanged,
                      )
                : _isColour
                    ? _swatch(context)
                    : SizedBox(width: 72, child: _field()),
          ),
        ),
        SizedBox(width: widget.valueColumn.rightInset),
      ],
    );
    if (_isPath) {
      final item = widget.item!;
      final expression = item.pathExpression;
      void edit() => editContentExpression(context, widget.comp, widget.layer,
          expression, widget.onChanged, item: item, artwork: artwork);
      return ParamRowMenu(
        menu: ParamMenu(
          keys: pathKeys,
          setExpression: expression == null ? edit : null,
          editExpression: expression != null ? edit : null,
          removeExpression: expression == null ? null : () {
            final frame = artwork?.playhead.value ?? context.read<LumitUiState>().playheadFrame.value;
            final time = timeOfFrame(widget.comp, frame);
            if (artwork == null) {
              widget.layer.setShapePathExpression(id: item.id, time: time);
            } else {
              artwork.editToolItem(item.id, (layer, id) =>
                  layer.setShapePathExpression(id: id, time: time));
            }
            widget.onChanged();
          },
        ),
        child: row,
      );
    }
    return ParamRowMenu(
        menu: scalarRowMenu(context, keys,
            drive: reacts == null
                ? null
                : DriveRow(
                    layer: widget.layer,
                    subject: shapesSubject(),
                    colour: _isColour,
                    moves: [('', [reacts])]),
            control: control == null ? null : ControlRow(widget.comp, control)),
        child: row);
  }

  void _editPath(void Function(LayerReference, UuidValue) write) {
    final artwork = widget.artwork;
    final id = widget.item!.id;
    if (artwork == null) {
      write(widget.layer, id);
    } else {
      artwork.editShapeEntry(id, write);
    }
  }

  Widget _field() {
    final key = ValueKey<String>(_rowKey);
    final scalar = _scalar;
    if (scalar is BridgeScalar_Expression) {
      return contentExpressionField(scalar,
          layer: widget.layer,
          comp: widget.comp,
          frame: widget.playheadFrame,
          onWrite: _write);
    }
    if (scalar is! BridgeScalar_Keyframed) {
      final stored =
          _staged ?? (scalar is BridgeScalar_Static ? scalar.field0 : 0.0);
      return DragValueField(
        key: key,
        value: stored,
        min: _min,
        max: _max,
        decimals: 1,
        suffix: _suffix,
        onChanged: _commitStatic,
        onChangeLive: (v) => setState(() => _staged = v.toDouble()),
        onChangeEnd: _commitStatic,
          onStage: (v) => _apply([BridgeScalar.static_(v.toDouble())]),
        onDragCancel: () => setState(() => _staged = null),
      );
    }
    return PlayheadKeyedField(
      fieldKey: key,
      scalar: scalar,
      comp: widget.comp,
      min: _min,
      max: _max,
      suffix: _suffix,
      playheadOverride: widget.artwork?.playhead,
      onWrite: _write,
    );
  }
}

/// A shape item's gradient choice and its ramp, and the other choices an item
/// has, or a deform entry's Displace or Scale. None of them is a number, so
/// this row carries a dropdown or the ramp where the others carry a value
/// field, and no stopwatch, because none of them keys.
class ShapePaintRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;

  final BridgeShapeItem? _item;
  final BridgeShapeModifier? modifier;
  final ShapePaint which;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  const ShapePaintRow({super.key, 
    required this.layer,
    required BridgeShapeItem? item,
    this.modifier,
    required this.which,
    required this.valueColumn,
    required this.onChanged,
    this.artwork,
  }) : _item = item;

  /// The item, on the rows that are an item's. The deform choice is the one
  /// that is not, and never reads this.
  BridgeShapeItem get item => _item!;

  /// Whether the row is the outline's ramp rather than the fill's.
  bool get _outline =>
      which == ShapePaint.strokeGradient ||
      which == ShapePaint.strokeGradientStops ||
      which == ShapePaint.strokeGradientMixing;

  /// [i] as the ramp's code reads it: on the outline's rows, with the
  /// outline's paint where the fill's is.
  BridgeShapeItem _view(BridgeShapeItem i) =>
      _outline ? shapeOutlineAsFill(i) : i;

  /// [i] with [change] made to the row's ramp.
  BridgeShapeItem _onRamp(
          BridgeShapeItem i, BridgeShapeItem Function(BridgeShapeItem) change) =>
      _outline ? shapeOutlineFrom(i, change(_view(i))) : change(i);

  /// The whole list back with this item changed, which is how every shape
  /// edit is written, so this is one op and one undo step.
  void _write(BridgeShapeItem Function(BridgeShapeItem) change) =>
      writeShapeEntries(
          layer, onChanged, (entries) => entries.withItem(item.id, change),
          artwork: artwork);

  /// The far end of the ramp before anybody has picked one: black, which is
  /// what the engine draws for a gradient with no second colour.
  static const _defaultEnd = BridgeColourRgba(r: 0, g: 0, b: 0, a: 1);

  /// Where a ramp nobody has aimed should start and end: down the art's own
  /// box for a linear one, out from its middle for a radial or angle one. A
  /// gradient that read as one flat colour the moment it was switched on would
  /// look broken rather than unaimed.
  BridgeShapeItem _aimed(BridgeShapeItem i, int kind) {
    final aimed = i.gradientStartX != const BridgeScalar.static_(0) ||
        i.gradientEndX != const BridgeScalar.static_(0) ||
        i.gradientStartY != const BridgeScalar.static_(0) ||
        i.gradientEndY != const BridgeScalar.static_(0);
    if (kind == 0 || aimed) return shapeItemWith(i, gradient: kind);
    final box = shapeContentsRect(
        [BridgeShapeEntry(depth: 0, kind: BridgeShapeEntryKind.item(i))]);
    if (box == null) return shapeItemWith(i, gradient: kind);
    final (start, end) = kind == 2 || kind == 4
        ? (box.center, Offset(box.right, box.center.dy))
        : (Offset(box.center.dx, box.top), Offset(box.center.dx, box.bottom));
    return shapeItemWith(
      i,
      gradient: kind,
      gradientStartX: BridgeScalar.static_(start.dx),
      gradientStartY: BridgeScalar.static_(start.dy),
      gradientEndX: BridgeScalar.static_(end.dx),
      gradientEndY: BridgeScalar.static_(end.dy),
    );
  }

  BridgeRational? _time(LumitUiState ui) {
    if (artwork case final artwork?) {
      return timeOfFrame(artwork.source, artwork.playhead.value);
    }
    final comp = ui.selectedComp;
    return comp == null ? null : ui.timeOn(layer, comp);
  }

  double _now(BridgeScalar scalar, LumitUiState ui) {
    if (scalar is BridgeScalar_Static) return scalar.field0;
    final time = _time(ui);
    if (time == null) return 100;
    return sampledScalar(scalar, time, on: layer);
  }

  /// One of the gradient's colours as it reads under the playhead.
  BridgeColourRgba _nowColour(BridgeColour? c, LumitUiState ui) {
    if (c == null) return _defaultEnd;
    final time = _time(ui);
    final v = time == null
        ? [_now(c.r, ui), _now(c.g, ui), _now(c.b, ui), _now(c.a, ui)]
        : sampledColour(c, time, layer);
    return BridgeColourRgba(r: v[0], g: v[1], b: v[2], a: v[3]);
  }

  GradientRamp _rampOf(BridgeShapeItem i, LumitUiState ui) => GradientRamp(
        startColour: _nowColour(i.fill, ui),
        startOpacity: _now(i.gradientStartOpacity, ui),
        endColour: _nowColour(i.gradientColour, ui),
        endOpacity: _now(i.gradientEndOpacity, ui),
        between: [
          for (final s in i.gradientStops)
            RampStop(
              stored: s,
              position: _now(s.position, ui),
              colour: _nowColour(s.colour, ui),
              opacity: _now(s.opacity, ui),
            ),
        ],
      );

  /// [was] holding [to] now. A keyed number takes a key at the playhead, and
  /// one an expression drives is left to the expression.
  BridgeScalar _held(BridgeScalar was, double to, LumitUiState ui,
      {double? from, double within = 0.05}) {
    if (was is BridgeScalar_Static) return BridgeScalar.static_(to);
    final comp = artwork?.source ?? ui.selectedComp;
    if (was is! BridgeScalar_Keyframed || comp == null) return was;
    if (((from ?? _now(was, ui)) - to).abs() < within) return was;
    return artwork == null
        ? scalarWithValueAt(
            was, to, onClock(comp, layer), ui.playheadFrame.value)
        : scalarWithValueAt(was, to, comp, artwork!.playhead.value);
  }

  /// [was] holding [to] now, channel by channel as [_held] holds a number.
  /// The alpha is left as it is: the ramp's opacities fade it.
  BridgeColour _heldColour(
      BridgeColour? was, BridgeColourRgba to, LumitUiState ui,
      [BridgeColourRgba? from]) {
    if (was == null) return stillColour(to);
    final now = from ?? _nowColour(was, ui);
    return BridgeColour(
        r: _held(was.r, to.r, ui, from: now.r, within: 1e-4),
        g: _held(was.g, to.g, ui, from: now.g, within: 1e-4),
        b: _held(was.b, to.b, ui, from: now.b, within: 1e-4),
        a: was.a);
  }

  /// [i] with the editor's ramp written into it.
  BridgeShapeItem _withRamp(
          BridgeShapeItem i, GradientRamp ramp, LumitUiState ui) =>
      shapeItemWith(
        i,
        fill: _heldColour(
            i.fill, ramp.startColour, ui, ramp.was?.startColour),
        gradientColour: _heldColour(
            i.gradientColour, ramp.endColour, ui, ramp.was?.endColour),
        gradientStartOpacity: _held(
            i.gradientStartOpacity, ramp.startOpacity, ui,
            from: ramp.was?.startOpacity),
        gradientEndOpacity: _held(i.gradientEndOpacity, ramp.endOpacity, ui,
            from: ramp.was?.endOpacity),
        gradientStops: [
          for (final s in ramp.between)
            switch (s.stored) {
              final was? => BridgeGradientStop(
                  position:
                      _held(was.position, s.position, ui, from: s.was?.position),
                  colour: _heldColour(was.colour, s.colour, ui, s.was?.colour),
                  opacity:
                      _held(was.opacity, s.opacity, ui, from: s.was?.opacity),
                ),
              null => BridgeGradientStop(
                  position: BridgeScalar.static_(s.position),
                  colour: stillColour(s.colour),
                  opacity: BridgeScalar.static_(s.opacity),
                ),
            },
        ],
      );

  /// The ramp on the row. It follows the playhead only where one of the
  /// gradient's numbers is keyed, as a still one has nothing to follow.
  Widget _rampChip(BuildContext context, String key) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final view = _view(item);
    Widget chip() => RampChip(
          key: ValueKey<String>(key),
          ramp: _rampOf(view, ui),
          onOpen: (at, live) => _editStops(context, at, live),
        );
    final fill = view.fill;
    final end = view.gradientColour;
    final still = [
      if (fill != null) ...[fill.r, fill.g, fill.b],
      if (end != null) ...[end.r, end.g, end.b],
      view.gradientStartOpacity,
      view.gradientEndOpacity,
      for (final s in view.gradientStops)
        ...[s.position, s.colour.r, s.colour.g, s.colour.b, s.opacity],
    ].every((s) => s is BridgeScalar_Static);
    if (still) return chip();
    return ValueListenableBuilder<int>(
      valueListenable: artwork?.playhead ?? ui.playheadFrame,
      builder: (context, _, __) => chip(),
    );
  }

  /// Open the gradient editor under the ramp. A drag in it previews, and
  /// letting go writes the whole list back as one step.
  void _editStops(
      BuildContext context, Offset at, ValueListenable<GradientRamp> live) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final tick = StagedEdit();
    void write(GradientRamp ramp) {
      List<BridgeShapeEntry> change(List<BridgeShapeEntry> entries) =>
          entries.withItem(item.id,
              (other) => _onRamp(other, (v) => _withRamp(v, ramp, ui)));
      if (artwork case final artwork?) {
        artwork.editShapeContents(change);
      } else {
        layer.setShapeContents(
            contents: change(layer.getShapeContents()), at: null);
      }
    }

    showGradientStopsPopover(
      context: context,
      position: at,
      live: live,
      onCancel: tick.cancel,
      onPreview: (ramp) => tick.tick(
          ProjectReference(internalid: layer.internalprojectId),
          () => write(ramp)),
      onCommit: (ramp) {
        try {
          write(ramp);
          onChanged();
        } catch (_) {
        }
        tick.cancel();
      },
    ).whenComplete(tick.cancel);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final key = 'tl-shape-${which.name}-${modifier?.id ?? item.id}';
    return Row(
      children: [
        // The width the stopwatch and its gap take on every other row, so the
        // labels line up down the fold.
        const SizedBox(width: 24),
        Expanded(
          child: Text(t.propertyCase(shapePaintLabel(which)),
              style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis),
        ),
        SizedBox(
          width: valueColumn.width,
          child: Align(
            alignment: Alignment.centerLeft,
            child: switch (which) {
              ShapePaint.combine => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: item.combine <= 4 ? item.combine : 0,
                    options: const [0, 1, 2, 3, 4],
                    label: (k) => switch (k) {
                      1 => l10n.shapeCombineUnion,
                      2 => l10n.shapeCombineSubtract,
                      3 => l10n.shapeCombineIntersect,
                      4 => l10n.shapeCombineExclude,
                      _ => l10n.shapeCombineApart,
                    },
                    onChanged: (k) => _write((i) => shapeItemWith(i, combine: k)),
                  ),
                ),
              ShapePaint.gradient => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: const [1, 2, 4].contains(item.gradient)
                        ? item.gradient
                        : 0,
                    options: const [0, 1, 2, 4],
                    label: (k) => switch (k) {
                      1 => l10n.shapeGradientLinear,
                      2 => l10n.shapeGradientRadial,
                      4 => l10n.shapeGradientAngle,
                      _ => l10n.shapeGradientFlat,
                    },
                    onChanged: (k) => _write((i) => _aimed(i, k)),
                  ),
                ),
              // The outline's, with along the path, which only a line has.
              ShapePaint.strokeGradient => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: switch (item.strokeGradient?.kind) {
                      final k? when k >= 1 && k <= 4 => k,
                      _ => 0,
                    },
                    options: const [0, 1, 2, 4, 3],
                    label: (k) => switch (k) {
                      1 => l10n.shapeGradientLinear,
                      2 => l10n.shapeGradientRadial,
                      3 => l10n.shapeGradientAlong,
                      4 => l10n.shapeGradientAngle,
                      _ => l10n.shapeGradientFlat,
                    },
                    onChanged: (k) {
                      // Flat on an outline with no ramp is what it already is.
                      if (k == 0 && item.strokeGradient == null) return;
                      _write((i) => _onRamp(i, (v) => _aimed(v, k)));
                    },
                  ),
                ),
              ShapePaint.gradientStops ||
              ShapePaint.strokeGradientStops =>
                _rampChip(context, key),
              ShapePaint.gradientMixing ||
              ShapePaint.strokeGradientMixing =>
                SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: _view(item).gradientMixing.clamp(0, 3),
                    options: const [0, 1, 2, 3],
                    label: (k) => switch (k) {
                      1 => l10n.fxOklab,
                      2 => l10n.fxOklch,
                      3 => l10n.fxRgb,
                      _ => l10n.fxProject,
                    },
                    onChanged: (k) => _write((i) =>
                        _onRamp(i, (v) => shapeItemWith(v, gradientMixing: k))),
                  ),
                ),
              ShapePaint.deformMode => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: switch (modifier?.kind) {
                      BridgeShapeModifierKind_Deform(:final field0)
                          when field0.mode == 1 =>
                        1,
                      _ => 0,
                    },
                    options: const [0, 1],
                    label: (k) => k == 1
                        ? l10n.shapeDeformModeScale
                        : l10n.shapeDeformModeDisplace,
                    onChanged: (k) => writeShapeEntries(
                        layer,
                        onChanged,
                        (entries) => entries.withModifier(modifier!.id,
                            (m) => modifierWith(m, deformMode: k)),
                        artwork: artwork),
                  ),
                ),
              ShapePaint.taperScope => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: item.taper?.scope == 1 ? 1 : 0,
                    options: const [0, 1],
                    label: (k) => k == 1
                        ? l10n.shapeTaperScopeWhole
                        : l10n.shapeTaperScopeEach,
                    onChanged: (k) =>
                        _write((i) => shapeItemWith(i, taperScope: k)),
                  ),
                ),
              ShapePaint.lineCap => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: item.strokeEnds?.cap ?? 0,
                    options: const [1, 0, 2],
                    label: (k) => switch (k) {
                      1 => l10n.shapeLineCapButt,
                      2 => l10n.shapeLineCapSquare,
                      _ => l10n.shapeLineRound,
                    },
                    onChanged: (k) =>
                        _write((i) => shapeItemWith(i, lineCap: k)),
                  ),
                ),
              ShapePaint.lineJoin => SizedBox(
                  width: 96,
                  child: BareDropdown<int>(
                    key: ValueKey<String>(key),
                    value: item.strokeEnds?.join ?? 0,
                    options: const [1, 0, 2],
                    label: (k) => switch (k) {
                      1 => l10n.shapeLineJoinMitre,
                      2 => l10n.shapeLineJoinBevel,
                      _ => l10n.shapeLineRound,
                    },
                    onChanged: (k) =>
                        _write((i) => shapeItemWith(i, lineJoin: k)),
                  ),
                ),
            },
          ),
        ),
        SizedBox(width: valueColumn.rightInset),
      ],
    );
  }
}

List<Widget> globalAddRows(
        VoidCallback dismiss, LayerReference layer, VoidCallback onChanged,
        {ClipArtworkBinding? artwork}) =>
    [
      for (final add in ShapeAdd.values)
        if (!isItemAdd(add) && add != ShapeAdd.group)
          MenuRow(
            key: ValueKey<String>('tl-shape-global-add-${add.name}'),
            onPressed: () {
              dismiss();
              writeShapeEntries(
                  layer, onChanged, (e) => addedGlobally(e, add), artwork: artwork);
            },
            child: Text(shapeAddLabel(add)),
          ),
    ];

/// One of a text animator's selector choices in the Timeline: the same
/// control as in the Effect controls panel, in the value column, so the
/// selector reads whole in both places.
class AnimatorSettingRow extends StatelessWidget {
  final LayerReference layer;
  final int index;
  final BridgeTextAnimator animator;
  final AnimatorSetting setting;

  /// Which of the animator's selectors the choice is on.
  final int selector;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  final VoidCallback? onLabelTap;
  final ClipArtworkBinding? artwork;

  const AnimatorSettingRow({
    super.key,
    required this.layer,
    required this.index,
    required this.animator,
    required this.setting,
    this.selector = 0,
    required this.valueColumn,
    required this.onChanged,
    this.onLabelTap,
    this.artwork,
  });

  void _put(BridgeRangeSelector next) {
    try {
      final updated = animatorWithSelectorAt(animator, selector, next);
      if (artwork case final clip?) {
        clip.edit((content) => writeTextAnimator(content, index, updated));
      } else {
        writeTextAnimator(layer, index, updated);
      }
      onChanged();
    } catch (_) {
    }
  }

  String get _tag => selector == 0 ? '$index' : '$index-s$selector';

  String get _label => animatorSettingLabel(setting);

  Widget _control(BuildContext context) => animatorSettingControl(
        context,
        layer: layer,
        index: index,
        s: selectorAt(animator, selector),
        k: selector,
        setting: setting,
        put: _put,
        keyName: 'tl-anim-$_tag-${setting.name}',
        dense: true,
      );

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return Row(
      children: [
        // Where a keyed row's stopwatch stands, so the names line up.
        const SizedBox(width: iconSize + 8),
        Expanded(
          child: GestureDetector(
            key: ValueKey<String>('tl-anim-$_tag-${setting.name}-label'),
            behavior: HitTestBehavior.opaque,
            onTap: onLabelTap,
            child: Text(t.propertyCase(_label),
                style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis),
          ),
        ),
        SizedBox(
          width: valueColumn.width,
          child: Align(
            alignment: Alignment.centerLeft,
            child: SizedBox(width: 130, child: _control(context)),
          ),
        ),
        SizedBox(width: valueColumn.rightInset),
      ],
    );
  }
}

/// An animator's Link to (another animator whose selection it takes) or its
/// Link offset, on the Timeline as in the Effect controls panel.
class AnimatorLinkRow extends StatelessWidget {
  final LayerReference layer;
  final int index;
  final BridgeTextAnimator animator;

  /// The layer's other animators, by name: what Link to offers.
  final List<String> others;

  /// The offset row rather than the choice.
  final bool offset;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;
  final VoidCallback? onLabelTap;
  final ClipArtworkBinding? artwork;

  const AnimatorLinkRow({
    super.key,
    required this.layer,
    required this.index,
    required this.animator,
    required this.others,
    required this.offset,
    required this.valueColumn,
    required this.onChanged,
    this.onLabelTap,
    this.artwork,
  });

  void _put(BridgeTextAnimator next) {
    try {
      if (artwork case final clip?) {
        clip.edit((content) => writeTextAnimator(content, index, next));
      } else {
        writeTextAnimator(layer, index, next);
      }
      onChanged();
    } catch (_) {
      // The animator or its layer went away between the draw and the click.
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final a = animator;
    final name = offset ? 'link-offset' : 'link';
    final control = offset
        ? DragValueField(
            key: ValueKey<String>('tl-anim-$index-$name'),
            value: a.followOffset,
            min: -60,
            max: 60,
            decimals: 2,
            speed: 0.01,
            suffix: ' s',
            resetTo: 0,
            onChanged: (v) => _put(animatorWith(a, followOffset: v.toDouble())),
          )
        : BareDropdown<String?>(
            key: ValueKey<String>('tl-anim-$index-$name'),
            value: a.follow,
            options: [
              null,
              ...others.toSet(),
              if (a.follow != null && !others.contains(a.follow)) a.follow,
            ],
            label: (n) => n ?? l10n.none,
            onChanged: (n) => _put(n == null
                ? animatorWith(a, clearFollow: true)
                : animatorWith(a, follow: n)),
          );
    return Row(
      children: [
        const SizedBox(width: iconSize + 8),
        Expanded(
          child: GestureDetector(
            key: ValueKey<String>('tl-anim-$index-$name-label'),
            behavior: HitTestBehavior.opaque,
            onTap: onLabelTap,
            child: Text(
                t.propertyCase(offset
                    ? l10n.textAnimatorLinkOffset
                    : l10n.textAnimatorLink),
                style: t.body.copyWith(color: t.textMuted),
                overflow: TextOverflow.ellipsis),
          ),
        ),
        SizedBox(
          width: valueColumn.width,
          child: Align(
            alignment: Alignment.centerLeft,
            child: SizedBox(width: 130, child: control),
          ),
        ),
        SizedBox(width: valueColumn.rightInset),
      ],
    );
  }
}
