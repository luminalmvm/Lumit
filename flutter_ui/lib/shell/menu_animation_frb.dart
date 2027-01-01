// The Animation menu's built rows.
//
// In plain terms: everything here acts on **the property rows the Timeline has
// picked** (`selectedProperties`) and on the keys those rows carry under the
// playhead. That is the whole of the menu's idea of a selection, and it is
// deliberate: the keyframe selection itself belongs to the panel holding it
// and is never published (see `LumitUiState.easingApply`), so a menu that
// claimed to act on "the selected keys" would be guessing. The playhead is a
// place both the menu and the user can see.
//
// The curve maths is not here. `graphChannels` turns a picked path into the
// scalar behind it, `commitChannelEdits` writes a set of them back in the
// fewest ops, and the graph editor's own strip goes through the very same
// pair — so a key eased from this menu and one eased on the strip cannot come
// out different.


import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart' show BridgeLayerEntry;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/stabilise.dart' show canStabilise;
import 'package:lumit_flutter/src/rust/api/track.dart' show fireEffectAction;

import '../l10n/strings.dart';
import '../panels/content_expression.dart';
import '../panels/dynamic_ease.dart' show defaultDynamicSide;
import '../panels/expression_editor.dart';
import '../panels/graph_channels.dart';
import '../panels/animation_lanes.dart';
import '../panels/graph_edits.dart';
import '../panels/graph_maths.dart';
import '../panels/preset_save.dart';
import '../panels/layer_fold_frb.dart'
    show
        asOneUndoStep,
        PlacementTransform,
        clipFoldRows,
        FoldAnimationRow,
        everyFoldPath,
        foldRowPath,
        laneKeysOf,
        layerFoldRows,
        transformGroupPath;
import '../panels/text_animation_presets.dart' show textPresetRows;
import '../panels/transform_rows_frb.dart'
    show TransformSection, transformGroups;
import '../state/effect_target.dart';
import '../state/file_dialogs.dart';
import 'keyframe_dialogs_frb.dart';
import 'menu_bar_frb.dart' show MenuEntry, addEffectsToTargets;
import 'menu_layer_frb.dart' show onSelection;

/// The curves behind the property rows the Timeline has picked.
///
/// Entirely from the read model, so building the menu costs no bridge call —
/// which matters because the tree is rebuilt whenever the selection changes.
List<GraphChannel> selectedChannels(LumitUiState ui) =>
    currentGraphChannels(ui, ui.selectedProperties.value);

/// The first key sitting on the playhead across the picked rows, or null.
///
/// What the dialogues open showing: a set of keys asked about together has to
/// be seeded from one of them, and the first is the one whose row is highest.
({GraphChannel channel, List<BridgeKeyframe> keys, int index})? keyAtPlayhead(
        LumitUiState ui) =>
    _heldAtPlayhead(ui).firstOrNull;

Iterable<({GraphChannel channel, List<BridgeKeyframe> keys, int index})>
    _heldAtPlayhead(LumitUiState ui) sync* {
  final channels = selectedChannels(ui);
  final here = _keysAtPlayhead(ui, channels);
  for (final channel in channels) {
    final keys = channel.keys;
    for (var i = 0; i < keys.length; i++) {
      if (here.contains('${channel.id}#$i')) {
        yield (channel: channel, keys: keys, index: i);
      }
    }
  }
}

Set<String> _keysAtPlayhead(LumitUiState ui, List<GraphChannel> channels) {
  final fps = ui.model.fps;
  final frame = ui.playheadFrame.value;
  return withoutFilledKeys(channels, {
    for (final channel in channels)
      if (!channel.isPath)
        for (var i = 0; i < channel.keys.length; i++)
          if (channel.heldFrameOf(channel.keys[i], fps) == frame)
            '${channel.id}#$i',
  });
}

