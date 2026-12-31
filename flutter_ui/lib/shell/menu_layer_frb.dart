// The Layer menu's rows.
//
// In plain terms: none of this decides anything. Each row reads what a layer
// currently holds out of the Dart read model and writes the changed thing back
// through the layer's own handle — the same calls the Timeline's cells make.
// The menu is a second door onto them, and that is the point: a command with
// one route is a command that disappears the day something intercepts that
// route.
//
// **Every row acts on the whole selection**, on each layer that can perform
// it, as one undo step. A row whose command needs something that is not
// there — no mask picked, no layer above to gate with — greys out rather
// than failing when pressed.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart'
    show FootageReference;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/orient.dart' show BridgeOrient;
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:uuid/uuid.dart';

import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../panels/keyframe_controls_frb.dart'
    show scalarWithValueAt, scaledScalar;
import '../panels/effect_param_row_frb.dart' show offeredStyles;
import '../panels/grade_actions.dart';
import '../state/grade_engine.dart' show GradeNodeKind;
import '../state/grade_target.dart' show colourWarperName;
import '../panels/graph_maths.dart' show rationalSeconds, evaluateKeys, evaluateScalar;
import '../panels/layer_fit.dart';
import '../panels/picture_crop.dart';
import '../state/layer_bounds.dart' show captionGeometry;
import '../state/layer_edits.dart' show reportEditFailure;
import '../panels/layer_fold_frb.dart';
import '../panels/light_rows_frb.dart'
    show LayerSetting, layerSettings, orientChoices, orientLabel;
import '../panels/shape_entries.dart';
import '../panels/timeline_mask_rows_frb.dart'
    show sayIfLocked, maskModeLabel, maskWith, selectedMaskGroups;
import '../panels/transform_rows_frb.dart'
    show TransformSection, hasThreeDSwitch, read, transformGroups,
        writeTransforms;
import 'camera_settings_dialog.dart';
import 'model_settings_dialog.dart';
import 'layer_settings_frb.dart';
import 'light_settings_dialog.dart';
import 'menu_bar_frb.dart' show MenuEntry, PickListEntry;
import 'number_dialog_frb.dart';
import 'settings_window_frb.dart' show showSettingsWindowFrb;
import 'package:lumit_flutter/state/group_clock.dart';

/// The engine's blend-mode names, read once and held.
///
/// `listBlendModes` is a table of constants, but it is still a bridge call, and
/// the menu tree is rebuilt whenever the selection changes — the same reason
/// the Timeline's own dropdown caches it (the rule about rebuild paths).
List<String>? _blendModes;

List<String> blendModeNames() => _blendModes ??= listBlendModes();

/// What [scalar] reads at [seconds] — the number a dialogue opens showing.
///
/// The same three cases `GraphChannel.valueAt` answers: a static value is
/// itself, a curve is sampled, and an expression computes engine-side and so
/// has nothing to seed a well with.
double scalarValueAt(BridgeScalar scalar, double seconds) => switch (scalar) {
      BridgeScalar_Static(:final field0) => field0,
      BridgeScalar_Keyframed(:final field0) => evaluateKeys(field0, seconds),
      BridgeScalar_Layered() => evaluateScalar(scalar,seconds),
      BridgeScalar_Expression() => 0,
    };

/// The selected layers, paired with what the read model says they hold.
///
/// Everything below draws from this rather than from `getInfo()` per row: the
/// model is one bridge call for the whole comp, already made, and a menu that
/// asked the engine per row per rebuild is the cost the rebuild-path rule
/// exists to remove.
List<BridgeLayerEntry> selectedEntries(LumitUiState ui) {
  final ids = {
    for (final layer in ui.selectedLayers.value) layer.internallayerId,
  };
  if (ids.isEmpty) return const [];
  return [
    for (final entry in ui.model.layers)
      if (ids.contains(entry.layer.internallayerId)) entry,
  ];
}

/// Run [body] over every selected layer as **one** undo step, then redraw.
/// Null — so the row greys out — with nothing selected.
///
/// A layer that refuses is skipped rather than taking the interface down: a
/// command invoked on a mixed selection does what it can and says nothing,
/// which is what "on all of them that can" means.
VoidCallback? onSelection(
  LumitState app,
  LumitUiState ui,
  void Function(BridgeLayerEntry) body, {
  bool Function(BridgeLayerEntry)? when,
  String? name,
  bool parentsFirst = false,
  List<BridgeLayerEntry>? selected,
}) {
  final entries = [
    for (final entry in selected ?? selectedEntries(ui))
      if (when == null || when(entry)) entry,
  ];
  if (entries.isEmpty) return null;
  if (parentsFirst && entries.length > 1) {
    return _inParentOrder(app, ui, entries, body);
  }
  return () {
    asOneUndoStep(app.project, () {
      for (final entry in entries) {
        try {
          body(entry);
        } catch (_) {
          // The layer went away between the draw and the click, or refused
          // this particular command. The rest of the selection still runs.
        }
      }
    }, name: name);
    app.notifyDocumentChanged();
  };
}

VoidCallback _inParentOrder(LumitState app, LumitUiState ui,
    List<BridgeLayerEntry> entries, void Function(BridgeLayerEntry) body) {
  return () {
    final parentOf = {
      for (final entry in ui.model.heldLayers)
        entry.layer.internallayerId: entry.info.parent
    };
    int depth(BridgeLayerEntry entry) {
      final seen = {entry.layer.internallayerId};
      for (var up = entry.info.parent; up != null && seen.add(up);) {
        up = parentOf[up];
      }
      return seen.length;
    }

    asOneUndoStep(app.project, () {
      var held = _reread(ui);
      final written = <UuidValue>{};
      for (final entry in [...entries]
        ..sort((a, b) => depth(a).compareTo(depth(b)))) {
        final id = entry.layer.internallayerId;
        if (written.isNotEmpty && _readsOthers(id, held, written)) {
          held = _reread(ui);
          written.clear();
        }
        final now = held[id];
        if (now == null) continue;
        written.add(id);
        try {
          body(now);
        } catch (_) {
          // The layer went away or refused. The rest still run.
        }
      }
    });
    app.notifyDocumentChanged();
  };
}

Map<UuidValue, BridgeLayerEntry> _reread(LumitUiState ui) {
  ui.model.refresh();
  return {
    for (final entry in ui.model.heldLayers) entry.layer.internallayerId: entry,
  };
}

