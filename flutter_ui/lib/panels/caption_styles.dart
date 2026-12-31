// Caption styles: the looks that come with Lumit, the ones a person saves,
// putting one on a caption layer, and the tile that shows each.
//
// A style is nothing but a text document: font, fill, outline, plate and the
// animators that follow the words. Putting one on a caption layer writes that
// document and keeps the layer's box width, its place and its captions, so a
// restyle never loses a word's timing.

import 'dart:math' as math;
import 'dart:typed_data' show Float32List;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';

import '../l10n/strings.dart';
import '../state/text_documents.dart';
import '../state/workspace.dart';
import '../widgets/controls.dart';
import 'layer_fold_frb.dart' show asOneUndoStep;
import 'text_animation_presets.dart';
import 'text_animator_rows_frb.dart';

enum CaptionStyle {
  plain,
  box,
  highlight,
  karaoke,
  reveal,
  pop,
  wordBox,
  oneWord;

  String get title => switch (this) {
        plain => l10n.captionStylePlain,
        box => l10n.captionStyleBox,
        highlight => l10n.captionStyleHighlight,
        reveal => l10n.captionStyleReveal,
        karaoke => l10n.captionStyleKaraoke,
        pop => l10n.captionStylePop,
        wordBox => l10n.captionStyleWordBox,
        oneWord => l10n.captionStyleOneWord,
      };
}

const BridgeColourRgba _white = BridgeColourRgba(r: 1, g: 1, b: 1, a: 1);
const BridgeColourRgba _black = BridgeColourRgba(r: 0, g: 0, b: 0, a: 1);

/// [style]'s look for a composition [height] pixels tall: a size that reads
/// at that height, the bundled Inter, and the animators it is made of. The
/// box is the engine's to fit to the composition.
BridgeTextDocument captionLook(CaptionStyle style, {required int height}) {
  final h = height <= 0 ? 1080.0 : height.toDouble();
  final size = (h *
          switch (style) {
            CaptionStyle.oneWord => 0.1,
            CaptionStyle.wordBox => 0.058,
            _ => 0.052,
          })
      .roundToDouble();
  final heavy = style == CaptionStyle.wordBox || style == CaptionStyle.oneWord;
  var text = plainTextStyle.copyWith(
    family: 'Inter',
    face: heavy ? 'Black' : 'Bold',
    kerning: BridgeKerning.metrics,
    caps: style == CaptionStyle.wordBox ? BridgeCaps.all : BridgeCaps.normal,
  );
  text = style == CaptionStyle.box
      ? text.copyWith(
          plateOn: true,
          plateLines: true,
          platePadding: (size * 0.22).roundToDouble(),
          plateRadius: (size * 0.12).roundToDouble(),
        )
      : text.copyWith(
          strokeOn: true,
          stroke: _black,
          strokeWidth: math.max(1, (size * 0.08).roundToDouble()),
          strokeOver: false,
        );
  CaptionAnimationPreset? preset = switch (style) {
    CaptionStyle.highlight => CaptionAnimationPreset.highlightWord,
    CaptionStyle.karaoke => CaptionAnimationPreset.karaoke,
    CaptionStyle.reveal => CaptionAnimationPreset.reveal,
    CaptionStyle.pop ||
    CaptionStyle.oneWord =>
      CaptionAnimationPreset.popWordsIn,
    CaptionStyle.wordBox => CaptionAnimationPreset.boxWord,
    _ => null,
  };
  return BridgeTextDocument(
    text: '',
    size: size,
    fill: _white,
    pathOffset: const BridgeScalar.static_(0),
    animators: [
      if (preset != null) captionPresetAnimator(preset),
      _emphasis(style),
    ],
    style: text,
    paragraph: plainParagraphStyle.copyWith(
        align: BridgeTextAlign.centre, vertical: BridgeVerticalAlign.bottom),
  );
}