/// Rewrite every key sitting on the playhead, across every picked row.
///
/// [change] is handed the whole key list and the index of the one on the
/// playhead, because a side's speed is worked out from its *neighbours* — a
/// key on its own does not know what an automatic tangent should aim at.
///
/// A mask's **shape** row is skipped: a path key holds a whole path rather
/// than a number, and the mask's own control is what plants and eases one.
/// Returns whether anything was written.
bool editKeysAtPlayhead(
  LumitUiState ui,
  BridgeKeyframe Function(List<BridgeKeyframe> keys, int index) change,
) {
  final channels = selectedChannels(ui);
  final here = _keysAtPlayhead(ui, channels);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in channels) {
    final keys = channel.keys;
    var touched = false;
    final next = <BridgeKeyframe>[];
    for (var i = 0; i < keys.length; i++) {
      if (here.contains('${channel.id}#$i')) {
        touched = true;
        next.add(change(keys, i));
      } else {
        next.add(keys[i]);
      }
    }
    if (touched) edits[channel] = BridgeScalar.keyframed(next);
  }
  if (edits.isEmpty) return false;
  commitChannelEdits(edits);
  return true;
}

KeyframeInterp interpOf(BridgeSideInterp side, {bool isOut = false}) =>
    switch (side) {
      BridgeSideInterp_Hold() => KeyframeInterp.hold,
      BridgeSideInterp_Auto() => KeyframeInterp.auto,
      BridgeSideInterp_Bezier() => KeyframeInterp.bezier,
      BridgeSideInterp_Dynamic(:final field0) when isOut =>
        KeyframeInterp.values.firstWhere((v) =>
            v.kind == field0.kind && v.direction == field0.direction),
      _ => KeyframeInterp.linear,
    };

/// The side [want] names, for the key at [index].
///
/// A side that is *already* a curve keeps the shape it had when it stays one —
/// switching a hand-aimed handle to automatic and back must not throw the ease
/// away, which is exactly what `withTangentMode` files and hands out again. A
/// straight or held side becoming a curve is given the easy-ease reach at the
/// speed its neighbours imply, which is what F9 does.
BridgeSideInterp sideFor(
  KeyframeInterp want,
  List<BridgeKeyframe> keys,
  int index, {
  required bool isOut,
}) {
  final was = isOut ? keys[index].interpOut : keys[index].interpIn;
  if (want case KeyframeInterp(:final kind?, :final direction?)) {
    return interpOf(was, isOut: true) == want
        ? was
        : BridgeSideInterp.dynamic_(defaultDynamicSide(kind, direction));
  }
  final curved = was is BridgeSideInterp_Bezier || was is BridgeSideInterp_Auto
      ? was
      : sideWithInfluence(keys, index, isOut, 100 / 3);
  return switch (want) {
    KeyframeInterp.hold => const BridgeSideInterp.hold(),
    KeyframeInterp.bezier => withTangentMode(curved, TangentMode.free),
    KeyframeInterp.auto => withTangentMode(curved, TangentMode.auto),
    _ => const BridgeSideInterp.linear(),
  };
}

BridgeKeyframe _keyWith(
  BridgeKeyframe key, {
  BridgeSideInterp? inSide,
  BridgeSideInterp? outSide,
}) =>
    BridgeKeyframe(
      time: key.time,
      value: key.value,
      interpIn: inSide ?? key.interpIn,
      interpOut: outSide ?? key.interpOut,
    );

/// The channels of [channels] a number key can go on. A mask's shape holds a
/// whole path, which its own row keys, an expression works its value out, and
/// a locked layer takes no edits.
List<GraphChannel> _keyable(List<GraphChannel> channels) => [
      for (final channel in channels)
        if (!channel.isPath &&
            channel.scalar is! BridgeScalar_Expression &&
            !channel.entry.info.switches.locked)
          channel,
    ];