bool _readsOthers(UuidValue id, Map<UuidValue, BridgeLayerEntry> held,
    Set<UuidValue> written) {
  final seen = <UuidValue>{};
  for (UuidValue? up = id; up != null && seen.add(up);) {
    final entry = held[up];
    if (entry == null) return false;
    final tf = entry.info.transform;
    if (written.contains(up) ||
        entry.info.kind == BridgeLayerKind.text ||
        entry.info.kind == BridgeLayerKind.camera ||
        tf.orient != BridgeOrient.off ||
        BridgeTransformProp.values
            .any((prop) => read(tf, prop) is BridgeScalar_Expression)) {
      return true;
    }
    up = entry.info.parent;
  }
  return false;
}

/// The mask a Timeline row has picked, with the layer it sits on — or null
/// when no mask row is selected.
///
/// The Timeline publishes its picked property paths (`selectedProperties`) and
/// a mask's rows live under `<layer>/masks/<id>`, so "which mask do these
/// commands mean" is already answered without the menu inventing a selection of
/// its own.
({LayerReference layer, BridgeMask mask})? pickedMask(LumitUiState ui) {
  for (final (layer, masks) in selectedMaskGroups(ui, ui.selectedProperties.value, includeValues: true)) {
    return (layer: layer, mask: masks.first);
  }
  return null;
}

({LayerReference layer, BridgeShapeItem item})? pickedShape(LumitUiState ui) {
  for (final path in ui.selectedProperties.value) {
    final layerId = layerIdOfPath(path);
    if (layerId == null) continue;
    final prefix = '${contentsPath(layerId)}/';
    if (!path.startsWith(prefix)) continue;
    final id = path.substring(prefix.length).split('/').first;
    for (final entry in ui.model.layers) {
      if (entry.layer.internallayerId.toString() != layerId) continue;
      for (final item in entry.info.shapeContents.items) {
        if (item.id.toString() == id) return (layer: entry.layer, item: item);
      }
    }
  }
  return null;
}

/// Every mask the Mask rows act on, with the layer each is on: the masks
/// picked by their own rows, the set Cut and Delete take, or else the one
/// whose value row is picked.
List<({LayerReference layer, BridgeMask mask})> pickedMaskSet(
    LumitUiState ui) {
  final own = [
    for (final (layer, masks) in selectedMaskGroups(ui, ui.selectedProperties.value))
      for (final mask in masks) (layer: layer, mask: mask),
  ];
  if (own.isNotEmpty) return own;
  final one = pickedMask(ui);
  return one == null ? const [] : [one];
}

/// Layer ▸ Mask: what to do to the picked masks, every one of them, as one
/// undo step.
///
/// Every row is dead, and the whole submenu greys, until a mask row is
/// selected in the Timeline, because "the mask" is otherwise a guess. A mode
/// is ticked when every picked mask has it.
List<MenuEntry> maskRows(BuildContext context, LumitState app, LumitUiState ui) {
  final picked = pickedMaskSet(ui);
  final none = picked.isEmpty;

  void writeAll(
      BridgeMask? Function(BridgeMask mask, LayerReference layer) change) {
    final writes = [
      for (final p in pickedMaskSet(ui))
        if (change(p.mask, p.layer) case final next?) (p.layer, next),
    ];
    if (writes.isEmpty) return;
    final refused = <LayerReference>[];
    asOneUndoStep(app.project, () {
      for (final (layer, next) in writes) {
        try {
          layer.setMask(mask: next);
        } catch (_) {
          refused.add(layer);
        }
      }
    });
    sayIfLocked(app, ui, refused);
    app.notifyDocumentChanged();
  }

  Future<void> ask({
    required String title,
    required BridgeScalar Function(BridgeMask) current,
    required double max,
    required BridgeMask Function(BridgeMask, BridgeScalar) put,
  }) async {
    final comp = ui.selectedComp;
    if (none || comp == null) return;
    final asked = await askNumberFrb(
      context: context,
      title: title,
      value: scalarValueAt(current(picked.first.mask),
          rationalSeconds(ui.timeOn(picked.first.layer, comp))),
      min: 0,
      max: max,
    );
    if (asked == null) return;
    writeAll((m, layer) => put(
        m, scalarWithValueAt(current(m), asked, onClock(comp, layer), ui.playheadFrame.value)));
  }

  return [
    MenuEntry.submenu(l10n.menuMaskMode, [
      for (final mode in BridgeMaskMode.values)
        MenuEntry(
          maskModeLabel(mode),
          // A mask already in this mode makes no write.
          none
              ? null
              : () => writeAll(
                  (m, _) => m.mode == mode ? null : maskWith(m, mode: mode)),
          checked: !none && picked.every((p) => p.mask.mode == mode),
        ),
    ]),
    // Null with nothing picked, like every row above it: an enabled row that
    // did nothing when pressed said "there is no mask" only to whoever pressed
    // it twice, where a greyed one says it before the click. Mixed, it
    // inverts the rest.
    MenuEntry.toggle(
      l10n.tipInverted,
      none
          ? null
          : () {
              final to = !pickedMaskSet(ui).every((p) => p.mask.inverted);
              writeAll(
                  (m, _) => m.inverted == to ? null : maskWith(m, inverted: to));
            },
      action: 'mask.invert',
      checked: () {
        final now = pickedMaskSet(ui);
        return now.isNotEmpty && now.every((p) => p.mask.inverted);
      },
    ),
    // Feather and expansion are layer pixels off one signed-distance field,
    // and opacity is a per cent. Both are animatable, so a typed number lands
    // on the key at the playhead when the value is keyed rather than
    // flattening the curve.
    MenuEntry(
      l10n.menuMaskFeather,
      none
          ? null
          : () => ask(
                title: l10n.maskFeather,
                current: (m) => m.vertexFeather.firstOrNull ?? m.feather,
                max: 1000,
                put: (m, v) => maskWith(m,
                    feather: v,
                    vertexFeather: [for (final _ in m.vertexFeather) v]),
              ),
      action: 'mask.feather',
    ),
    MenuEntry(
      l10n.menuMaskOpacity,
      none
          ? null
          : () => ask(
                title: l10n.maskOpacity,
                current: (m) => m.opacity,
                max: 100,
                put: (m, v) => maskWith(m, opacity: v),
              ),
    ),
  ];
}

