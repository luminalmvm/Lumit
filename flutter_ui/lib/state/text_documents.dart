// Copies of a text document with one thing changed.
//
// A text layer's document is written whole, so anything a writer leaves out is
// deleted. Every writer starts from the document the layer has and changes
// the one field it is editing.

import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/assets/style.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeLayerInfo, LayerReference;
import 'package:lumit_flutter/src/rust/api/text_keys.dart';
import 'package:uuid/uuid.dart';

/// The size new text is set at, and what the Text panel's Size resets to.
const double plainTextSize = 72;

/// The style of a layer nobody has styled, for a document built by hand. The
/// engine's `defaultTextStyle` is the authority, and a test holds the two
/// together.
const BridgeTextStyle plainTextStyle = BridgeTextStyle(
  family: '',
  face: '',
  axes: [],
  axisSpacing: BridgeAxisSpacing.adaptive,
  kerning: BridgeKerning.off,
  tracking: 0,
  scaleX: 100,
  scaleY: 100,
  baselineShift: 0,
  caps: BridgeCaps.normal,
  script: BridgeScript.normal,
  fauxBold: false,
  fauxItalic: false,
  ligatures: true,
  features: [],
  fillOn: true,
  strokeOn: false,
  stroke: BridgeColourRgba(r: 0, g: 0, b: 0, a: 1),
  strokeWidth: 1,
  strokeOver: true,
  strokesTogether: false,
  plateOn: false,
  // 0.6, as the engine's single precision holds it.
  plate: BridgeColourRgba(r: 0, g: 0, b: 0, a: 0.6000000238418579),
  platePadding: 12,
  plateRadius: 0,
  plateLines: false,
);

const BridgeParagraphStyle plainParagraphStyle = BridgeParagraphStyle(
  align: BridgeTextAlign.left,
  justify: false,
  indentLeft: 0,
  indentRight: 0,
  indentFirst: 0,
  spaceBefore: 0,
  spaceAfter: 0,
  vertical: BridgeVerticalAlign.top,
  shrink: false,
  orientation: BridgeTextOrientation.horizontal,
);

extension LayerText on BridgeLayerInfo {
  List<BridgeTextAnimator> get textAnimators => textSource?.animators ?? const [];
}

extension TextDocumentCopy on BridgeTextDocument {
  BridgeScalar get scalar => number?.value ?? keys?.index ?? const BridgeScalar.static_(0);
  bool get counts => number != null;
  int get decimals => number?.decimals ?? 0;
  bool get driven => expression?.trim().isNotEmpty ?? false;

  /// [clearPath] lays the line straight again, since a null [path] means
  /// "leave it alone".
  BridgeTextDocument copyWith({
    String? text,
    String? expression,
    double? size,
    BridgeColourRgba? fill,
    UuidValue? path,
    bool clearPath = false,
    bool clearKeys = false,
    BridgeTextKeys? keys,
    BridgeTextNumber? number,
    BridgeScalar? pathOffset,
    List<BridgeTextAnimator>? animators,
    BridgeTextStyle? style,
    BridgeParagraphStyle? paragraph,
  }) =>
      BridgeTextDocument(
        text: text ?? this.text,
        expression: expression ?? this.expression,
        keys: clearKeys ? null : (keys ?? this.keys),
        number: number ?? this.number,
        size: size ?? this.size,
        fill: fill ?? this.fill,
        path: clearPath ? null : (path ?? this.path),
        pathOffset: pathOffset ?? this.pathOffset,
        animators: animators ?? this.animators,
        style: style ?? this.style,
        paragraph: paragraph ?? this.paragraph,
      );
}

bool writeTextSourceScalar(
    LayerReference layer, bool counts, BridgeScalar next) {
  final document = layer.getText();
  final number = document?.number;
  final keys = document?.keys;
  if (document == null) return false;
  if (counts && number != null) {
    layer.setText(
        document: document.copyWith(
            number: BridgeTextNumber(
                value: next,
                decimals: number.decimals,
                prefix: number.prefix,
                suffix: number.suffix,
                separator: number.separator,
                format: number.format,
                rateNum: number.rateNum,
                rateDen: number.rateDen)));
  } else if (!counts && keys != null) {
    layer.setText(
        document: document.copyWith(
            keys: BridgeTextKeys(words: keys.words, index: next)));
  } else {
    return false;
  }
  return true;
}