/// Whether every one of [channels] already has a key on the playhead, which is
/// when the keyframe command takes them away instead of adding any.
bool _allKeyedAtPlayhead(LumitUiState ui, List<GraphChannel> channels) {
  final fps = ui.model.fps;
  final frame = ui.playheadFrame.value;
  return channels.isNotEmpty &&
      channels.every((channel) =>
          channel.keys.any((key) => channel.heldFrameOf(key, fps) == frame));
}

/// Add a key at the playhead on every one of [channels], each holding what its
/// property already reads there, so the picture does not move. When they all
/// have one there already, those keys go instead.
///
/// The diamond on a property row does the same to its own row. A property with
/// nothing keyed starts animating, as it would from its stopwatch, and one that
/// loses its last key keeps the value that key held. One undo step however
/// many layers it reaches. Returns whether anything was written.
bool toggleKeysAtPlayhead(
    LumitState app, LumitUiState ui, List<GraphChannel> channels) {
  final keyable = _keyable(channels);
  if (keyable.isEmpty) return false;
  final fps = ui.model.fps;
  final (fpsNum, fpsDen) = ui.model.fpsExact;
  final frame = ui.playheadFrame.value;

  final removing = _allKeyedAtPlayhead(ui, keyable);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in keyable) {
    final keys = channel.keys;
    bool here(BridgeKeyframe key) => channel.heldFrameOf(key, fps) == frame;
    if (removing) {
      final rest = scalarWithoutKeys(channel, {
        for (final key in keys)
          if (here(key)) rationalSeconds(key.time),
      });
      if (rest == null) continue;
      // A Retime is a curve or nothing, so its last key stays.
      if (rest is BridgeScalar_Static && channel.retime) continue;
      edits[channel] = rest;
      final gone = {
        for (final key in keys)
          if (here(key)) rationalSeconds(key.time),
      };
      for (final half in linkedHalvesOf(channel)) {
        final without = partnerWithoutKeys(half, gone,
            flatten: channel.rowKeys == null && rest is BridgeScalar_Static);
        if (without != null) edits[half] = without;
      }
    } else if (!keys.any(here)) {
      edits[channel] = BridgeScalar.keyframed(withKeyAt(
        keys,
        frame.toDouble(),
        evaluateScalar(
            channel.scalar, channel.secondsAt(frame.toDouble(), fps)),
        fps,
        fpsNum,
        fpsDen,
        channel.on,
      ));
    }
  }
  if (edits.isEmpty) return false;
  asOneUndoStep(app.project, () => commitChannelEdits(edits));
  app.notifyDocumentChanged();
  return true;
}

/// Animation ▸ Set keyframe: a key at the playhead on every picked row, else on
/// the selected layers' keyed rows, or the ones there taken away.
MenuEntry setKeyframeRow(LumitState app, LumitUiState ui) {
  final picked = ui.pickedGraphRows?.call() ?? const <String>[];
  final paths = picked.isEmpty ? ui.selectedProperties.value : picked;
  final channels = _keyable(paths.isEmpty ? _keyedRows(ui) : _targets(ui, paths));
  return MenuEntry(
    _allKeyedAtPlayhead(ui, channels)
        ? l10n.tipRemoveKeyframe
        : l10n.menuSetKeyframe,
    channels.isEmpty ? null : () => toggleKeysAtPlayhead(app, ui, channels),
    action: 'keyframe.toggle',
  );
}

List<GraphChannel> _targets(LumitUiState ui, List<String> paths) {
  final explicit = {for (final p in paths) if (p.contains('/lane/')) p.split('/lane/').first};
  final parents = currentGraphChannels(ui, paths);
  if (parents.isEmpty) {
    return currentGraphChannels(ui, paths.expand(ui.animationTargets.under).toList());
  }
  final resolved = <String>{};
  for (final c in parents) {
    final active = explicit.contains(c.path) ? null : ui.animationTargets[c.path];
    final lane = active == null ? null : c.stored.lane(active);
    resolved.add(lane == null ? c.path : lanePath(c.path, lane, false));
  }
  return resolved.length == paths.length && resolved.containsAll(paths)
      ? parents
      : currentGraphChannels(ui, resolved.toList());
}