/// Layer ▸ Mask and shape path: keying the **shape** itself, and closing it.
///
/// One row keys, because a path key holds a whole path: it is planted at the
/// playhead holding the shape the item already shows, or the key already there
/// is taken away. Which path it means is the picked row's — a mask's, or a
/// shape item's — so the two live under one heading, as the specification
/// names them.
List<MenuEntry> maskAndShapePathRows(LumitState app, LumitUiState ui) {
  final masks = pickedMaskSet(ui);
  final shape = masks.isEmpty ? pickedShape(ui) : null;
  final comp = ui.selectedComp;

  VoidCallback eachMask(
          void Function(LayerReference layer, BridgeMask mask) run) =>
      () {
        final refused = <LayerReference>[];
        asOneUndoStep(app.project, () {
          for (final m in masks) {
            try {
              run(m.layer, m.mask);
            } catch (_) {
              refused.add(m.layer);
            }
          }
        });
        sayIfLocked(app, ui, refused);
        app.notifyDocumentChanged();
      };

  // A drawn path can be keyed, opened and closed; a rectangle or a star is
  // made from its numbers and is always closed.
  final drawn = shape?.item.primitive == null ? shape : null;

  // The playhead's *time* is asked for inside the press, never while the row
  // is drawn: the bar is rebuilt on a selection change, and a composition that
  // has gone under it must leave the menu disabled rather than throwing on the
  // way to being drawn (the rule the dead-reference test holds).
  VoidCallback? toggle() {
    if (comp == null) return null;
    if (masks.isNotEmpty) {
      return () {
        BridgeRational timeOf(LayerReference layer) =>
            ui.timeOn(layer, comp);
        bool keyed(LayerReference layer, BridgeMask mask) {
          final time = timeOf(layer);
          return mask.pathKeys.any(
              (k) => k.time.num * time.den == time.num * k.time.den);
        }

        final all = masks.every((m) => keyed(m.layer, m.mask));
        eachMask((layer, mask) {
          if (all || !keyed(layer, mask)) {
            layer.toggleMaskPathKey(id: mask.id, time: timeOf(layer));
          }
        })();
      };
    }
    if (drawn != null) {
      return () {
        try {
          drawn.layer.toggleShapePathKey(
              id: drawn.item.id,
              time: ui.timeOn(drawn.layer, comp));
          app.notifyDocumentChanged();
        } catch (_) {}
      };
    }
    return null;
  }

  bool closed() {
    final now = pickedMaskSet(ui);
    return now.isNotEmpty
        ? now.every((m) => m.mask.closed)
        : pickedShape(ui)?.item.closed ?? false;
  }

  return [
    MenuEntry(l10n.menuTogglePathKey, toggle()),
    MenuEntry.toggle(
      l10n.menuPathClosed,
      masks.isNotEmpty
          ? () {
              final to = !closed();
              eachMask((layer, mask) =>
                  layer.setPathClosed(id: mask.id, closed: to))();
            }
          : drawn == null
              ? null
              : () {
                  try {
                    drawn.layer
                        .setPathClosed(id: drawn.item.id, closed: !closed());
                    app.notifyDocumentChanged();
                  } catch (_) {}
                },
      checked: closed,
    ),
  ];
}

/// Layer ▸ Expand all copies: every repeater on the selected shape layer made
/// real, into the layer or into layers. Dead until one shape layer with a
/// repeater is selected.
List<MenuEntry> expandAllCopiesRows(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  final selected = ui.selectedLayers.value;
  final layer = selected.length == 1 ? selected.single : null;
  final repeats = layer != null &&
      ui.model.layers.any((entry) =>
          entry.layer.internallayerId == layer.internallayerId &&
          entry.info.shapeContents.modifiers
              .any((m) => m.kind is BridgeShapeModifierKind_Repeat));
  VoidCallback? expand(bool intoLayers) {
    if (comp == null || layer == null || !repeats) return null;
    return () {
      try {
        layer.expandShapeCopies(
          repeater: null,
          time: ui.timeOn(layer, comp),
          intoLayers: intoLayers,
        );
        app.notifyDocumentChanged();
      } on BridgeError catch (error) {
        reportEditFailure(app, error);
      } catch (_) {}
    };
  }

  return [
    MenuEntry(l10n.shapeExpandIntoLayer, expand(false)),
    MenuEntry(l10n.shapeExpandIntoLayers, expand(true)),
  ];
}

const _placement = {
  BridgeTransformProp.anchorX,
  BridgeTransformProp.anchorY,
  BridgeTransformProp.positionX,
  BridgeTransformProp.positionY,
  BridgeTransformProp.positionZ,
  BridgeTransformProp.poiX,
  BridgeTransformProp.poiY,
  BridgeTransformProp.poiZ,
};

/// What a transform property reads on a fresh layer
/// (`lumit_core::model::TransformGroup::default`): nothing anywhere, except
/// the ones that mean "unchanged" at a hundred.
double _transformDefault(BridgeTransformProp prop) => switch (prop) {
      BridgeTransformProp.scaleX ||
      BridgeTransformProp.scaleY ||
      BridgeTransformProp.scaleZ ||
      BridgeTransformProp.opacity =>
        100,
      _ => 0,
    };

({Offset shown, Offset stored}) _pictureMiddle(
    BridgeLayerEntry entry, LumitUiState ui, CompositionReference comp) {
  final (:size, :shift) = pictureBox(entry, ui, comp);
  final middle = size.center(Offset.zero);
  return (shown: middle, stored: middle + shift);
}

/// What Reset writes to [entry], property by property. Shared with each
/// transform row's own Reset.
Map<BridgeTransformProp, double> freshTransform(
    LumitUiState ui, BridgeLayerEntry entry) {
  final comp = ui.selectedComp;
  // A new layer sits in the middle of the comp and pivots about its own
  // middle. A camera or a light was placed, so it stays where it is.
  final placed = comp != null &&
      entry.info.kind != BridgeLayerKind.camera &&
      entry.info.kind != BridgeLayerKind.light;
  final settings = placed ? comp.getSettings() : null;
  final caption = ui.captionTracks.owns(entry.layer.internalcompId.toString())
      ? captionGeometry(entry.info.textSource, entry.info.textSource?.text ?? '') : null;
  final box = placed ? pictureBox(entry, ui, comp) : null;
  final middle = box != null
      ? caption?.paragraph?.center ??
          pictureCentre(entry.info.effects, box.size) + box.shift
      : Offset.zero;
  return {
    // The layer's **own** rows, not every property there is: a camera
    // channel written to a solid is refused outright and would take the
    // whole reset with it (docs/impl/camera.md §10). Asked with the 3D and
    // two-node rows in, so a property the layer holds but is not showing
    // this minute still goes back to its default.
    for (final group in transformGroups(
      threeD: true,
      modes: entry.info.axisModes,
      kind: entry.info.kind,
      twoNode: true,
    ))
      // The camera and light options are left alone: a lens is seeded
      // from the composition it was made in, so there is no still
      // number here that means "untouched" - and a zoom of nought is a
      // camera that sees nothing.
      if (group.section == TransformSection.transform)
        for (final axis in group.axes)
          if (settings != null || !_placement.contains(axis.prop))
            axis.prop: switch (axis.prop) {
              BridgeTransformProp.positionX => settings!.width / 2,
              BridgeTransformProp.positionY => settings!.height / 2,
              BridgeTransformProp.anchorX => middle.dx,
              BridgeTransformProp.anchorY => middle.dy,
              final prop => _transformDefault(prop),
            },
  };
}

