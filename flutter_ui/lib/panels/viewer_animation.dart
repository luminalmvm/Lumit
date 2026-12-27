import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../state/ui_state.dart';
import '../state/comp_time.dart' show timeOfFrame;
import 'animation_lanes.dart';
import 'graph_maths.dart' show rationalSeconds;
import 'keyframe_controls_frb.dart' show scalarWithValueAt;

BridgeScalar viewerValue(LumitUiState ui, String owner, BridgeScalar scalar,
    double value, CompositionReference comp, int frame) {
  BridgeScalar write(BridgeScalar curve, double v) =>
      scalarWithValueAt(curve, v, comp, frame);
  if (scalar is! BridgeScalar_Layered) return write(scalar, value);
  final id = ui.animationTargets
      .within(owner, scalar.lanes.map((lane) => lane.id.toString()));
  return editStackResult(
      scalar, rationalSeconds(timeOfFrame(comp, frame)), id, value, write);
}