extension TextStyleCopy on BridgeTextStyle {
  /// [autoLeading] puts the leading back to auto, since a null [leading]
  /// means "leave it alone".
  BridgeTextStyle copyWith({
    String? family,
    String? emojiFamily,
    String? face,
    List<BridgeFontAxisValue>? axes,
    BridgeAxisSpacing? axisSpacing,
    double? leading,
    bool autoLeading = false,
    BridgeKerning? kerning,
    double? tracking,
    double? scaleX,
    double? scaleY,
    double? baselineShift,
    BridgeCaps? caps,
    BridgeScript? script,
    bool? fauxBold,
    bool? fauxItalic,
    bool? ligatures,
    List<String>? features,
    bool? fillOn,
    bool? strokeOn,
    BridgeColourRgba? stroke,
    double? strokeWidth,
    bool? strokeOver,
    bool? strokesTogether,
    bool? plateOn,
    BridgeColourRgba? plate,
    double? platePadding,
    double? plateRadius,
    bool? plateLines,
  }) =>
      BridgeTextStyle(
        family: family ?? this.family,
        emojiFamily: emojiFamily ?? this.emojiFamily,
        face: face ?? this.face,
        axes: axes ?? this.axes,
        axisSpacing: axisSpacing ?? this.axisSpacing,
        leading: autoLeading ? null : (leading ?? this.leading),
        kerning: kerning ?? this.kerning,
        tracking: tracking ?? this.tracking,
        scaleX: scaleX ?? this.scaleX,
        scaleY: scaleY ?? this.scaleY,
        baselineShift: baselineShift ?? this.baselineShift,
        caps: caps ?? this.caps,
        script: script ?? this.script,
        fauxBold: fauxBold ?? this.fauxBold,
        fauxItalic: fauxItalic ?? this.fauxItalic,
        ligatures: ligatures ?? this.ligatures,
        features: features ?? this.features,
        fillOn: fillOn ?? this.fillOn,
        strokeOn: strokeOn ?? this.strokeOn,
        stroke: stroke ?? this.stroke,
        strokeWidth: strokeWidth ?? this.strokeWidth,
        strokeOver: strokeOver ?? this.strokeOver,
        strokesTogether: strokesTogether ?? this.strokesTogether,
        plateOn: plateOn ?? this.plateOn,
        plate: plate ?? this.plate,
        platePadding: platePadding ?? this.platePadding,
        plateRadius: plateRadius ?? this.plateRadius,
        plateLines: plateLines ?? this.plateLines,
      );
}

extension ParagraphStyleCopy on BridgeParagraphStyle {
  /// [noBox] goes back to point text, since a null [boxWidth] means "leave it
  /// alone". [autoHeight] lets the block grow with its lines again.
  BridgeParagraphStyle copyWith({
    BridgeTextAlign? align,
    double? boxWidth,
    bool noBox = false,
    bool? justify,
    double? indentLeft,
    double? indentRight,
    double? indentFirst,
    double? spaceBefore,
    double? spaceAfter,
    double? boxHeight,
    bool autoHeight = false,
    BridgeVerticalAlign? vertical,
    bool? shrink,
    BridgeTextOrientation? orientation,
  }) =>
      BridgeParagraphStyle(
        align: align ?? this.align,
        boxWidth: noBox ? null : (boxWidth ?? this.boxWidth),
        justify: justify ?? this.justify,
        indentLeft: indentLeft ?? this.indentLeft,
        indentRight: indentRight ?? this.indentRight,
        indentFirst: indentFirst ?? this.indentFirst,
        spaceBefore: spaceBefore ?? this.spaceBefore,
        spaceAfter: spaceAfter ?? this.spaceAfter,
        boxHeight: autoHeight ? null : (boxHeight ?? this.boxHeight),
        vertical: vertical ?? this.vertical,
        shrink: shrink ?? this.shrink,
        orientation: orientation ?? this.orientation,
      );
}