List<GraphChannel> _keyedRows(LumitUiState ui) {
  final ids = ui.selectedLayerIds;
  final clips = ui.timelineClipIds.value;
  final active = currentGraphChannels(ui, [
    if (clips.isNotEmpty)
      for (final id in clips) ...ui.animationTargets.under('c:$id')
    else
      for (final id in ids) ...ui.animationTargets.under('$id'),
  ]);
  if (active.isNotEmpty) return active;
  if (clips.isNotEmpty) {
    final paths = <String>[];
    for (final id in clips) {
      final owner = ui.model.placement(id);
      if (owner == null || owner.entry.info.switches.locked) continue;
      final artwork = ui.artworkTargets.heldClip(ui.selectedComp, ui.model, id);
      final entry = artwork?.entry ?? owner.entry;
      final rows = artwork == null
          ? clipFoldRows(clip: owner.clip, open: everyFoldPath, programmeLayer: entry)
          : layerFoldRows(entry: entry, open: everyFoldPath, hasAudio: false);
      for (final row in rows) {
        if (row is FoldAnimationRow || laneKeysOf(row).isEmpty) continue;
        final path = foldRowPath('${entry.layer.internallayerId}', row);
        paths.add(artwork?.propertyPath(path) ?? path);
      }
    }
    return currentGraphChannels(ui, paths);
  }
  return currentGraphChannels(ui, [
    for (final entry in ui.model.layers)
      if (ids.contains(entry.layer.internallayerId))
        for (final row in layerFoldRows(
          entry: entry,
          open: everyFoldPath,
          hasAudio: ui.model.media.hasAudio(entry),
        ))
          if (row is! FoldAnimationRow && laneKeysOf(row).isNotEmpty)
            foldRowPath('${entry.layer.internallayerId}', row),
  ]);
}

/// The keyframe command for one Transform property of the selected layers:
/// [property] is `position`, `scale`, `rotation`, `opacity` or `anchor`, the
/// names the reveal keys use. The rows it keyed are opened in the Timeline, as
/// After Effects' own Alt+Shift chords do. Returns whether it wrote anything.
bool toggleTransformKeys(LumitState app, LumitUiState ui, String property) {
  final paths = <String>[];
  Iterable<String> layerPaths(BridgeLayerEntry entry) sync* {
    for (final group in transformGroups(
      threeD: entry.info.switches.threeD,
      modes: entry.info.axisModes,
      kind: entry.info.kind,
      twoNode: entry.info.camera?.twoNode ?? false,
      light: entry.info.light,
      material: entry.info.material,
      ownColour: entry.info.transform.ownColour != null,
    )) {
      if (group.section == TransformSection.transform &&
          group.axes.first.prop.name.startsWith(property)) {
        yield transformGroupPath(entry.layer.internallayerId.toString(), group);
      }
    }
  }

  final comp = ui.selectedComp;
  if (comp == null) return false;
  final clips = ui.cutClips.value;
  if (clips.isNotEmpty) {
    for (final pick in clips) {
      final owner = ui.model.placement(pick.clip.toString());
      if (owner == null || owner.entry.info.switches.locked) continue;
      final artwork = ui.artworkTargets.read(comp, ui.model, pick);
      if (artwork != null) {
        paths.addAll(layerPaths(artwork.entry).map(artwork.propertyPath));
        continue;
      }
      final clip = owner.clip;
      final pose = clip.placementTransform;
      if (pose == null) continue;
      for (final group in transformGroups(
          threeD: false, modes: pose.modes, kind: clip.pictureKind)) {
        final prop = group.axes.first.prop;
        if (group.section == TransformSection.transform &&
            prop.name.startsWith(property) && clip.parameterOf(prop) != null) {
          paths.add(clip.transformPath(prop));
        }
      }
    }
  } else {
    final ids = ui.selectedLayerIds;
    for (final entry in ui.model.layers) {
      if (ids.contains(entry.layer.internallayerId)) paths.addAll(layerPaths(entry));
    }
  }
  final channels = _targets(ui, paths);
  if (!toggleKeysAtPlayhead(app, ui, channels)) return false;
  if (channels.every((channel) => channel.laneId != null)) return true;
  if (clips.isNotEmpty) {
    ui.requestRevealProperty(clips.first.layer.internallayerId, 'reveal.$property');
  } else {
    for (final id in channels.map((c) => c.entry.layer.internallayerId).toSet()) {
      ui.requestRevealProperty(id, 'reveal.$property');
    }
  }
  return true;
}

