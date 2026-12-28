import '../src/rust/api/effect.dart';
import '../state/ui_state.dart' show LumitUiState;
import '../widgets/colour_picker.dart' show PickedColour;
import 'graph_channels.dart';
import 'graph_edits.dart' show commitChannelEdits;
import 'graph_maths.dart' show keysWithKeyOnCurve, rationalSeconds;
import 'keyframe_controls_frb.dart' show keysOfScalar;
import 'layer_fold_frb.dart' show isColourValue, timeOfSubframe;
import 'preset_actions.dart' show presetChannels;

int? _colourPart(GraphChannel channel) {
  final native = channel.artwork?.source ?? channel;
  final shape = native.shapeValue;
  final colour = shape != null
      ? isColourValue(shape)
      : native.effect?.values.any((v) =>
              v.id == native.param?.id &&
              v.value is BridgeEffectValue_Colour) ??
          false;
  if (!colour) return null;
  final part = int.tryParse(channel.id.substring(channel.id.lastIndexOf('#') + 1));
  return part != null && part < 3 ? part : null;
}

bool giveColour(LumitUiState ui, PickedColour shown) {
  final light = shown.inLinear;
  final parts = [light.r, light.g, light.b];
  final frame = ui.playheadFrame.value.toDouble();
  final (num, den) = ui.model.fpsExact;
  final edits = <GraphChannel, BridgeScalar>{};
  for (final channel in presetChannels(ui)) {
    final part = _colourPart(channel);
    if (part == null) continue;
    final native = channel.artwork?.source ?? channel;
    final keys = keysOfScalar(native.scalar) ?? const <BridgeKeyframe>[];
    if (keys.isEmpty) {
      if (native.isStatic) edits[channel] = BridgeScalar.static_(parts[part]);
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
                value: parts[part],
                interpIn: key.interpIn,
                interpOut: key.interpOut)
            : key
    ]);
  }
  return edits.isNotEmpty && commitChannelEdits(edits, sourceKeys: true);
}