bool _placeable(BridgeLayerEntry e) =>
    e.info.kind != BridgeLayerKind.audio && e.info.kind != BridgeLayerKind.bus;

/// Layer ▸ Transform: the four computed writes, and the axis modes.
///
/// **Reset** puts every property back to the value a fresh layer has, animation
/// and all — a reset that kept the keyframes would not be one. The other three
/// keep it: a flip negates the whole curve (`scaledScalar`, the same arithmetic
/// a chained pair's other half is scaled by), and centring writes the middle of
/// the composition onto the key at the playhead when position is keyed, exactly
/// as typing into the row does.
List<MenuEntry> transformRows(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;

  void flip(BridgeLayerEntry entry, bool horizontal) {
    final prop = horizontal
        ? BridgeTransformProp.scaleX
        : BridgeTransformProp.scaleY;
    final scalar = horizontal
        ? entry.info.transform.scaleX
        : entry.info.transform.scaleY;
    entry.layer.setTransform(prop: prop, value: scaledScalar(scalar, -1));
  }

  Map<BridgeTransformProp, double> fresh(BridgeLayerEntry entry) =>
      freshTransform(ui, entry);

  return [
    MenuEntry(
      l10n.reset,
      onSelection(app, ui, (entry) {
        final values = fresh(entry);
        entry.layer.setTransforms(
          props: values.keys.toList(),
          values: [
            for (final value in values.values) BridgeScalar.static_(value),
          ],
        );
      },
          when: (entry) => fresh(entry).entries.any((e) {
                final held = read(entry.info.transform, e.key);
                return held is! BridgeScalar_Static ||
                    (held.field0 - e.value).abs() > 1e-3;
              })),
    ),
    MenuEntry(l10n.menuFlipHorizontally,
        onSelection(app, ui, (entry) => flip(entry, true), when: _placeable)),
    MenuEntry(l10n.menuFlipVertically,
        onSelection(app, ui, (entry) => flip(entry, false), when: _placeable)),
    MenuEntry(
      l10n.menuCentreInView,
      comp == null
          ? null
          : onSelection(app, ui, (entry) {
              final settings = comp.getSettings();
              final middle = mapInComp(entry, ui, comp)
                  .parentOf(Offset(settings.width / 2, settings.height / 2));
              writeTransforms(entry.layer, entry.info.transform,
                props: const [
                  BridgeTransformProp.positionX,
                  BridgeTransformProp.positionY,
                ],
                values: [
                  scalarWithValueAt(entry.info.transform.positionX,
                      middle.dx, onClock(comp, entry.layer), ui.playheadFrame.value),
                  scalarWithValueAt(entry.info.transform.positionY,
                      middle.dy, onClock(comp, entry.layer), ui.playheadFrame.value),
                ],
              );
            }, when: _placeable, parentsFirst: true),
      action: 'layer.centre',
    ),
    MenuEntry(
      l10n.menuCentreAnchorPoint,
      comp == null
          ? null
          : onSelection(
              app,
              ui,
              (entry) {
                // The pivot moves to the middle of the content and Position
                // makes up the difference, so the picture stays put.
                final tf = entry.info.transform;
                final (shown: anchor, :stored) =
                    _pictureMiddle(entry, ui, comp);
                final map = mapInComp(entry, ui, comp);
                final (x, y, z) = map.inParent(anchor.dx, anchor.dy);
                writeTransforms(entry.layer, tf,
                  props: [
                    BridgeTransformProp.anchorX,
                    BridgeTransformProp.anchorY,
                    BridgeTransformProp.positionX,
                    BridgeTransformProp.positionY,
                    if (map.tilted) BridgeTransformProp.positionZ,
                  ],
                  values: [
                    BridgeScalar.static_(stored.dx),
                    BridgeScalar.static_(stored.dy),
                    BridgeScalar.static_(x),
                    BridgeScalar.static_(y),
                    if (map.tilted) BridgeScalar.static_(z),
                  ],
                );
              },
              // Keyed values have no one number to make up the difference
              // with, and cameras and lights have no anchor.
              when: (entry) =>
                  entry.info.kind != BridgeLayerKind.camera &&
                  entry.info.kind != BridgeLayerKind.light &&
                  _placeable(entry) &&
                  [
                    entry.info.transform.anchorX,
                    entry.info.transform.anchorY,
                    entry.info.transform.positionX,
                    entry.info.transform.positionY,
                    entry.info.transform.scaleX,
                    entry.info.transform.scaleY,
                    entry.info.transform.rotation,
                    if (entry.info.switches.threeD) ...[
                      entry.info.transform.positionZ,
                      entry.info.transform.rotationX,
                      entry.info.transform.rotationY,
                    ],
                    if (entry.info.transform.depth case final d?
                        when entry.info.switches.threeD) ...[
                      d.anchorZ,
                      d.scaleZ,
                      d.orientationX,
                      d.orientationY,
                      d.orientationZ,
                    ],
                  ].every((s) => s is BridgeScalar_Static),
            ),
      action: 'layer.centre.anchor',
    ),
    MenuEntry.divider(),
    ...fitRows(app, ui),
    MenuEntry.submenu(l10n.transformOrient, _orientRows(app, ui)),
    _curvedPathRow(app, ui),
    MenuEntry.divider(),
    ...axisModeRows(app, ui),
  ];
}

List<MenuEntry> _orientRows(LumitState app, LumitUiState ui) {
  final picked = selectedEntries(ui);
  final first = picked.firstOrNull;
  bool can(BridgeLayerEntry e) => layerSettings(
          kind: e.info.kind,
          light: e.info.light,
          threeD: e.info.switches.threeD,
          twoNode: e.info.camera?.twoNode ?? false)
      .contains(LayerSetting.orient);
  return [
    for (final orient in orientChoices(
        threeD: picked.any((e) => e.info.switches.threeD),
        kind: first?.info.kind ?? BridgeLayerKind.footage))
      MenuEntry(
        orientLabel(orient),
        onSelection(app, ui, (e) {
          // The one it has already makes no undo step.
          if (e.info.transform.orient != orient) {
            e.layer.setOrient(orient: orient);
          }
        }, when: can),
        checked: first?.info.transform.orient == orient,
      ),
  ];
}