/// Animation ▸ Toggle hold keyframe: the key under the playhead holds its
/// value until the next one, or goes back to running straight into it.
///
/// The **out** side, which is the one a hold is about: nothing moves *after*
/// this key. Toggling, so the row is one key rather than two.
MenuEntry toggleHoldRow(LumitState app, LumitUiState ui) {
  final at = keyAtPlayhead(ui);
  final held =
      at != null && at.keys[at.index].interpOut is BridgeSideInterp_Hold;
  return MenuEntry(
    l10n.menuToggleHoldKeyframe,
    at == null
        ? null
        : () {
            if (editKeysAtPlayhead(
              ui,
              (keys, i) => _keyWith(
                keys[i],
                outSide: held
                    ? const BridgeSideInterp.linear()
                    : const BridgeSideInterp.hold(),
              ),
            )) {
              app.notifyDocumentChanged();
            }
          },
    action: 'keyframe.hold.toggle',
    checked: held,
  );
}

MenuEntry keyframeInterpolationRow(
    BuildContext context, LumitState app, LumitUiState ui) {
  final at = keyAtPlayhead(ui);
  return MenuEntry(
    l10n.menuKeyframeInterpolation,
    at == null
        ? null
        : () async {
            final held = [
              for (final at in _heldAtPlayhead(ui)) at.keys[at.index]
            ];
            final ins = {for (final key in held) interpOf(key.interpIn)};
            final outs = {
              for (final key in held) interpOf(key.interpOut, isOut: true)
            };
            final asked = await showKeyframeInterpolationFrb(
              context: context,
              inSide: ins.length == 1 ? ins.single : null,
              outSide: outs.length == 1 ? outs.single : null,
            );
            if (asked == null) return;
            final (:inSide, :outSide) = asked;
            if (inSide == null && outSide == null) return;
            if (editKeysAtPlayhead(
              ui,
              (keys, i) => _keyWith(
                keys[i],
                inSide: inSide == null
                    ? null
                    : sideFor(inSide, keys, i, isOut: false),
                outSide: outSide == null
                    ? null
                    : sideFor(outSide, keys, i, isOut: true),
              ),
            )) {
              app.notifyDocumentChanged();
            }
          },
    action: 'keyframe.interpolation',
  );
}

/// Animation ▸ Keyframe speed…: each side's speed and how far its handle
/// reaches, as numbers.
///
/// Only the numbers typed are written, so a side left alone in the dialogue
/// stays what it was. A side given a number becomes a curve: a straight one
/// keeps the reach its handle already showed, so it looks exactly as it did
/// until the second number is typed too.
MenuEntry keyframeSpeedRow(
    BuildContext context, LumitState app, LumitUiState ui) {
  final at = keyAtPlayhead(ui);
  return MenuEntry(
    l10n.menuKeyframeSpeed,
    at == null
        ? null
        : () async {
            final asked = await showKeyframeSpeedFrb(
              context: context,
              ease: keyEaseOf(at.keys, at.index),
              unit: graphChannelUnit(at.channel),
            );
            if (asked == null || asked.isEmpty) return;
            if (editKeysAtPlayhead(
                ui, (keys, i) => keyWithEase(keys, i, asked))) {
              app.notifyDocumentChanged();
            }
          },
    action: 'keyframe.speed',
  );
}

