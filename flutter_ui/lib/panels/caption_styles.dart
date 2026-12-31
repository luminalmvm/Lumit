import 'dart:math' as math;
import 'dart:typed_data' show Float32List;

import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/captions.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';

import '../l10n/strings.dart';
import '../state/text_documents.dart';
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
        oneWord => l10n.presetLargePop,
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

extension CaptionLimitsCopy on BridgeCaptionLimits {
  BridgeCaptionLimits shortest(num seconds) {
    final ms = (seconds * 1000).round();
    return copyWith(
        minDurationMs: ms, maxDurationMs: maxDurationMs < ms ? ms : null);
  }

  BridgeCaptionLimits longest(num seconds) {
    final ms = (seconds * 1000).round();
    return copyWith(
        maxDurationMs: ms, minDurationMs: minDurationMs > ms ? ms : null);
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

const _origin = BridgeRational(num: 0, den: 1);

Future<Map<String, dynamic>> encodeTextStyle(
  BridgeTextDocument document, {
  bool appearance = true,
  bool animators = true,
  String? placement,
}) async =>
    {
      if (appearance) 'look': _encodeLook(document),
      'group': !animators || document.animators.isEmpty
          ? 'typography'
          : document.animators.any((a) => [a.selector, ...a.selectors]
                  .any((s) => s.mode != BridgeSelectorMode.range))
              ? 'captions'
              : 'animated',
      if (animators)
        'motion': await textAnimatorsToJson(
            animators: document.animators, from: _origin),
      if (placement != null) 'placement': placement,
    };

Future<BridgeTextDocument> decodeTextStyle(
    Map<String, dynamic> style, int height) async {
  final look = style['look'] == null
      ? captionLook(CaptionStyle.plain, height: height)
      : _decodeLook(style['look'] as Map<String, dynamic>);
  final motion = style['motion'] as String?;
  if (motion == null) return look;
  return look.copyWith(
      animators: await textAnimatorsFromJson(json: motion, at: _origin));
}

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
    'vertical': d.paragraph.vertical.name,
    'orientation': d.paragraph.orientation.name,
    'justify': d.paragraph.justify,
    'shrink': d.paragraph.shrink,
    'indent_left': d.paragraph.indentLeft,
    'indent_right': d.paragraph.indentRight,
    'indent_first': d.paragraph.indentFirst,
    'space_before': d.paragraph.spaceBefore,
    'space_after': d.paragraph.spaceAfter,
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
      out = selectorWithScalar(
          out, value, _scalarOf(raw[value.name], textAnimatorDefault(value)));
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
      vertical: named(BridgeVerticalAlign.values, j['vertical'],
          BridgeVerticalAlign.bottom),
      orientation: named(BridgeTextOrientation.values, j['orientation'],
          plainParagraphStyle.orientation),
      justify: flag(j, 'justify', false),
      shrink: flag(j, 'shrink', false),
      indentLeft: number(j, 'indent_left', 0),
      indentRight: number(j, 'indent_right', 0),
      indentFirst: number(j, 'indent_first', 0),
      spaceBefore: number(j, 'space_before', 0),
      spaceAfter: number(j, 'space_after', 0),
    ),
  );
}