/// Layer ▸ Transform ▸ Curved motion path, for the selection. It reads as the
/// first selected layer has it, and sets them all the other way.
MenuEntry _curvedPathRow(LumitState app, LumitUiState ui) {
  final curved =
      selectedEntries(ui).firstOrNull?.info.transform.curvedPath ?? false;
  return MenuEntry(
    l10n.transformCurvedPath,
    onSelection(app, ui, (e) {
      if (e.info.transform.curvedPath == curved) {
        e.layer.setCurvedPath(curved: !curved);
      }
    }, when: _placeable),
    checked: curved,
  );
}

/// The three pairs, each offering to separate its axes or put them back
/// (docs/03 §6.5) — Layer ▸ Transform's tail, and the whole of
/// Animation ▸ Separate dimensions, which is the same op named the way After
/// Effects names it.
///
/// The row says what pressing it will do, so a pair already separated offers
/// to combine. Scale's third state — linked, the ratio held — is the Timeline
/// row's own menu and not here: this row is the one question the Animation
/// menu asks.
List<MenuEntry> axisModeRows(LumitState app, LumitUiState ui) {
  BridgeAxisMode modeOf(BridgeAxisModes modes, BridgeTransformPair pair) =>
      switch (pair) {
        BridgeTransformPair.anchor => modes.anchor,
        BridgeTransformPair.position => modes.position,
        BridgeTransformPair.scale => modes.scale,
      };

  // What the row reads as follows the *first* selected layer: a mixed
  // selection has no single answer, and the leader is the one whose rows are
  // on screen.
  final lead = selectedEntries(ui).firstOrNull?.info.axisModes ??
      const BridgeAxisModes(
        anchor: BridgeAxisMode.combined,
        position: BridgeAxisMode.combined,
        scale: BridgeAxisMode.linked,
      );

  return [
    for (final (pair, separate, combine) in [
      (
        BridgeTransformPair.anchor,
        l10n.menuSeparateAnchorAxes,
        l10n.menuCombineAnchorAxes
      ),
      (
        BridgeTransformPair.position,
        l10n.menuSeparatePositionAxes,
        l10n.menuCombinePositionAxes
      ),
      (
        BridgeTransformPair.scale,
        l10n.menuSeparateScaleAxes,
        l10n.menuCombineScaleAxes
      ),
    ])
      MenuEntry(
        modeOf(lead, pair) == BridgeAxisMode.separated ? combine : separate,
        onSelection(app, ui, (entry) {
          final now = modeOf(lead, pair);
          // Scale goes back to linked, as it does from the row's own menu.
          entry.layer.setAxisMode(
            pair: pair,
            mode: now != BridgeAxisMode.separated
                ? BridgeAxisMode.separated
                : pair == BridgeTransformPair.scale
                    ? BridgeAxisMode.linked
                    : BridgeAxisMode.combined,
          );
        }, when: _placeable),
      ),
  ];
}

/// Layer ▸ Flow: optical flow on this layer, offered on Footage and Precomp
/// layers, the kinds with frames to make an in-between from ([hasFlow]).
///
/// A ticked row rather than a [MenuEntry.toggle]: the tick says what the switch
/// is, but this is a **document edit** and one is enough — the menu that stays
/// open is for the panel switches, which are used several at a time.
MenuEntry flowRow(LumitState app, LumitUiState ui) {
  bool flows(BridgeLayerEntry e) => hasFlow(e.info);
  final on =
      selectedEntries(ui).where(flows).firstOrNull?.info.flow != null;
  return MenuEntry(
    l10n.menuFlow,
    onSelection(
      app,
      ui,
      (entry) => entry.layer.setFlowEnabled(on_: !on),
      when: flows,
    ),
    checked: on,
  );
}

/// Layer ▸ 3D layer: the switch the Timeline's own column carries, reached
/// from the menu as well.
///
/// A Camera and a Light are skipped, and the row greys out when they are all
/// that is picked: both are three-dimensional by being what they are, so
/// there is no switch on them to flip ([hasThreeDSwitch]).
MenuEntry threeDRow(LumitState app, LumitUiState ui) {
  bool spatial(BridgeLayerEntry entry) => hasThreeDSwitch(entry.info.kind);
  final on =
      selectedEntries(ui).where(spatial).firstOrNull?.info.switches.threeD ??
          false;
  return MenuEntry(
    l10n.menu3dLayer,
    onSelection(
      app,
      ui,
      (entry) => entry.layer.setSwitch(
        switch_: BridgeLayerSwitch.threeD,
        on_: !on,
      ),
      when: spatial,
    ),
    checked: on,
  );
}

/// Layer ▸ Camera settings…: the non-animatable half of a camera
/// (docs/impl/camera.md §9), in a window of its own. Greyed until a camera is
/// picked, because there is otherwise nothing for it to be about.
///
/// The comp's width is read here rather than in the window: the lens
/// arithmetic needs it, it costs one call at the moment of opening, and a
/// dialog that asked the engine per rebuild would be the habit the
/// rebuild-path rule exists to stop.
MenuEntry cameraSettingsRow(
        BuildContext context, LumitState app, LumitUiState ui) =>
    MenuEntry(
      l10n.cameraSettings,
      _cameraWindow(
          context,
          app,
          ui,
          selectedEntries(ui)
              .where((entry) => entry.info.camera != null)
              .firstOrNull),
    );

VoidCallback? _cameraWindow(BuildContext context, LumitState app,
    LumitUiState ui, BridgeLayerEntry? picked) {
  final comp = ui.selectedComp;
  final channels = picked?.info.transform.camera;
  if (picked == null || channels == null || comp == null) return null;
  return () async {
    final applied = await showCameraSettingsFrb(
      context: context,
      layer: picked.layer,
      settings: picked.info.camera!,
      channels: channels,
      compWidth: comp.getSettings().width.toDouble(),
    );
    if (applied) app.notifyDocumentChanged();
  };
}

MenuEntry lightSettingsRow(
        BuildContext context, LumitState app, LumitUiState ui) =>
    MenuEntry(
      l10n.lightSettings,
      _lightWindow(
          context,
          app,
          ui,
          selectedEntries(ui)
              .where((entry) => entry.info.light != null)
              .firstOrNull),
    );

VoidCallback? _lightWindow(BuildContext context, LumitState app,
    LumitUiState ui, BridgeLayerEntry? picked) {
  final comp = ui.selectedComp;
  final channels = picked?.info.transform.light;
  if (picked == null || channels == null || comp == null) return null;
  return () async {
    final size = comp.getSettings();
    final applied = await showLightSettingsFrb(
      context: context,
      layer: picked.layer,
      name: picked.info.name,
      settings: picked.info.light!,
      channels: channels,
      compWidth: size.width.toDouble(),
      compHeight: size.height.toDouble(),
    );
    if (applied) app.notifyDocumentChanged();
  };
}

