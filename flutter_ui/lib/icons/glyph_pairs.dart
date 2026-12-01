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
  (LumitIcons.pause, LumitIcons.play),
  (LumitIcons.selectedKey, LumitIcons.animated),
  (LumitIcons.link, LumitIcons.unlink),
];

final Map<String, (String, String)> _pairOf = {
  for (final pair in glyphPairs) ...{pair.$1: pair, pair.$2: pair},
};

String glyphFor(String glyph, {required bool on}) {
  final pair = _pairOf[glyph];
  return pair == null ? glyph : (on ? pair.$1 : pair.$2);
}
