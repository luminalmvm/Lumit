import 'dart:typed_data';

import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart' show ProjectReference;
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/staged_edit.dart';
import 'package:uuid/uuid.dart';

import '../state/comp_time.dart'
    show sampledColour, sampledScalar, timeOfFrame;
import 'clip_artwork_binding.dart';
import 'gradient_ramp.dart';
import 'gradient_stops_popover.dart';
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'layer_fold_frb.dart';
import 'shape_entries.dart';

const _defaultEnd = BridgeColourRgba(r: 0, g: 0, b: 0, a: 1);

String shapeRampId(LayerReference layer, UuidValue item,
        {required bool outline}) =>
    '${layer.internallayerId}/contents/$item/'
    '${outline ? 'strokeGradientStops' : 'gradientStops'}';

GradientRamp shapeRampOf(
    LumitUiState ui, LayerReference layer, BridgeShapeItem i,
    {ClipArtworkBinding? artwork}) {
  final comp = ui.selectedComp;
  final time = artwork != null
      ? timeOfFrame(artwork.source, artwork.playhead.value)
      : comp == null
          ? null
          : ui.timeOn(layer, comp);
  double now(BridgeScalar scalar) => switch (scalar) {
        BridgeScalar_Static(:final field0) => field0,
        _ when time == null => 100,
        _ => sampledScalar(scalar, time, on: layer),
      };
  BridgeColourRgba colour(BridgeColour c) {
    final v = time == null
        ? [now(c.r), now(c.g), now(c.b), now(c.a)]
        : sampledColour(c, time, layer);
    return BridgeColourRgba(r: v[0], g: v[1], b: v[2], a: v[3]);
  }

  RampStop stop(BridgeGradientStop s) => RampStop(
        stored: s,
        position: now(s.position),
        colour: colour(s.colour),
        opacity: now(s.opacity),
        midpoint: s.midpoint,
      );
  double middle(int end) => i.gradientMidpoints.elementAtOrNull(end) ?? 50;
  final mixing = rampMixing(ui, layer);
  return GradientRamp(
    start: stop(BridgeGradientStop(
      position: i.gradientStartPosition,
      colour: i.fill ?? stillColour(_defaultEnd),
      opacity: i.gradientStartOpacity,
      midpoint: middle(0),
    )),
    end: stop(BridgeGradientStop(
      position: i.gradientEndPosition,
      colour: i.gradientColour ?? stillColour(_defaultEnd),
      opacity: i.gradientEndOpacity,
      midpoint: middle(1),
    )),
    between: [for (final s in i.gradientStops) stop(s)],
    choice: i.gradientMixing.clamp(0, 3),
    project: mixing.project,
    display: mixing.display,
  );
}

final StagedEdit _tick = StagedEdit();

RampEdits shapeRampEdits(LumitUiState ui, LayerReference layer, UuidValue item,
    {required bool outline,
    required void Function() onChanged,
    ClipArtworkBinding? artwork}) {
  void write(GradientRamp ramp) {
    final comp = artwork?.source ?? ui.selectedComp;
    BridgeScalar key(BridgeScalar was, double to) => comp == null
        ? was
        : artwork == null
            ? scalarWithValueAt(
                was, to, onClock(comp, layer), ui.playheadFrame.value)
            : scalarWithValueAt(was, to, comp, artwork.playhead.value);
    final start = ramp.start.written(key), end = ramp.end.written(key);
    BridgeShapeItem painted(BridgeShapeItem i) => shapeItemWith(
          i,
          fill: start.colour,
          gradientColour: end.colour,
          gradientStartOpacity: start.opacity,
          gradientEndOpacity: end.opacity,
          gradientStartPosition: start.position,
          gradientEndPosition: end.position,
          gradientMidpoints:
              Float64List.fromList([start.midpoint, end.midpoint]),
          gradientStops: [for (final s in ramp.between) s.written(key)],
          gradientMixing: ramp.choice,
        );
    List<BridgeShapeEntry> change(List<BridgeShapeEntry> entries) =>
        entries.withItem(
            item,
            (i) => outline
                ? shapeOutlineFrom(i, painted(shapeOutlineAsFill(i)))
                : painted(i));
    if (artwork == null) {
      layer.setShapeContents(
          contents: change(layer.getShapeContents()), at: null);
    } else {
      artwork.editShapeContents(change);
    }
  }

  return RampEdits(
    onCancel: _tick.cancel,
    onPreview: (ramp) => _tick.tick(
        ProjectReference(internalid: layer.internalprojectId),
        () => write(ramp)),
    onCommit: (ramp) {
      try {
        write(ramp);
        onChanged();
      } catch (_) {}
      _tick.cancel();
    },
  );
}