MenuEntry projectFromCameraRow(LumitState app, LumitUiState ui) {
  final selected = [
    for (final entry in selectedEntries(ui)) entry.layer.internallayerId,
  ];
  final frame = ui.playheadFrame.value;
  return MenuEntry(
    l10n.menuProjectFromCamera,
    onSelection(
      app,
      ui,
      (entry) =>
          entry.layer.projectFromCamera(selected: selected, frame: frame),
      when: (entry) =>
          entry.info.kind == BridgeLayerKind.model &&
          entry.layer.canProjectFromCamera(selected: selected, frame: frame),
    ),
    action: 'layer.project.from.camera',
  );
}

MenuEntry modelSettingsRow(BuildContext context, LumitUiState ui) => MenuEntry(
      l10n.modelSettings,
      _modelWindow(
          context,
          selectedEntries(ui)
              .where((entry) => entry.info.kind == BridgeLayerKind.model)
              .firstOrNull),
    );

Future<void> editInBlender(
    BuildContext context, FootageReference footage) async {
  if (await footage.editInBlender() || !context.mounted) return;
  await showSettingsWindowFrb(context, row: l10n.settingsBlender);
}

/// Layer ▸ Edit in Blender: the picked Model layer's .blend in Blender's own
/// window, greyed for any other layer. Read as the menu opens.
MenuEntry editInBlenderRow(BuildContext context, LumitUiState ui) {
  final picked = selectedEntries(ui)
      .where((entry) => entry.info.kind == BridgeLayerKind.model)
      .firstOrNull;
  ItemReference? source;
  var path = '';
  try {
    source = picked?.layer.getSourceItem();
    if (source case ItemReference_Footage(:final field0)) {
      path = field0.filePath();
    }
  } catch (_) {
  }
  return MenuEntry(
    l10n.menuEditInBlender,
    switch (source) {
      ItemReference_Footage(:final field0)
          when path.toLowerCase().endsWith('.blend') =>
        () => editInBlender(context, field0),
      _ => null,
    },
  );
}

MenuEntry modelLayersRow(LumitState app, LumitUiState ui) {
  final picked = selectedEntries(ui)
      .where((entry) => entry.info.modelRows?.holdsLights ?? false)
      .firstOrNull;
  return MenuEntry(
    l10n.menuCreateCamerasLights,
    picked == null
        ? null
        : () {
            try {
              final made = picked.layer.createLayersFromModel(
                  cameraName: l10n.modelCameraName,
                  lightName: l10n.modelLightName);
              if (made > 0) app.notifyDocumentChanged();
            } catch (_) {
            }
          },
  );
}

VoidCallback? _modelWindow(BuildContext context, BridgeLayerEntry? picked) {
  if (picked == null) return null;
  return () => showModelSettingsFrb(context: context, layer: picked.layer);
}

/// Layer ▸ Layer settings: a light's or a camera's own window on those, as
/// After Effects opens them, and the layer's name and source on the rest.
Future<void> layerSettingsOf(BuildContext context, LumitState app,
    LumitUiState ui, LayerReference layer) async {
  final entry = ui.model.layers
      .where((e) => e.layer.internallayerId == layer.internallayerId)
      .firstOrNull;
  final own = entry?.info.kind == BridgeLayerKind.model
      ? _modelWindow(context, entry)
      : entry?.info.light != null
          ? _lightWindow(context, app, ui, entry)
          : _cameraWindow(context, app, ui, entry);
  if (own != null) {
    own();
    return;
  }
  if (await showLayerSettingsFrb(context: context, layer: layer)) {
    app.notifyDocumentChanged();
  }
}

/// Layer ▸ Markers: the layer's own cues, which travel with its bar and are
/// its own copy — deleting one never reaches the comp it came from.
List<MenuEntry> markerRows(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  return [
    MenuEntry(
      l10n.addAtPlayhead,
      comp == null
          ? null
          : onSelection(app, ui, (entry) {
              // A layer marker's time is the layer's **own**, so the playhead
              // has to have the layer's start offset taken back off it — the
              // same carrying the read model does the other way to say which
              // comp frame a marker lands on. At frame granularity, which is
              // all a cue has.
              final at = ui.timeOn(entry.layer, comp);
              final frame = comp.frameAtTime(time: at);
              final offset = entry.layer.getSpan().startOffset;
              // The comp's own placement rule, applied to the layer's list:
              // markers do not stack, so whatever is already on that frame
              // gives way to the newcomer.
              entry.layer.setMarkers(markers: [
                for (final m in entry.info.markers)
                  if (m.frame.toInt() != frame) m.marker,
                BridgeMarker(
                  id: UuidValue.fromString(const Uuid().v4()),
                  time: timeLess(at, offset),
                  label: '',
                  isBeat: false,
                ),
              ]);
            }),
    ),
    MenuEntry(
      l10n.deleteAllMarkers,
      onSelection(
        app,
        ui,
        (entry) => entry.layer.setMarkers(markers: const []),
        when: (entry) => entry.info.markers.isNotEmpty,
      ),
    ),
  ];
}

List<MenuEntry> blendRows(LumitState app, LumitUiState ui) {
  final modes = blendModeNames();
  final lead = selectedEntries(ui).firstOrNull;
  return [
    for (var i = 0; i < modes.length; i++)
      MenuEntry(
        engineLabel(modes[i]),
        onSelection(app, ui, (entry) {
          if (entry.info.blend != i) entry.layer.setBlend(index: i);
        }),
        checked: lead?.info.blend == i,
      ),
  ];
}

/// Layer ▸ Next / Previous blending mode: one step along the same list.
///
/// It stops at the ends rather than wrapping. Stepping is for *trying* the
/// neighbours — a key held down that fell off Luminosity back onto Normal
/// would take the picture somewhere nobody asked for.
MenuEntry blendStepRow(LumitState app, LumitUiState ui, {required int by}) {
  final last = blendModeNames().length - 1;
  return MenuEntry(
    by > 0 ? l10n.menuNextBlendingMode : l10n.menuPreviousBlendingMode,
    onSelection(
      app,
      ui,
      (entry) =>
          entry.layer.setBlend(index: (entry.info.blend + by).clamp(0, last)),
      when: (entry) =>
          by > 0 ? entry.info.blend < last : entry.info.blend > 0,
    ),
    action: by > 0 ? 'layer.blend.next' : 'layer.blend.prev',
  );
}

