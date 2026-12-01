import 'lumit_icons.dart';

const List<(String, String)> glyphPairs = [
  (LumitIcons.visible, LumitIcons.hidden),
  (LumitIcons.audio, LumitIcons.muted),
  (LumitIcons.solo, LumitIcons.soloOff),
  (LumitIcons.lock, LumitIcons.unlocked),
  (LumitIcons.shyOn, LumitIcons.shy),
  (LumitIcons.guide, LumitIcons.guideOff),
  (LumitIcons.effectsSwitch, LumitIcons.effectsSwitchOff),
  (LumitIcons.motionBlur, LumitIcons.motionBlurOff),
  (LumitIcons.flow, LumitIcons.flowOff),
  (LumitIcons.threeD, LumitIcons.threeDOff),
  (LumitIcons.adjustment, LumitIcons.adjustmentOff),
  (LumitIcons.collapseTransformations, LumitIcons.collapseTransformationsOff),
  (LumitIcons.modes, LumitIcons.modesOff),
  (LumitIcons.parent, LumitIcons.parentOff),
  (LumitIcons.matte, LumitIcons.matteOff),
  (LumitIcons.pause, LumitIcons.play),
  (LumitIcons.loop, LumitIcons.playOnce),
  (LumitIcons.fitOn, LumitIcons.fit),
  (LumitIcons.snap, LumitIcons.snapOff),
  (LumitIcons.renderTimeOn, LumitIcons.renderTime),
  (LumitIcons.stopwatchOn, LumitIcons.stopwatch),
  (LumitIcons.selectedKey, LumitIcons.animated),
  (LumitIcons.addKeyOn, LumitIcons.addKey),
  (LumitIcons.link, LumitIcons.unlink),
  (LumitIcons.autoRipple, LumitIcons.autoRippleOff),
  (LumitIcons.crossfade, LumitIcons.crossfadeOff),
  (LumitIcons.quantise, LumitIcons.quantiseOff),
  (LumitIcons.speed, LumitIcons.speedOff),
  (LumitIcons.graph, LumitIcons.graphOff),
  (LumitIcons.eyedropperOn, LumitIcons.eyedropper),
  (LumitIcons.pointPickerOn, LumitIcons.pointPicker),
  (LumitIcons.pickAddOn, LumitIcons.pickAdd),
  (LumitIcons.pickSubtractOn, LumitIcons.pickSubtract),
  (LumitIcons.starOn, LumitIcons.star),
  (LumitIcons.puppetPinOn, LumitIcons.puppetPin),
  (LumitIcons.paint, LumitIcons.paintOff),
  (LumitIcons.fitToViewOn, LumitIcons.fitToView),
  (LumitIcons.transparency, LumitIcons.transparencyOff),
  (LumitIcons.grid, LumitIcons.gridOff),
  (LumitIcons.layerControls, LumitIcons.layerControlsOff),
  (LumitIcons.exposure, LumitIcons.exposureOff),
  (LumitIcons.footage, LumitIcons.footageOff),
  (LumitIcons.still, LumitIcons.stillOff),
  (LumitIcons.proxy, LumitIcons.proxyOff),
  (LumitIcons.heal, LumitIcons.healOff),
  (LumitIcons.autoWire, LumitIcons.autoWireOff),
  (LumitIcons.invert, LumitIcons.invertOff),
];

final Map<String, (String, String)> _pairOf = {
  for (final pair in glyphPairs) ...{pair.$1: pair, pair.$2: pair},
};

String glyphFor(String glyph, {required bool on}) {
  final pair = _pairOf[glyph];
  return pair == null ? glyph : (on ? pair.$1 : pair.$2);
}