MenuEntry animateTextRow(LumitState app, LumitUiState ui) =>
    MenuEntry.submenu(l10n.menuAnimateText, textPresetRows(app, ui));

/// Animation ▸ Add expression: an expression on every picked property row,
/// replacing whatever it held.
///
/// It opens the editor a row opens, on the first picked row: showing that
/// row's expression, or the number it reads when it has none, as Set
/// expression does. The value and the reason under the text are that row's.
MenuEntry addExpressionRow(
    BuildContext context, LumitState app, LumitUiState ui) {
  final picked = graphChannels(
    layers: ui.model.layers,
    selected: ui.selectedProperties.value,
    stillPaths: true,
  );
  final channels = picked.where((channel) => !channel.isPath).toList();
  if (picked.length == 1 && picked.single.isShapePath) {
    final channel = picked.single;
    final item = channel.shape!;
    return MenuEntry(
      l10n.menuAddExpression,
      channel.entry.info.switches.locked ? null : () {
        final comp = ui.selectedComp;
        if (comp == null) return;
        editContentExpression(context, comp, channel.entry.layer,
            item.pathExpression, app.notifyDocumentChanged, item: item);
      },
      action: 'expression.add',
    );
  }
  return MenuEntry(
    l10n.menuAddExpression,
    channels.isEmpty
        ? null
        : () {
            final comp = ui.selectedComp;
            if (comp == null) return;
            final first = channels.first;
            final was = first.scalar;
            final layer = first.entry.layer;
            final size = MediaQuery.sizeOf(context);
            void write(Map<GraphChannel, BridgeScalar> edits) {
              commitChannelEdits(edits, replace: true);
              app.notifyDocumentChanged();
            }

            showExpressionEditor(
              context: context,
              // A menu has no row to open over, so it opens mid-window.
              over: Rect.fromLTWH((size.width - 520) / 2, size.height / 3, 520, 0),
              value: was is BridgeScalar_Expression
                  ? was
                  : BridgeScalar_Expression(
                      sampleScalarWithContext(
                              scalar: was,
                              time: ui.timeOn(layer, comp),
                              layer: layer,
                              row: first.expressionRow)
                          .toString(),
                      ui.workspace.defaultExpressionLanguage),
              fresh: was is! BridgeScalar_Expression,
              held: was,
              comp: comp,
              layer: layer,
              row: first.expressionRow,
              decimals: expressionDecimals(first),
              // An expression goes on every picked row. Taking one off
              // leaves a number, which is only the first row's to hold.
              onRemove: () => write(rowWithoutExpression(ui, comp, first)),
              onConvert: (draft) => write(rowAsKeys(ui, comp, first, draft)),
              onCommit: (next) => write({
                for (final channel in channels) channel: next,
              }),
            );
          },
    action: 'expression.add',
  );
}

/// Animation ▸ Track camera: the tracker is an **effect**, so this applies it
/// and presses its own Analyse.
///
/// Only on the two kinds that have footage to track — a solve is keyed to the
/// unaltered source, and a Null has none. A layer that already carries the
/// effect is analysed again rather than given a second one: the row means
/// "track this", and two trackers on one layer is not a thing to have.
MenuEntry trackCameraRow(LumitState app, LumitUiState ui) => MenuEntry(
      l10n.menuTrackCamera,
      onSelection(
        app,
        ui,
        (entry) {
          if (_worn(entry.info, _cameraTrack).isEmpty) {
            entry.layer.addEffect(name: _cameraTrack);
          }
          for (final fx in _worn(entry.layer.getInfo(), _cameraTrack)) {
            try {
              fireEffectAction(
                  layer: entry.layer, effect: fx.id, param: 'analyse');
            } catch (error) {
              app.postNotice(l10n.actionNotStarted, cause: error);
            }
            return;
          }
        },
        when: (entry) => _filmed(entry.info),
      ),
    );