/// Layer ▸ Reveal ▸: the single-property reveals the Timeline's letter keys
/// run, each over every selected layer. Greyed with nothing selected. At the
/// foot, the Timeline ground's Expand all and Collapse all.
List<MenuEntry> revealRows(LumitUiState ui) {
  final ids = ui.selectedLayerIds;
  final comp = ui.selectedComp;
  return [
    for (final (label, action) in [
      (l10n.transformPosition, 'reveal.position'),
      (l10n.transformScale, 'reveal.scale'),
      (l10n.transformRotation, 'reveal.rotation'),
      (l10n.transformOpacity, 'reveal.opacity'),
      (l10n.transformAnchorPoint, 'reveal.anchor'),
      (l10n.workspaceEffects, 'reveal.effects'),
      (l10n.foldMasks, 'reveal.masks'),
      (l10n.menuAudio, 'reveal.audio'),
    ])
      MenuEntry(
        label,
        ids.isEmpty
            ? null
            : () {
                for (final id in ids) {
                  ui.requestRevealProperty(id, action);
                }
              },
        action: action,
      ),
    MenuEntry.divider(),
    MenuEntry(
        l10n.expandAll,
        comp == null ? null : () => ui.requestFoldAll(expand: true),
        action: 'timeline.expand.all'),
    MenuEntry(
        l10n.collapseAll,
        comp == null ? null : () => ui.requestFoldAll(expand: false),
        action: 'timeline.collapse.all'),
  ];
}

/// Layer ▸ Lock: the padlock for the whole selection, every layer ending up
/// as the first one does, the way a switch cell clicked on a selection works.
MenuEntry lockRow(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  final entries = selectedEntries(ui);
  return MenuEntry(
    l10n.switchLock,
    comp == null || entries.isEmpty
        ? null
        : () {
            try {
              comp.setSwitchOnLayers(
                clicked: entries.first.layer.internallayerId,
                layers: [for (final e in entries) e.layer.internallayerId],
                switch_: BridgeLayerSwitch.locked,
                on_: !entries.first.info.switches.locked,
              );
              app.notifyDocumentChanged();
            } catch (_) {
            }
          },
    action: 'layer.lock.toggle',
    checked: entries.firstOrNull?.info.switches.locked ?? false,
  );
}

MenuEntry unlockAllRow(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  final locked = [
    for (final entry in ui.model.layers)
      if (entry.info.switches.locked) entry.layer.internallayerId,
  ];
  return MenuEntry(
    l10n.menuUnlockAllLayers,
    comp == null || locked.isEmpty
        ? null
        : () {
            try {
              comp.setSwitchOnLayers(
                clicked: locked.first,
                layers: locked,
                switch_: BridgeLayerSwitch.locked,
                on_: false,
              );
              app.notifyDocumentChanged();
            } catch (_) {}
          },
    action: 'layer.unlock.all',
  );
}

/// Layer ▸ Arrange: the selected layers one place up or down the stack, or all
/// the way to either end.
///
/// A block of layers keeps its shape and its order. A locked layer stays where
/// it is, and so does one already at the end it is being sent to.
List<MenuEntry> arrangeRows(LumitState app, LumitUiState ui) {
  final ids = ui.selectedLayerIds;
  final all = ui.model.layers;
  final moving = [
    for (var i = 0; i < all.length; i++)
      if (ids.contains(all[i].layer.internallayerId) &&
          !all[i].info.switches.locked)
        i,
  ];

  VoidCallback? move({required bool up, required bool toEnd}) {
    final blocked = moving.isEmpty ||
        (up
            ? moving.last == moving.length - 1
            : moving.first == all.length - moving.length);
    if (blocked) return null;
    return () {
      asOneUndoStep(app.project, () {
        if (toEnd) {
          // Each one lands on the end itself, so the last to move is the one
          // that stays there: the bottom of the block first going up, the top
          // of it first going down, and the block arrives in its own order.
          for (final i in up ? moving.reversed : moving) {
            try {
              all[i]
                  .layer
                  .reorder(newIndex: up ? 0 : all.length - 1);
            } catch (_) {}
          }
          return;
        }
        // One place: a layer swaps with its neighbour and leaves every index
        // past it alone, so from the top going up and from the bottom going
        // down the indices read before the move stay true throughout.
        final taken = <int>{};
        for (final i in up ? moving : moving.reversed) {
          final to = up ? i - 1 : i + 1;
          if (to < 0 || to >= all.length || taken.contains(to)) {
            taken.add(i);
            continue;
          }
          try {
            all[i].layer.reorder(newIndex: to);
            taken.add(to);
          } catch (_) {
            taken.add(i);
          }
        }
      });
      app.notifyDocumentChanged();
    };
  }

  return [
    MenuEntry(l10n.bringToFront, move(up: true, toEnd: true),
        action: 'layer.order.top'),
    MenuEntry(l10n.bringForward, move(up: true, toEnd: false),
        action: 'layer.order.up'),
    MenuEntry(l10n.sendBackward, move(up: false, toEnd: false),
        action: 'layer.order.down'),
    MenuEntry(l10n.sendToBack, move(up: false, toEnd: true),
        action: 'layer.order.bottom'),
  ];
}

/// Select the layer under the selected one, or over it: [by] is 1 for the next
/// one down the stack and -1 for the next one up. With nothing selected it
/// takes the top layer going down and the bottom one going up. Returns whether
/// the selection moved.
bool selectNeighbourLayer(LumitUiState ui, {required int by}) {
  final all = ui.model.layers;
  if (all.isEmpty) return false;
  final primary = ui.selectedLayer.value?.internallayerId;
  final at = primary == null
      ? -1
      : all.indexWhere((e) => e.layer.internallayerId == primary);
  final to = at < 0 ? (by > 0 ? 0 : all.length - 1) : at + by;
  if (to < 0 || to >= all.length) return false;
  ui.setSelection([all[to].layer]);
  return true;
}

/// Slide the selected layers along the Timeline by [frames], keyframes and all,
/// which is what dragging their bars does. A locked layer stays put. Returns
/// whether anything moved.
bool shiftSelectedLayers(LumitState app, LumitUiState ui, int frames) {
  final comp = ui.selectedComp;
  final entries = [
    for (final entry in selectedEntries(ui))
      if (!entry.info.switches.locked) entry,
  ];
  if (comp == null || entries.isEmpty) return false;
  try {
    slideShown(comp, entries, ui.model.fps, frames);
  } catch (_) {
    return false;
  }
  app.notifyDocumentChanged();
  return true;
}