/// The animator every built-in look ends with: a word picked out by hand
/// takes a colour. Yellow, or orange where yellow already marks the word
/// being said.
BridgeTextAnimator _emphasis(CaptionStyle style) {
  final fresh = freshTextAnimator(l10n.textAnimatorFollowsEmphasis);
  final timed =
      style == CaptionStyle.highlight || style == CaptionStyle.karaoke;
  return animatorWith(fresh,
      selector: selectorWith(fresh.selector,
          mode: BridgeSelectorMode.emphasis, basis: BridgeSelectorBasis.words),
      fillR: const BridgeScalar.static_(0),
      fillG: BridgeScalar.static_(timed ? -0.5 : -0.2),
      fillB: const BridgeScalar.static_(-0.9));
}

class SavedCaptionStyle {
  final String name;
  final BridgeTextDocument look;

  final bool single;
  const SavedCaptionStyle(this.name, this.look, {this.single = false});
}

class CaptionLookChoice {
  final CaptionStyle? builtIn;
  final SavedCaptionStyle? saved;
  const CaptionLookChoice.builtIn(CaptionStyle this.builtIn) : saved = null;
  const CaptionLookChoice.saved(SavedCaptionStyle this.saved) : builtIn = null;

  String get key => builtIn?.name ?? 'saved:${saved!.name}';
  String get title => builtIn?.title ?? saved!.name;

  bool get single =>
      builtIn == CaptionStyle.oneWord || (saved?.single ?? false);

  BridgeTextDocument look({required int height}) =>
      saved?.look ?? captionLook(builtIn!, height: height);
}

List<CaptionLookChoice> captionLookChoices(Workspace workspace) => [
      for (final style in CaptionStyle.values) CaptionLookChoice.builtIn(style),
      for (final saved in savedCaptionStyles(workspace))
        CaptionLookChoice.saved(saved),
    ];

CaptionLookChoice captionLookChoice(Workspace workspace, String? key) {
  for (final choice in captionLookChoices(workspace)) {
    if (choice.key == key) return choice;
  }
  return const CaptionLookChoice.builtIn(CaptionStyle.plain);
}

/// Restyle caption [layer] as [choice], as one undo step. Its box width, its
/// place and its captions stay.
void applyCaptionLook(
  ProjectReference? project,
  CompositionReference comp,
  LayerReference layer,
  CaptionLookChoice choice,
) {
  final now = layer.getText();
  final captions = layer.captions();
  if (now == null || captions == null) return;
  var limits = captions.limits;
  if (choice.single) {
    limits = limits.copyWith(words: 1, lines: 1);
  }
  final look = choice.look(height: comp.getSettings().height);
  final leading = look.style.leading ?? look.size * 1.2;
  final document = look.copyWith(
    text: now.text,
    paragraph: look.paragraph.copyWith(
      boxWidth: now.paragraph.boxWidth,
      boxHeight: leading * limits.lines,
      vertical: BridgeVerticalAlign.bottom,
    ),
  );
  asOneUndoStep(project, () {
    layer.setText(document: document);
    if (limits != captions.limits) {
      layer.setCaptionLimits(limits: limits, rebuild: true);
    }
  }, name: 'Edit captions');
}

/// The key of the look [document] is wearing, when it is exactly one of
/// [choices], for the tile to outline. Size, font, colours and animators
/// count; the box does not, since every layer's is its own.
String? captionLookKeyOf(
    BridgeTextDocument document, List<CaptionLookChoice> choices,
    {required int height}) {
  final worn = _lookKey(document);
  for (final choice in choices) {
    final candidate=choice.look(height:height);
    if(_lookKey(candidate)==worn && candidate.animators.length==document.animators.length &&
       candidate.animators.indexed.every((pair)=>pair.$2.selector.mode==document.animators[pair.$1].selector.mode && pair.$2.name==document.animators[pair.$1].name)){return choice.key;}
  }
  return null;
}

String _lookKey(BridgeTextDocument d) => _encodeLook(d).toString();