bool _filmed(BridgeLayerInfo info) => switch (info.kind) {
      BridgeLayerKind.footage || BridgeLayerKind.precomp => true,
      BridgeLayerKind.sequence => info.source is ItemReference_Footage,
      _ => false,
    };

const String _cameraTrack = 'camera_track';

/// Animation ▸ Stabilise: adds the effect, whose analysis starts by itself,
/// to each picked clip or selected layer it can steady that has none.
MenuEntry stabiliseRow(LumitState app, LumitUiState ui) {
  final targets = [
    for (final target in selectedEffectTargets(ui, ui.selectedLayers.value))
      if (_steadies(ui, target)) target,
  ];
  return MenuEntry(
    l10n.menuStabilise,
    targets.isEmpty
        ? null
        : () => addEffectsToTargets(app, ui, targets, _stabilise),
    action: 'layer.stabilise',
  );
}

bool _steadies(LumitUiState ui, EffectTarget target) {
  final (:layer, :clip) = target;
  final info =
      ui.model.byId(layer.internallayerId, placement: clip != null)?.info;
  return switch (info?.kind) {
    BridgeLayerKind.footage ||
    BridgeLayerKind.precomp =>
      _worn(info!, _stabilise).isEmpty,
    BridgeLayerKind.sequence => canStabilise(layer: layer, clip: clip),
    _ => false,
  };
}

const String _stabilise = 'stabilise';

Iterable<BridgeEffectInstanceInfo> _worn(BridgeLayerInfo info, String effect) =>
    [
      ...info.effects,
      for (final clip in info.clips) ...clip.effects,
    ].where((fx) => fx.name == effect);

/// The file the save row writes, which a test names, and the open row's file
/// dialogue, which a test replaces: no plugin channel opens a real dialogue in
/// a widget test. With no save picker the row asks for a name and saves into
/// the library, as the panels do.
Future<String?> Function(String suggested)? animationPresetSavePicker;
Future<String?> Function() animationPresetOpenPicker = pickPresetToOpen;

/// Animation ▸ Save animation preset: the selected layer's effect stack
/// written out as the `.lumfx` document the Effects & presets panel's own
/// **Save preset…** writes, through the same engine call.
///
/// The engine hands back the text and never opens a dialogue; where it goes is
/// the picker's business and writing it is Dart's. The preset's display name is
/// its file's stem, as the panel names it, so one saved from here and one saved
/// from there are the same document.
MenuEntry saveAnimationPresetRow(BuildContext context, LumitUiState ui) {
  final layer = ui.selectedLayer.value;
  return MenuEntry(
    l10n.menuSaveAnimationPreset,
    layer == null
        ? null
        : () => saveLayerPreset(context, ui, layer,
            picker: animationPresetSavePicker),
  );
}

/// Animation ▸ Apply animation preset: a saved `.lumfx`, or an After Effects
/// `.ffx`, onto the primary layer only, as one undo step.
///
/// A file that is not a preset at all is a normal thing for a picker to hand
/// back rather than something to shout about.
MenuEntry applyAnimationPresetRow(LumitState app, LumitUiState ui) {
  final layer = ui.selectedLayer.value;
  return MenuEntry(
    l10n.menuApplyAnimationPreset,
    layer == null
        ? null
        : () async {
            final path = await animationPresetOpenPicker();
            if (path != null) {
              await applyPresetFile(app, layer, path, ui.playheadFrame.value);
            }
          },
  );
}

Future<void> applyPresetFile(
    LumitState app, LayerReference layer, String path, int frame) async {
  final String text;
  try {
    text = await readEffectPreset(path: path);
  } catch (_) {
    return;
  }
  asOneUndoStep(app.project, () {
    try {
      layer.pasteEffects(text: text, atFrame: frame);
    } catch (_) {}
  });
  app.notifyDocumentChanged();
}
