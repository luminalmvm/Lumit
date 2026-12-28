import 'package:uuid/uuid.dart';

import '../src/rust/api/assets.dart' show BridgeColourRgba, BridgeSolidDef;
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/palettes.dart';
import '../src/rust/api/project.dart';
import '../state/property_changes.dart';
import '../state/ui_state.dart' show LumitUiState;
import '../widgets/colour_picker.dart' show PickedColour;
import 'animation_lanes.dart';
import 'artwork_edit_target.dart';
import 'artwork_target.dart' show selectedViewerClip;
import 'graph_channels.dart';
import 'graph_edits.dart' show commitChannelEdits;
import 'graph_maths.dart' show keysWithKeyOnCurve, rationalSeconds;
import 'keyframe_controls_frb.dart' show keysOfScalar;
import 'layer_fold_frb.dart';
import 'preset_actions.dart' show presetChannels;
import 'shape_entries.dart';
import 'shape_target.dart';

class ColourSpot {
  final LayerReference layer;
  final ArtworkEditTarget? artwork;
  final UuidValue owner;
  final String slot;

  const ColourSpot(this.layer, this.artwork, this.owner, this.slot);

  BridgeColourSpot get still => BridgeColourSpot(owner: owner, slot: slot);

  BridgeColourSpot on(LayerReference copy) => BridgeColourSpot(
      owner: owner == layer.internallayerId
          ? copy.internallayerId
          : artwork?.member(copy, owner) ?? owner,
      slot: slot);
}

class ColourTargets {
  final List<GraphChannel> channels;
  final List<ColourSpot> texts;
  final List<(LayerReference, BridgeSolidDef)> solids;

  const ColourTargets(this.channels, this.texts, this.solids);

  List<ColourSpot> get spots => [
        for (final channel in channels)
          if (colourPartOf(channel) == 0)
            if (_spotOf(channel) case final spot?) spot,
        ...texts,
      ];
}

ColourSpot? _spotOf(GraphChannel channel) {
  final native = channel.artwork?.source ?? channel;
  if (native.clip != null || native.laneOwner != null) return null;
  final target = channel.artwork?.target;
  final layer = target?.layer ?? channel.entry.layer;
  if (native.shape case final item?) {
    final slot = switch (native.shapeValue) {
      ShapeValue.fillColour => 'fill',
      ShapeValue.strokeColour => 'stroke',
      ShapeValue.gradientColour => 'gradient',
      _ => null,
    };
    return slot == null ? null : ColourSpot(layer, target, item.id, slot);
  }
  if (native.prop?.name.startsWith('ownColour') ?? false) {
    return channel.entry.info.kind == BridgeLayerKind.text || target != null
        ? ColourSpot(layer, target, layer.internallayerId, 'fill')
        : null;
  }
  return switch ((native.effect, native.param)) {
    (final effect?, final param?) =>
      ColourSpot(layer, target, effect.id, param.id),
    _ => null,
  };
}

ColourTargets colourTargets(LumitUiState ui) {
  final picked = [
    for (final channel in presetChannels(ui))
      if (colourPartOf(channel) != null) channel
  ];
  if (picked.isNotEmpty) return ColourTargets(picked, const [], const []);

  final paths = <String>[];
  final texts = <ColourSpot>[];
  final solids = <(LayerReference, BridgeSolidDef)>[];
  void fillsOf(LayerReference layer, BridgeLayerInfo info,
      ArtworkEditTarget? artwork, Set<UuidValue>? items) {
    if (info.switches.locked) return;
    final id = layer.internallayerId;
    void add(String path) => paths.add(artwork?.propertyPath(path) ?? path);
    final fill = info.effects
        .where((e) => e.name == 'fill' && e.enabled)
        .lastOrNull;
    if (fill != null) {
      add('${effectPath(id.toString(), fill.id.toString())}/colour');
    } else if (info.kind == BridgeLayerKind.shape) {
      for (final item in info.shapeContents.items) {
        if (item.fill == null ||
            item.fillHidden ||
            items != null && !items.contains(item.id)) {
          continue;
        }
        add('${contentsPath(id.toString())}/${item.id}/${ShapeValue.fillColour.name}');
      }
    } else if (info.transform.ownColour case final own?
        when [own.r, own.g, own.b]
            .any((s) => s.baseCurve is! BridgeScalar_Static)) {
      add('${transformPath(id.toString())}/${BridgeTransformProp.ownColourR.name}');
    } else if (info.kind == BridgeLayerKind.text) {
      texts.add(ColourSpot(layer, artwork, id, 'fill'));
    } else if (info.solidSource case final solid? when artwork == null) {
      solids.add((layer, solid));
    }
  }

  final comp = ui.selectedComp;
  final clip = selectedViewerClip(ui);
  if (clip != null && comp != null) {
    final artwork = ui.artworkTargets.read(comp, ui.model, clip);
    if (artwork != null && !artwork.owner.info.switches.locked) {
      fillsOf(artwork.layer, artwork.info, artwork, null);
    }
  } else {
    for (final layer in ui.selectedLayers.value) {
      final entry = ui.model.byId(layer.internallayerId);
      if (entry == null) continue;
      fillsOf(entry.layer, entry.info, null,
          shapeTargets(ui, only: layer.internallayerId).firstOrNull?.items);
    }
  }
  return ColourTargets([
    for (final channel in currentGraphChannels(ui, paths))
      if (colourPartOf(channel) != null) channel
  ], texts, solids);
}