extension CaptionLimitsCopy on BridgeCaptionLimits {
  BridgeCaptionLimits shortest(num seconds) {
    final ms = (seconds * 1000).round();
    return copyWith(minDurationMs: ms, maxDurationMs: maxDurationMs < ms ? ms : null);
  }

  BridgeCaptionLimits longest(num seconds) {
    final ms = (seconds * 1000).round();
    return copyWith(maxDurationMs: ms, minDurationMs: minDurationMs > ms ? ms : null);
  }

  BridgeCaptionLimits copyWith({
    int? charsPerLine,
    int? lines,
    int? words,
    int? minDurationMs,
    int? maxDurationMs,
    int? gapFrames,
    int? fillGapsUpToMs,
    int? pauseMs,
    bool? balanceLines,
    bool? splitOnSpeaker,
    int? splitPunctuation,
    int? removePunctuation,
    int? readingSpeed,
    BridgeSpeakerLabels? speakerLabels,
  }) =>
      BridgeCaptionLimits(
        charsPerLine: charsPerLine ?? this.charsPerLine,
        lines: lines ?? this.lines,
        words: words ?? this.words,
        minDurationMs: minDurationMs ?? this.minDurationMs,
        maxDurationMs: maxDurationMs ?? this.maxDurationMs,
        gapFrames: gapFrames ?? this.gapFrames,
        fillGapsUpToMs: fillGapsUpToMs ?? this.fillGapsUpToMs,
        readingSpeed: readingSpeed ?? this.readingSpeed,
        splitOnSpeaker: splitOnSpeaker ?? this.splitOnSpeaker,
        splitPunctuation: splitPunctuation ?? this.splitPunctuation,
        removePunctuation: removePunctuation ?? this.removePunctuation,
        pauseMs: pauseMs ?? this.pauseMs,
        balanceLines: balanceLines ?? this.balanceLines,
        speakerLabels: speakerLabels ?? this.speakerLabels,
      );
}

const _origin=BridgeRational(num:0,den:1);
final _motions=Expando<Map<String,List<BridgeTextAnimator>>>();

Future<void> loadCaptionStyles(Workspace workspace, {Map? additional}) async {
  final cache=_motions[workspace]??={};
  final keys=workspace.captionStyles.map((s)=>s['motion']).whereType<String>().toSet();
  if(additional?['motion'] case final String key)keys.add(key);
  cache.removeWhere((key,_)=>!keys.contains(key));
  for(final key in keys){
    if(!cache.containsKey(key)){
      try {
        cache[key]=await textAnimatorsFromJson(json:key,at:_origin);
      } catch (_) {
        continue;
      }
    }
  }
}

BridgeTextDocument storedCaptionLook(Workspace workspace,Map<String,dynamic> raw) =>
    _decodeLook(raw['look'] as Map<String,dynamic>).copyWith(animators:_motions[workspace]?[raw['motion']]);

List<SavedCaptionStyle> savedCaptionStyles(Workspace workspace) => [
      for (final raw in workspace.captionStyles)
        if (raw['name'] case final String name)
          if (raw['look'] is Map<String, dynamic>)
            SavedCaptionStyle(name, storedCaptionLook(workspace,raw),
                single: raw['single'] == true),
    ];

Future<void> saveCaptionStyle(Workspace workspace, String name, LayerReference layer) async {
  final look = layer.getText();
  if (look == null) return;
  final motion=await textAnimatorsToJson(animators:look.animators,from:_origin);
  (_motions[workspace]??={})[motion]=look.animators;
  workspace.setCaptionStyles([
    for (final raw in workspace.captionStyles)
      if (raw['name'] != name) raw,
    {
      'name': name,
      'single': layer.captions()?.limits.words == 1,
      'motion':motion,
      'look': _encodeLook(look),
    },
  ]);
}

void renameCaptionStyle(Workspace workspace, String from, String to) =>
    workspace.setCaptionStyles([
      for (final raw in workspace.captionStyles)
        if (raw['name'] == from)
          {...raw, 'name': to}
        else if (raw['name'] != to)
          raw,
    ]);