bool _gates(BridgeLayerEntry entry) => switch (entry.info.kind) {
      BridgeLayerKind.camera ||
      BridgeLayerKind.light ||
      BridgeLayerKind.nullLayer ||
      BridgeLayerKind.smoke ||
      BridgeLayerKind.cloud ||
      BridgeLayerKind.audio ||
      BridgeLayerKind.bus =>
        false,
      _ => true,
    };

/// Layer ▸ Matte: gate the selected layers with another layer's picture.
///
/// The row under *No matte* names the layer the four kinds will use, and opens
/// the list of every layer that could be it, numbered as the Timeline's Matte
/// cell numbers them. Until one is chosen it is the layer already in use, or
/// else the nearest one above (the shape you just drew over the picture), or
/// else the nearest below, so the menu is never a dead end on the top layer.
List<MenuEntry> matteRows(LumitState app, LumitUiState ui) {
  final all = ui.model.layers;
  final places = {
    for (final (i, e) in all.indexed) e.layer.internallayerId: i,
  };
  int at(UuidValue id) => places[id] ?? -1;
  final picked = selectedEntries(ui);

  UuidValue? source(BridgeLayerEntry entry) {
    if (entry.info.matte case final matte?) return matte.layer;
    final here = at(entry.layer.internallayerId);
    if (here < 0) return null;
    for (final i in [
      for (var i = here - 1; i >= 0; i--) i,
      for (var i = here + 1; i < all.length; i++) i,
    ]) {
      if (_gates(all[i])) return all[i].layer.internallayerId;
    }
    return null;
  }

  MenuEntry set(String label, {required bool luma, required bool inverted}) =>
      MenuEntry(
        label,
        onSelection(
          app,
          ui,
          (entry) => entry.layer.setMatte(
            matte: BridgeMatte(
                layer: source(entry)!, luma: luma, inverted: inverted),
          ),
          when: (entry) => source(entry) != null,
        ),
        checked: () {
          final matte = picked.firstOrNull?.info.matte;
          return matte != null &&
              matte.luma == luma &&
              matte.inverted == inverted;
        }(),
      );

  String numbered(BridgeLayerEntry e) =>
      '${at(e.layer.internallayerId) + 1}  ${e.info.name}';
  final first = picked.firstOrNull;
  final shownAt = switch (first == null ? null : source(first)) {
    final id? => at(id),
    null => -1,
  };
  final candidates = [
    for (final e in all)
      if (_gates(e) && e.layer.internallayerId != first?.layer.internallayerId)
        e,
  ];

  return [
    MenuEntry(
      l10n.noMatte,
      onSelection(app, ui, (entry) => entry.layer.setMatte(),
          when: (entry) => entry.info.matte != null),
      checked: first?.info.matte == null,
    ),
    if (shownAt >= 0 && candidates.isNotEmpty)
      PickListEntry(numbered(all[shownAt]), [
        // Choosing one keeps the kind already in use, or makes an alpha matte.
        for (final e in candidates)
          MenuEntry(
            numbered(e),
            onSelection(
              app,
              ui,
              (entry) => entry.layer.setMatte(
                matte: BridgeMatte(
                  layer: e.layer.internallayerId,
                  luma: entry.info.matte?.luma ?? false,
                  inverted: entry.info.matte?.inverted ?? false,
                ),
              ),
              when: (entry) =>
                  entry.layer.internallayerId != e.layer.internallayerId,
              selected: picked,
            ),
            checked: first?.info.matte?.layer == e.layer.internallayerId,
          ),
      ]),
    MenuEntry.divider(),
    set(l10n.menuMatteAlpha, luma: false, inverted: false),
    set(l10n.menuMatteAlphaInverted, luma: false, inverted: true),
    set(l10n.menuMatteLuma, luma: true, inverted: false),
    set(l10n.menuMatteLumaInverted, luma: true, inverted: true),
  ];
}

/// Layer ▸ Layer styles: the ones a menu may offer ([offeredStyles]), in
/// painting order.
///
/// **Greyed once the layer wears it**, because that is the engine's rule rather
/// than this menu's opinion: the family is nine named slots and `add_style`
/// refuses a second copy of one, so a live row here would be a row that
/// refuses. Satin and Bevel and emboss are not listed at all — they are
/// modelled so an import keeps them losslessly, and offering a style that draws
/// nothing would be worse than not offering it.
List<MenuEntry> styleRows(LumitState app, LumitUiState ui) => [
      for (final style in offeredStyles())
        MenuEntry(
          engineLabel(style.label),
          onSelection(
            app,
            ui,
            (entry) => entry.layer.addStyle(name: style.name),
            when: (entry) => !entry.info.styles.any((s) => s.name == style.name),
          ),
        ),
    ];

List<MenuEntry> gradeRows(
    BuildContext context, LumitState app, LumitUiState ui) {
  final shot = ui.gradeShot.value != null;
  final graded = hasGrade(ui);
  final node = currentGradeNode(ui);
  MenuEntry add(String label, GradeNodeKind kind) => MenuEntry(
      label,
      canAddGradeNode(ui, kind) ? () => addGradeNode(app, ui, kind) : null,
      action: 'grade.node.${kind.name}');
  return [
    add(l10n.gradeAddSerial, GradeNodeKind.serial),
    add(l10n.gradeAddParallel, GradeNodeKind.parallel),
    add(l10n.gradeAddLayer, GradeNodeKind.layer),
    add(l10n.gradeAddOutside, GradeNodeKind.outside),
    MenuEntry(
        l10n.gradeAddWarper,
        canAddGradeEffect(ui)
            ? () => addGradeEffectNode(app, ui, colourWarperName)
            : null),
    MenuEntry.divider(),
    MenuEntry(l10n.gradeBypassAll, graded ? () => bypassGrade(app, ui) : null,
        checked: gradeBypassed(ui)),
    MenuEntry(l10n.gradeResetAll, graded ? () => resetGrade(app, ui) : null),
    MenuEntry.divider(),
    MenuEntry(l10n.gradeGrabStill,
        canGrabStill(ui) ? () => grabStill(app, ui) : null,
        action: 'grade.still.grab'),
    MenuEntry(
        l10n.gradeAutoBalance,
        shot && ui.selectedComp != null
            ? () => autoBalanceShot(app, ui)
            : null),
    MenuEntry(l10n.gradeExportLutEllipsis,
        graded ? () => exportShotLut(app, ui) : null),
    MenuEntry(l10n.gradeImportCdl,
        shot ? () => importCdlFile(context, app, ui) : null),
    MenuEntry(
        l10n.gradeExportCdl,
        node != null && cdlExportable(node.name)
            ? () => exportCdlFile(app, ui, node.id)
            : null),
  ];
}