bool _onSpots(LumitUiState ui, List<ColourSpot> spots,
    bool Function(LayerReference layer, List<ColourSpot> spots) write,
    {bool Function(PropertyChanges changes)? first}) {
  if (spots.isEmpty) return false;
  final byLayer = <LayerReference, List<ColourSpot>>{};
  for (final spot in spots) {
    (byLayer[spot.layer] ??= []).add(spot);
  }
  return PropertyChanges.run(spots.first.layer, (changes) {
    var wrote = first?.call(changes) ?? false;
    for (final held in byLayer.values) {
      final artwork = held.first.artwork;
      if (artwork == null) {
        wrote = write(changes.bind(held.first.layer), held) || wrote;
      } else {
        artwork.edit((layer) => wrote = write(layer, held) || wrote,
            changes: changes);
      }
    }
    return wrote;
  }, scope: ui.propertyScope);
}

bool giveColour(LumitUiState ui, PickedColour shown) {
  final light = shown.inLinear;
  final parts = [light.r, light.g, light.b];
  final frame = ui.playheadFrame.value.toDouble();
  final (num, den) = ui.model.fpsExact;
  final targets = colourTargets(ui);
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in targets.channels) {
    final part = colourPartOf(channel)!;
    final native = channel.artwork?.source ?? channel;
    final multiplies = native.laneOwner?.stored.lane(native.laneId ?? '')?.blend ==
        BridgeLaneBlend.multiply;
    final value = parts[part] * (multiplies ? 100 : 1);
    final keys = keysOfScalar(native.scalar) ?? const <BridgeKeyframe>[];
    if (keys.isEmpty) {
      if (native.isStatic) edits[channel] = BridgeScalar.static_(value);
      continue;
    }
    final time = timeOfSubframe(frame, num, den, channel.on);
    final at = channel.artwork?.target.clock.sourceTime(time) ?? time;
    bool here(BridgeKeyframe key) =>
        (rationalSeconds(key.time) - rationalSeconds(at)).abs() < 0.0005;
    edits[channel] = BridgeScalar.keyframed([
      for (final key in keys.any(here) ? keys : keysWithKeyOnCurve(keys, at))
        here(key)
            ? BridgeKeyframe(
                time: key.time,
                value: value,
                interpIn: key.interpIn,
                interpOut: key.interpOut)
            : key
    ]);
  }
  var gave = targets.texts.isEmpty
      ? edits.isNotEmpty && commitChannelEdits(edits, sourceKeys: true)
      : _onSpots(
          ui,
          targets.texts,
          (layer, spots) => layer.paintColours(
              spots: [for (final spot in spots) spot.on(layer)],
              r: light.r,
              g: light.g,
              b: light.b),
          first: (changes) =>
              edits.isNotEmpty &&
              commitChannelEdits(edits, changes: changes, sourceKeys: true));
  if (targets.solids.isNotEmpty) {
    asOneUndoStep(
        ProjectReference(
            internalid: targets.solids.first.$1.internalprojectId), () {
      for (final (layer, solid) in targets.solids) {
        layer.setSolidSettings(
            definition: BridgeSolidDef(
                name: solid.name,
                colour: BridgeColourRgba(
                    r: light.r, g: light.g, b: light.b, a: solid.colour.a),
                width: solid.width,
                height: solid.height),
            allLayers: false);
      }
    });
    gave = true;
  }
  return gave;
}

BridgeColourLink? selectedColourLink(LumitUiState ui) {
  final spot = colourTargets(ui).spots.firstOrNull;
  if (spot == null) return null;
  try {
    return spot.layer.colourLink(spot: spot.still);
  } catch (_) {
    return null;
  }
}

bool linkColour(LumitUiState ui, UuidValue palette, UuidValue colour) =>
    _onSpots(
        ui,
        colourTargets(ui).spots,
        (layer, spots) => layer.linkColours(
            spots: [for (final spot in spots) spot.on(layer)],
            link: BridgeColourLink(palette: palette, colour: colour)));

bool unlinkColours(LumitUiState ui) => _onSpots(
    ui,
    colourTargets(ui).spots,
    (layer, spots) => layer
        .linkColours(spots: [for (final spot in spots) spot.on(layer)]));