void deleteCaptionStyle(Workspace workspace, String name) =>
    workspace.setCaptionStyles([
      for (final raw in workspace.captionStyles)
        if (raw['name'] != name) raw,
    ]);

List<double> _rgba(BridgeColourRgba c) => [c.r, c.g, c.b, c.a];
BridgeColourRgba _colour(Object? raw, BridgeColourRgba fallback) =>
    raw is List && raw.length == 4 && raw.every((v) => v is num)
        ? BridgeColourRgba(
            r: (raw[0] as num).toDouble(),
            g: (raw[1] as num).toDouble(),
            b: (raw[2] as num).toDouble(),
            a: (raw[3] as num).toDouble())
        : fallback;

BridgeScalar _scalarOf(Object? raw, double fallback) => switch (raw) {
      num() => BridgeScalar.static_(raw.toDouble()),
      {'expression': final String text, 'language': final String language} =>
        BridgeScalar.expression(
            text,
            BridgeExpressionLanguage.values.asNameMap()[language] ??
                BridgeExpressionLanguage.javaScript),
      _ => BridgeScalar.static_(fallback),
    };

Map<String, dynamic> _encodeLook(BridgeTextDocument d) {
  final s = d.style;
  return {
    'size': d.size,
    'fill': _rgba(d.fill),
    'align': d.paragraph.align.name,
    'style': {
      'family': s.family,
      if (s.emojiFamily != null) 'emojiFamily': s.emojiFamily,
      'face': s.face,
      if (s.axes.isNotEmpty)
        'axes': {for (final axis in s.axes) axis.tag: axis.value},
      'axis_spacing': s.axisSpacing.name,
      'leading': s.leading,
      'kerning': s.kerning.name,
      'tracking': s.tracking,
      'scale_x': s.scaleX,
      'scale_y': s.scaleY,
      'baseline_shift': s.baselineShift,
      'caps': s.caps.name,
      'script': s.script.name,
      'faux_bold': s.fauxBold,
      'faux_italic': s.fauxItalic,
      'ligatures': s.ligatures,
      if (s.features.isNotEmpty) 'features': s.features,
      'fill_on': s.fillOn,
      'stroke_on': s.strokeOn,
      'stroke': _rgba(s.stroke),
      'stroke_width': s.strokeWidth,
      'stroke_over': s.strokeOver,
      'strokes_together': s.strokesTogether,
      'plate_on': s.plateOn,
      'plate': _rgba(s.plate),
      'plate_padding': s.platePadding,
      'plate_radius': s.plateRadius,
      'plate_lines': s.plateLines,
    },
  };
}

BridgeTextDocument _decodeLook(Map<String, dynamic> j) {
  double number(Map<String, dynamic> m, String key, double fallback) =>
      (m[key] as num?)?.toDouble() ?? fallback;
  bool flag(Map<String, dynamic> m, String key, bool fallback) =>
      m[key] is bool ? m[key] as bool : fallback;
  T named<T extends Enum>(List<T> values, Object? raw, T fallback) =>
      values.asNameMap()[raw] ?? fallback;
  final s = j['style'] is Map<String, dynamic>
      ? j['style'] as Map<String, dynamic>
      : const <String, dynamic>{};
  const p = plainTextStyle;
  final style = BridgeTextStyle(
    family: s['family'] is String ? s['family'] as String : p.family,
    emojiFamily: s['emojiFamily'] is String ? s['emojiFamily'] as String : null,
    face: s['face'] is String ? s['face'] as String : p.face,
    axes: [
      if (s['axes'] case final Map<String, dynamic> axes)
        for (final MapEntry(:key, :value) in axes.entries)
          if (value is num)
            BridgeFontAxisValue(tag: key, value: value.toDouble()),
    ],
    axisSpacing:
        named(BridgeAxisSpacing.values, s['axis_spacing'], p.axisSpacing),
    leading: (s['leading'] as num?)?.toDouble(),
    kerning: named(BridgeKerning.values, s['kerning'], p.kerning),
    tracking: number(s, 'tracking', p.tracking),
    scaleX: number(s, 'scale_x', p.scaleX),
    scaleY: number(s, 'scale_y', p.scaleY),
    baselineShift: number(s, 'baseline_shift', p.baselineShift),
    caps: named(BridgeCaps.values, s['caps'], p.caps),
    script: named(BridgeScript.values, s['script'], p.script),
    fauxBold: flag(s, 'faux_bold', p.fauxBold),
    fauxItalic: flag(s, 'faux_italic', p.fauxItalic),
    ligatures: flag(s, 'ligatures', p.ligatures),
    features: [
      for (final f in s['features'] is List ? s['features'] as List : const [])
        if (f is String) f,
    ],
    fillOn: flag(s, 'fill_on', p.fillOn),
    strokeOn: flag(s, 'stroke_on', p.strokeOn),
    stroke: _colour(s['stroke'], p.stroke),
    strokeWidth: number(s, 'stroke_width', p.strokeWidth),
    strokeOver: flag(s, 'stroke_over', p.strokeOver),
    strokesTogether: flag(s, 'strokes_together', p.strokesTogether),
    plateOn: flag(s, 'plate_on', p.plateOn),
    plate: _colour(s['plate'], p.plate),
    platePadding: number(s, 'plate_padding', p.platePadding),
    plateRadius: number(s, 'plate_radius', p.plateRadius),
    plateLines: flag(s, 'plate_lines', p.plateLines),
  );
  BridgeRangeSelector selector(Map<String, dynamic> raw) {
    final fresh = freshSelector();
    var out = selectorWith(fresh,
        basis: named(BridgeSelectorBasis.values, raw['basis'], fresh.basis),
        shape: named(BridgeSelectorShape.values, raw['shape'], fresh.shape),
        mode: named(BridgeSelectorMode.values, raw['mode'], fresh.mode),
        ease: number(raw, 'ease', fresh.ease),
        kind: named(BridgeSelectorKind.values, raw['kind'], fresh.kind),
        order: named(BridgeStaggerOrder.values, raw['order'], fresh.order),
        combine:
            named(BridgeSelectorCombine.values, raw['combine'], fresh.combine),
        units: named(BridgeSelectorUnits.values, raw['units'], fresh.units),
        repeat: named(BridgeStaggerRepeat.values, raw['repeat'], fresh.repeat),
        curve: [
          if (raw['curve'] case final List<dynamic> knots)
            for (final knot in knots.whereType<List<dynamic>>())
              Float32List.fromList(
                  [for (final n in knot.whereType<num>()) n.toDouble()]),
        ],
        seed: (raw['seed'] as num?)?.toInt(),
        invert: flag(raw, 'invert', fresh.invert),
        randomize: flag(raw, 'randomize', fresh.randomize),
        delayFrames: flag(raw, 'delay_frames', fresh.delayFrames),
        total: flag(raw, 'total', fresh.total),
        bounceLast: flag(raw, 'bounce_last', fresh.bounceLast));
    for (final value in TextAnimatorValue.values.where(isSelectorValue)) {
      out = selectorWithScalar(out, value,
          _scalarOf(raw[value.name], textAnimatorDefault(value)));
    }
    return out;
  }

  final animators = <BridgeTextAnimator>[
    if (j['animators'] case final List<dynamic> list)
      for (final raw in list.whereType<Map<String, dynamic>>())
        () {
          var a = freshTextAnimator(raw['name'] as String? ?? '');
          a = animatorWith(a,
              selector: selector(raw),
              selectors: [
                if (raw['selectors'] case final List<dynamic> more)
                  for (final s in more.whereType<Map<String, dynamic>>())
                    selector(s),
              ],
              enabled: flag(raw, 'enabled', a.enabled),
              solo: flag(raw, 'solo', a.solo),
              follow: raw['follow'] is String ? raw['follow'] as String : null,
              followOffset: number(raw, 'follow_offset', a.followOffset),
              axes: [
                if (raw['axes'] case final Map<String, dynamic> axes)
                  for (final MapEntry(:key, :value) in axes.entries)
                    BridgeAnimatorAxis(tag: key, value: _scalarOf(value, 0)),
              ]);
          for (final value in TextAnimatorValue.values) {
            if (isSelectorValue(value) ||
                textAnimatorAxisIndex(value) != null) {
              continue;
            }
            a = animatorWithScalar(a, value,
                _scalarOf(raw[value.name], textAnimatorDefault(value)));
          }
          return a;
        }(),
  ];
  return BridgeTextDocument(
    text: '',
    size: number(j, 'size', plainTextSize),
    fill: _colour(j['fill'], _white),
    pathOffset: const BridgeScalar.static_(0),
    animators: animators,
    style: style,
    paragraph: plainParagraphStyle.copyWith(
      align: named(BridgeTextAlign.values, j['align'], BridgeTextAlign.centre),
      vertical: BridgeVerticalAlign.bottom,
    ),
  );
}

class CaptionLookTile extends StatelessWidget {
  final CaptionLookChoice choice;
  final bool selected;
  final VoidCallback onPressed;
  final void Function(Offset at)? onMenu;
  final double width;
  const CaptionLookTile({
    super.key,
    required this.choice,
    required this.selected,
    required this.onPressed,
    this.onMenu,
    this.width = 96,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final radius = BorderRadius.circular(t.tokens.rAction);
    return SizedBox(
      width: width,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onPressed,
        onSecondaryTapDown:
            onMenu == null ? null : (d) => onMenu!(d.globalPosition),
        child: HoverMark(
          cursor: SystemMouseCursors.click,
          builder: (context, lit) => Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              AnimatedContainer(
                duration: ThemeScope.of(context).motion.rowTrail.duration,
                height: width * 9 / 16,
                decoration: BoxDecoration(
                  color: t.viewerSurround,
                  borderRadius: radius,
                ),
                foregroundDecoration: t.m.pickRing(
                        selected: selected, radius: t.tokens.rAction) ??
                    BoxDecoration(
                      borderRadius: radius,
                      border: Border.all(
                          color:
                              Color.lerp(t.hairline, t.hairlineStrong, lit)!),
                    ),
                padding: const EdgeInsets.symmetric(horizontal: 6),
                alignment: Alignment.center,
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  child: CaptionStyleSample(
                    look: choice.look(height: 1080),
                    single: choice.single,
                  ),
                ),
              ),
              const SizedBox(height: 3),
              Text(
                choice.title,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.small.copyWith(
                    color: selected
                        ? t.textPrimary
                        : Color.lerp(t.textMuted, t.textPrimary, lit)),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Which words of the sample an animator reaches: the first has been said,
/// the second is being said, the third is still to come.
bool _reaches(BridgeTextAnimator a, int word,int active) => switch (a.selector.mode) {
      BridgeSelectorMode.range => true,
      BridgeSelectorMode.current => word == active,
      BridgeSelectorMode.said => word <= active,
      BridgeSelectorMode.unsaid => word > active,
      BridgeSelectorMode.emphasis ||
      BridgeSelectorMode.captionIn ||
      BridgeSelectorMode.captionOut => false,
    };

double _static(BridgeScalar s, double fallback) => switch (s) {
      BridgeScalar_Static(:final field0) => field0,
      BridgeScalar_Keyframed(:final field0) =>
        field0.isEmpty ? fallback : field0.first.value,
      _ => fallback,
    };

Color _colourOf(BridgeColourRgba c, [double alpha = 1]) => Color.from(
    alpha: (c.a * alpha).clamp(0, 1),
    red: c.r.clamp(0, 1),
    green: c.g.clamp(0, 1),
    blue: c.b.clamp(0, 1));

class CaptionStyleSample extends StatelessWidget {
  final BridgeTextDocument look;
  final bool single;
  final int active;
  const CaptionStyleSample({super.key,required this.look, required this.single,this.active=1});

  @override
  Widget build(BuildContext context) {
    final style = look.style;
    final words = l10n.captionStyleSample.split(' ');
    // The tile is a picture of the look, not of its size: one height for
    // every sample, and a little larger for a word on its own.
    final size = single ? 30.0 : 18.0;
    final scale = size / (look.size <= 0 ? 1 : look.size);
    final weight = switch (style.face.toLowerCase()) {
      'black' => FontWeight.w900,
      'bold' => FontWeight.w700,
      'medium' => FontWeight.w500,
      _ => FontWeight.w400,
    };
    final text = TextStyle(
      fontFamily: 'Inter',
      fontSize: size,
      fontWeight: weight,
      height: 1.2,
      letterSpacing: style.tracking / 1000 * size,
      decoration: TextDecoration.none,
    );
    Widget word(int index) {
      var fill = look.fill;
      var opacity = 1.0;
      var grow = 1.0;
      BridgeColourRgba? box;
      var boxAlpha = 0.0;
      for (final a in look.animators) {
        if (!_reaches(a, index,active)) continue;
        fill = BridgeColourRgba(
          r: fill.r + _static(a.fillR, 0),
          g: fill.g + _static(a.fillG, 0),
          b: fill.b + _static(a.fillB, 0),
          a: fill.a,
        );
        opacity *= _static(a.opacity, 100) / 100;
        grow *= _static(a.scaleY, 100) / 100;
        final boxOpacity = _static(a.boxOpacity, 0) / 100;
        if (boxOpacity > 0) {
          box = BridgeColourRgba(
              r: _static(a.boxR, 1),
              g: _static(a.boxG, 0.75),
              b: _static(a.boxB, 0.15),
              a: 1);
          boxAlpha = boxOpacity;
        }
      }
      var said = words[index];
      if (style.caps == BridgeCaps.all) said = said.toUpperCase();
      final strokeWidth = style.strokeWidth * scale;
      final face = Text(said,
          style: text.copyWith(
              color: style.fillOn ? _colourOf(fill) : const Color(0x00000000)));
      final outline = style.strokeOn && strokeWidth > 0
          ? Text(said,
              style: text.copyWith(
                  foreground: Paint()
                    ..style = PaintingStyle.stroke
                    ..strokeJoin = StrokeJoin.round
                    ..strokeWidth = strokeWidth * 2
                    ..color = _colourOf(style.stroke)))
          : null;
      Widget drawn = Stack(children: [
        if (outline != null && !style.strokeOver) outline,
        face,
        if (outline != null && style.strokeOver) outline,
      ]);
      if (box != null) {
        drawn = DecoratedBox(
          decoration: BoxDecoration(
            color: _colourOf(box, boxAlpha),
            borderRadius: BorderRadius.circular(size * 0.15),
          ),
          child: Padding(
            padding: EdgeInsets.symmetric(horizontal: size * 0.12),
            child: drawn,
          ),
        );
      }
      return Opacity(
        opacity: opacity.clamp(0, 1),
        child: Transform.scale(scale: grow.clamp(0, 2), child: drawn),
      );
    }

    Widget line = Row(
      mainAxisSize: MainAxisSize.min,
      children: single
          ? [word(1)]
          : [
              for (var i = 0; i < words.length && i < 3; i++) ...[
                if (i > 0) SizedBox(width: size * 0.28),
                word(i),
              ],
            ],
    );
    if (style.plateOn) {
      line = DecoratedBox(
        decoration: BoxDecoration(
          color: _colourOf(style.plate),
          borderRadius: BorderRadius.circular(style.plateRadius * scale),
        ),
        child: Padding(
          padding: EdgeInsets.symmetric(
              horizontal: style.platePadding * scale,
              vertical: style.platePadding * scale * 0.5),
          child: line,
        ),
      );
    }
    return line;
  }
}
