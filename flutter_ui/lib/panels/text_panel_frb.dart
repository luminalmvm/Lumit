// The Text panel: the font, size, spacing, outline and background of a text
// layer's letters.
//
// One style for the whole layer. The controls a title is usually set with are
// always shown, and More opens the rest: scale, baseline shift, the faux
// styles, capitals and ligatures.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/template.dart' show BridgeRowKind;
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/font_axes.dart';
import '../state/library.dart' show LibraryState;
import '../state/template_controls.dart' show ControlRow;
import '../state/text_documents.dart';
import '../theme/theme.dart';
import '../state/colour_links.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'control_rows.dart' show ControlMark, layerControlRow;
import 'palette_use.dart' show giveMovingFill, movingFillAt;
import 'param_row_menu.dart';
import 'clip_artwork_binding.dart';
import 'text_target.dart';
import 'transform_rows_frb.dart' show TransformRowFrb, ownColourGroup;

const _usualSizes = [24, 36, 48, 72, 96, 120, 150, 200, 300, 400];

class TextPanelFrb extends StatefulWidget {
  const TextPanelFrb(
      {super.key, this.section, this.showClipWords = true, this.artwork});

  final Widget Function(List<Widget> rows)? section;
  final bool showClipWords;
  final ClipArtworkBinding? artwork;

  @override
  State<TextPanelFrb> createState() => _TextPanelFrbState();
}

class _TextPanelFrbState extends State<TextPanelFrb>
    with TextTargetState<TextPanelFrb> {
  @override
  ClipArtworkBinding? get clipArtwork => widget.artwork;

  List<String>? _families;

  final Map<String, List<String>> _faces = {};

  bool _more = false;

  final _fillOn = GlobalKey();

  final _features = TextEditingController();
  final _featureFocus = ControlFocusNode();
  String _shownFeatures = '';

  bool _variableOnly = false;
  List<String>? _variableFamilies;
  final _artworkWords = TextEditingController();
  final _wordsFocus = FocusNode();
  Object? _wordsClip;

  @override
  void initState() {
    super.initState();
    _readFamilies();
    LibraryState.fontsChanged.addListener(_readFamilies);
  }

  @override
  void dispose() {
    LibraryState.fontsChanged.removeListener(_readFamilies);
    _artworkWords.dispose();
    _wordsFocus.dispose();
    _featureFocus.dispose();
    _features.dispose();
    super.dispose();
  }

  void _readFamilies() {
    _faces.clear();
    _variableFamilies = null;
    if (_variableOnly) _readVariableFamilies();
    textFontFamilies().then((families) {
      if (mounted) setState(() => _families = families);
    }).catchError((Object _) {
      // No list is a picker holding the built-in font alone.
      if (mounted) setState(() => _families = const []);
    });
  }

  void _readVariableFamilies() {
    textVariableFontFamilies().then((families) {
      if (mounted) setState(() => _variableFamilies = families);
    }).catchError((Object _) {
      if (mounted) setState(() => _variableFamilies = const []);
    });
  }

  /// The faces of [family], asked of the engine the first time and empty
  /// until the answer is in.
  List<String> _facesOf(String family) {
    if (family.isEmpty) return const [];
    final held = _faces[family];
    if (held != null) return held;
    _faces[family] = const [];
    textFontFaces(family: family).then((faces) {
      if (mounted) setState(() => _faces[family] = faces);
    }).catchError((Object _) {});
    return const [];
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: Listenable.merge(
          [ui.model, ui.selectedLayers, ui.tools, ui.cutClip, fontAxesArrived]),
      builder: (context, _) {
        final t = ThemeScope.of(context).theme;
        final target = targetOf(ui);
        final document = target.document;
        final style = document.style;
        // A value of the selected Text layers as a control of the
        // composition's graphics template can name it. Null while the panel
        // edits what new text is set in, which is no layer's row.
        ControlRow? named(BridgeRowKind kind, String label) {
          final comp = ui.selectedComp;
          if (comp == null || target.layers.isEmpty || target.artwork != null) return null;
          final rows = [
            for (final layer in target.layers)
              layerControlRow(kind, layer.internallayerId, label),
          ];
          return ControlRow(comp, rows.first, also: rows.sublist(1));
        }

        final font = named(BridgeRowKind.font, l10n.textFont);
        final flat = widget.section != null;
        final wordsClip = target.artwork?.clip;
        if (_wordsClip != wordsClip || !_wordsFocus.hasFocus) {
          _wordsClip = wordsClip;
          if (_artworkWords.text != target.held.text) {
            _artworkWords.text = target.held.text;
          }
        }
        return styleMenu(ui, target, textBody(t, widget.section,
            heading: target.name,
            children: [
              if (widget.showClipWords && wordsClip != null &&
                  document.keys == null && document.number == null)
                ...textRows(flat, [textCell(t, l10n.sourceText,
                  HouseTextField(
                    key: ValueKey(wordsClip),
                    controller: _artworkWords,
                    focusNode: _wordsFocus,
                    keepsLines: true,
                    submitOnLostFocus: true,
                    onSubmitted: (value) {
                      if (value != target.held.text) {
                        commitText(ui, target, (doc) => doc.copyWith(text: value));
                      }
                    },
                  ),
                )]),
              ...textRows(flat, [
                // The family and the face are the one font to a control.
                textCell(t, l10n.textFont,
                    _named(_familyPicker(ui, target), font, mark: true)),
                textCell(t, l10n.textEmojiStyle, _emojiPicker(ui, target)),
                textCell(
                    t, l10n.textFace, _named(_facePicker(ui, target), font)),
                textCell(
                  t,
                  l10n.size,
                  _number(
                    ui,
                    target,
                    named: named(BridgeRowKind.textSize, l10n.size),
                    keyName: 'text-size',
                    value: document.size,
                    min: 1,
                    max: 2000,
                    decimals: 1,
                    suffix: ' px',
                    resetTo: plainTextSize,
                    label: l10n.size,
                    usual: _usualSizes,
                    change: (v) => (d) => d.copyWith(size: v),
                  ),
                ),
                textCell(
                  t,
                  l10n.textLeading,
                  _number(
                    ui,
                    target,
                    keyName: 'text-leading',
                    // Auto leading shows the number it comes to, and Reset
                    // goes back to it: that number is auto.
                    value: style.leading ?? document.size * 1.2,
                    min: 0,
                    max: 8000,
                    decimals: 1,
                    suffix: ' px',
                    resetTo: document.size * 1.2,
                    change: (v) => restyle((s) =>
                        (v - document.size * 1.2).abs() < 1e-5
                            ? s.copyWith(autoLeading: true)
                            : s.copyWith(leading: v)),
                  ),
                ),
                textCell(
                  t,
                  l10n.textKerning,
                  BareDropdown<BridgeKerning>(
                    key: const ValueKey('text-kerning'),
                    value: style.kerning,
                    options: BridgeKerning.values,
                    label: (k) => switch (k) {
                      BridgeKerning.off => l10n.off,
                      BridgeKerning.metrics => l10n.textKerningMetrics,
                    },
                    onChanged: (k) => commitText(
                        ui, target, restyle((s) => s.copyWith(kerning: k))),
                  ),
                ),
                textCell(
                  t,
                  l10n.textTracking,
                  _number(
                    ui,
                    target,
                    named: named(BridgeRowKind.textTracking, l10n.textTracking),
                    keyName: 'text-tracking',
                    value: style.tracking,
                    min: -1000,
                    max: 10000,
                    resetTo: plainTextStyle.tracking,
                    change: (v) => restyle((s) => s.copyWith(tracking: v)),
                  ),
                ),
                _fillRow(ui, target, flat,
                    named(BridgeRowKind.textFill, l10n.toolFill)),
                textCell(
                  t,
                  l10n.toolStroke,
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      HouseCheckbox(
                        key: const ValueKey('text-stroke-on'),
                        value: style.strokeOn,
                        onChanged: (on) => commitText(ui, target,
                            restyle((s) => s.copyWith(strokeOn: on))),
                      ),
                      const SizedBox(width: 8),
                      _swatch(
                        named: named(BridgeRowKind.textStroke, l10n.toolStroke),
                        keyName: 'text-stroke',
                        linked: _linked(context, target, 'stroke'),
                        colour: style.stroke,
                        resetTo: PickedColour(plainTextStyle.stroke.r,
                            plainTextStyle.stroke.g, plainTextStyle.stroke.b),
                        onPicked: (c) => commitText(
                            ui, target, restyle((s) => s.copyWith(stroke: c.over(s.stroke)))),
                      ),
                    ],
                  ),
                ),
                // Only with a stroke to be that wide: a blank cell keeps the
                // rows under it where they were.
                if (style.strokeOn) ...[
                  if (!flat) const SizedBox.shrink(),
                  textCell(
                    t,
                    l10n.textStrokeWidth,
                    _number(
                      ui,
                      target,
                      named: named(
                          BridgeRowKind.textStrokeWidth, l10n.textStrokeWidth),
                      keyName: 'text-stroke-width',
                      value: style.strokeWidth,
                      min: 0,
                      max: 500,
                      decimals: 1,
                      suffix: ' px',
                      resetTo: plainTextStyle.strokeWidth,
                      change: (v) => restyle((s) => s.copyWith(strokeWidth: v)),
                    ),
                  ),
                ],
                textCell(
                  t,
                  l10n.textBackground,
                  Row(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      HouseCheckbox(
                        key: const ValueKey('text-plate-on'),
                        value: style.plateOn,
                        onChanged: (on) => commitText(ui, target,
                            restyle((s) => s.copyWith(plateOn: on))),
                      ),
                      const SizedBox(width: 8),
                      _swatch(
                        named: named(
                            BridgeRowKind.textBackground, l10n.textBackground),
                        keyName: 'text-plate',
                        colour: style.plate,
                        resetTo: PickedColour(plainTextStyle.plate.r,
                            plainTextStyle.plate.g, plainTextStyle.plate.b),
                        onPicked: (c) => commitText(
                            ui, target, restyle((s) => s.copyWith(plate: c.over(s.plate)))),
                      ),
                    ],
                  ),
                ),
                if (style.plateOn) ...[
                  textCell(
                    t,
                    l10n.textBackgroundOpacity,
                    _number(
                      ui,
                      target,
                      keyName: 'text-plate-opacity',
                      value: style.plate.a * 100,
                      min: 0,
                      max: 100,
                      suffix: ' %',
                      resetTo: plainTextStyle.plate.a * 100,
                      change: (v) => restyle((s) => s.copyWith(
                          plate: BridgeColourRgba(
                              r: s.plate.r,
                              g: s.plate.g,
                              b: s.plate.b,
                              a: v / 100))),
                    ),
                  ),
                  textCell(
                    t,
                    l10n.textBackgroundPadding,
                    _number(
                      ui,
                      target,
                      keyName: 'text-plate-padding',
                      value: style.platePadding,
                      min: 0,
                      max: 2000,
                      decimals: 1,
                      suffix: ' px',
                      resetTo: plainTextStyle.platePadding,
                      change: (v) =>
                          restyle((s) => s.copyWith(platePadding: v)),
                    ),
                  ),
                  textCell(
                    t,
                    l10n.textBackgroundRadius,
                    _number(
                      ui,
                      target,
                      keyName: 'text-plate-radius',
                      value: style.plateRadius,
                      min: 0,
                      max: 2000,
                      decimals: 1,
                      suffix: ' px',
                      resetTo: plainTextStyle.plateRadius,
                      change: (v) => restyle((s) => s.copyWith(plateRadius: v)),
                    ),
                  ),
                  textCell(
                    t,
                    l10n.textBackgroundLines,
                    HouseCheckbox(
                      key: const ValueKey('text-plate-lines'),
                      value: style.plateLines,
                      onChanged: (on) => commitText(ui, target,
                          restyle((s) => s.copyWith(plateLines: on))),
                    ),
                  ),
                ],
              ]),
              _variableOnlyRow(t),
              ..._axisRows(t, ui, target),
              _moreTwirl(t),
              if (_more) ..._moreRows(t, ui, target),
            ],
        ));
      },
    );
  }

  Widget _variableOnlyRow(LumitTheme t) => SizedBox(
        height: textRowHeight(t, widget.section != null),
        child: Row(
          children: [
            SizedBox(width: textInset(widget.section != null)),
            HouseCheckbox(
              key: const ValueKey('text-variable-only'),
              value: _variableOnly,
              onChanged: (on) {
                setState(() => _variableOnly = on);
                if (on && _variableFamilies == null) _readVariableFamilies();
              },
            ),
            const SizedBox(width: 8),
            Expanded(
              child: Text(l10n.textVariableOnly,
                  style: t.body.copyWith(color: t.textMuted),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis),
            ),
          ],
        ),
      );

  /// **A variable font's axes** for the whole layer, one number each, starting
  /// where the face sets them, and the Variable font spacing the animators'
  /// axes lay the letters out by. Nothing for a font that doesn't vary.
  List<Widget> _axisRows(LumitTheme t, LumitUiState ui, TextTarget target) {
    final style = target.document.style;
    final axes = shownFontAxes(style.family, style.face);
    if (axes.isEmpty) return const [];
    double valueOf(BridgeFontAxis axis) {
      for (final a in style.axes) {
        if (a.tag == axis.tag) return a.value;
      }
      return axis.face;
    }

    // An axis put back where the face sets it is left out of the file.
    TextChange set(BridgeFontAxis axis, double v) => restyle((s) => s.copyWith(
          axes: [
            for (final a in s.axes)
              if (a.tag != axis.tag) a,
            if ((v - axis.face).abs() > 1e-6)
              BridgeFontAxisValue(tag: axis.tag, value: v),
          ],
        ));
    return [
      SizedBox(
        height: textRowHeight(t, widget.section != null),
        child: Row(
          children: [
            SizedBox(width: textInset(widget.section != null)),
            Expanded(
              child: Text(l10n.textFontAxes,
                  style: t.body, maxLines: 1, overflow: TextOverflow.ellipsis),
            ),
            if (style.axes.isNotEmpty)
              HouseButton(
                key: const ValueKey('text-axes-reset'),
                small: true,
                frameless: true,
                onPressed: () => commitText(
                    ui, target, restyle((s) => s.copyWith(axes: const []))),
                child: Text(l10n.textFontAxesReset),
              ),
            const SizedBox(width: 10),
          ],
        ),
      ),
      ...textRows(widget.section != null, [
        for (final axis in axes)
          textCell(
            t,
            axis.name,
            _number(
              ui,
              target,
              keyName: 'text-axis-${axis.tag}',
              value: valueOf(axis),
              min: axis.min,
              max: axis.max,
              decimals: axis.max - axis.min <= 10 ? 2 : 0,
              resetTo: axis.face,
              change: (v) => set(axis, v),
            ),
          ),
        textCell(
          t,
          l10n.textAxisSpacing,
          BareDropdown<BridgeAxisSpacing>(
            key: const ValueKey('text-axis-spacing'),
            value: style.axisSpacing,
            options: BridgeAxisSpacing.values,
            label: (s) => switch (s) {
              BridgeAxisSpacing.adaptive => l10n.textAxisSpacingAdaptive,
              BridgeAxisSpacing.perCharacter =>
                l10n.textAxisSpacingPerCharacter,
              BridgeAxisSpacing.default_ => l10n.textAxisSpacingDefault,
            },
            onChanged: (s) => commitText(
                ui, target, restyle((st) => st.copyWith(axisSpacing: s))),
          ),
        ),
      ]),
    ];
  }

  Widget _moreTwirl(LumitTheme t) => HoverMark(
        builder: (context, lit) => GestureDetector(
          key: const ValueKey('text-more'),
          behavior: HitTestBehavior.opaque,
          onTap: () => setState(() => _more = !_more),
          child: SizedBox(
            height: textRowHeight(t, widget.section != null),
            child: Row(
              children: [
                SizedBox(width: widget.section == null ? 6 : 4),
                TwirlTurn(
                  open: _more,
                  child: lumitIcon(
                    _more ? LumitIcon.twirlOpen : LumitIcon.twirlClosed,
                    size: iconSize,
                    color: Color.lerp(t.textMuted, t.textPrimary, lit)!,
                  ),
                ),
                const SizedBox(width: 2),
                Text(l10n.textMore,
                    style: t.body.copyWith(
                        color: Color.lerp(t.textMuted, t.textPrimary, lit))),
              ],
            ),
          ),
        ),
      );

  List<Widget> _moreRows(LumitTheme t, LumitUiState ui, TextTarget target) {
    final style = target.document.style;
    final tags = style.features.join(' ');
    if (tags != _shownFeatures || !_featureFocus.hasFocus) {
      _shownFeatures = tags;
      if (_features.text != tags) _features.text = tags;
    }
    Widget toggle({
      required String keyName,
      required LumitIcon icon,
      required String tip,
      required bool on,
      required BridgeTextStyle Function(BridgeTextStyle) flip,
    }) =>
        LumitTooltip(
          message: tip,
          child: HouseButton(
            key: ValueKey<String>(keyName),
            small: true,
            frameless: !on,
            active: on,
            padding: const EdgeInsets.symmetric(horizontal: 4),
            onPressed: () => commitText(ui, target, restyle(flip)),
            child: lumitToggle(icon,
                on: on,
                size: iconSize,
                color: on ? t.textPrimary : t.textMuted),
          ),
        );
    Widget tick({
      required String keyName,
      required String label,
      required bool on,
      required TextChange Function(bool) change,
    }) =>
        SizedBox(
          height: textRowHeight(t, widget.section != null),
          child: Row(
            children: [
              SizedBox(width: textInset(widget.section != null)),
              HouseCheckbox(
                key: ValueKey<String>(keyName),
                value: on,
                onChanged: (v) => commitText(ui, target, change(v)),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(label,
                    style: t.body, maxLines: 1, overflow: TextOverflow.ellipsis),
              ),
            ],
          ),
        );
    return [
      ...textRows(widget.section != null, [
        textCell(
          t,
          l10n.textScaleY,
          _number(
            ui,
            target,
            keyName: 'text-scale-y',
            value: style.scaleY,
            min: 1,
            max: 1000,
            suffix: ' %',
            resetTo: plainTextStyle.scaleY,
            change: (v) => restyle((s) => s.copyWith(scaleY: v)),
          ),
        ),
        textCell(
          t,
          l10n.textScaleX,
          _number(
            ui,
            target,
            keyName: 'text-scale-x',
            value: style.scaleX,
            min: 1,
            max: 1000,
            suffix: ' %',
            resetTo: plainTextStyle.scaleX,
            change: (v) => restyle((s) => s.copyWith(scaleX: v)),
          ),
        ),
        textCell(
          t,
          l10n.textBaselineShift,
          _number(
            ui,
            target,
            keyName: 'text-baseline-shift',
            value: style.baselineShift,
            min: -2000,
            max: 2000,
            decimals: 1,
            suffix: ' px',
            resetTo: plainTextStyle.baselineShift,
            change: (v) => restyle((s) => s.copyWith(baselineShift: v)),
          ),
        ),
      ]),
      // Four orders: stroke over, then all together. Only with both to order.
      if (style.fillOn && style.strokeOn)
       textCell(
        t,
        l10n.textFillAndStroke,
        BareDropdown<(bool, bool)>(
          key: const ValueKey('text-stroke-order'),
          value: (style.strokeOver, style.strokesTogether),
          options: const [
            (false, false),
            (true, false),
            (false, true),
            (true, true),
          ],
          label: (o) => switch (o) {
            (false, false) => l10n.textFillOverStroke,
            (true, false) => l10n.textStrokeOver,
            (false, true) => l10n.textAllFillsOverAllStrokes,
            (true, true) => l10n.textAllStrokesOverAllFills,
          },
          onChanged: (o) => commitText(
              ui,
              target,
              restyle(
                  (s) => s.copyWith(strokeOver: o.$1, strokesTogether: o.$2))),
        ),
      ),
      Padding(
        padding: EdgeInsets.fromLTRB(textInset(widget.section != null), 4, 10, 4),
        child: Wrap(
          spacing: 4,
          children: [
            toggle(
              keyName: 'text-faux-bold',
              icon: LumitIcon.textFauxBold,
              tip: l10n.tipTextFauxBold,
              on: style.fauxBold,
              flip: (s) => s.copyWith(fauxBold: !style.fauxBold),
            ),
            toggle(
              keyName: 'text-faux-italic',
              icon: LumitIcon.textFauxItalic,
              tip: l10n.tipTextFauxItalic,
              on: style.fauxItalic,
              flip: (s) => s.copyWith(fauxItalic: !style.fauxItalic),
            ),
            // The two capitals are one choice, and so are the two scripts:
            // pressing the lit one puts the letters back as typed.
            toggle(
              keyName: 'text-all-caps',
              icon: LumitIcon.textAllCaps,
              tip: l10n.tipTextAllCaps,
              on: style.caps == BridgeCaps.all,
              flip: (s) => s.copyWith(
                  caps: style.caps == BridgeCaps.all
                      ? BridgeCaps.normal
                      : BridgeCaps.all),
            ),
            toggle(
              keyName: 'text-small-caps',
              icon: LumitIcon.textSmallCaps,
              tip: l10n.tipTextSmallCaps,
              on: style.caps == BridgeCaps.small,
              flip: (s) => s.copyWith(
                  caps: style.caps == BridgeCaps.small
                      ? BridgeCaps.normal
                      : BridgeCaps.small),
            ),
            toggle(
              keyName: 'text-superscript',
              icon: LumitIcon.textSuperscript,
              tip: l10n.tipTextSuperscript,
              on: style.script == BridgeScript.superscript,
              flip: (s) => s.copyWith(
                  script: style.script == BridgeScript.superscript
                      ? BridgeScript.normal
                      : BridgeScript.superscript),
            ),
            toggle(
              keyName: 'text-subscript',
              icon: LumitIcon.textSubscript,
              tip: l10n.tipTextSubscript,
              on: style.script == BridgeScript.subscript,
              flip: (s) => s.copyWith(
                  script: style.script == BridgeScript.subscript
                      ? BridgeScript.normal
                      : BridgeScript.subscript),
            ),
          ],
        ),
      ),
      tick(
        keyName: 'text-ligatures',
        label: l10n.textLigatures,
        on: style.ligatures,
        change: (v) => restyle((s) => s.copyWith(ligatures: v)),
      ),
      for (final (tag, label) in [
        ('zero', l10n.textSlashedZero),
        ('tnum', l10n.textTabularFigures),
      ])
        tick(
          keyName: 'text-feature-$tag',
          label: label,
          on: style.features.contains(tag),
          change: (v) => restyle((s) => s.copyWith(features: [
                for (final f in s.features)
                  if (f != tag) f,
                if (v) tag,
              ])),
        ),
      ...textRows(widget.section != null, [
        textCell(
          t,
          l10n.textFeatures,
          HouseTextField(
            key: const ValueKey('text-features'),
            controller: _features,
            focusNode: _featureFocus,
            width: 120,
            submitOnLostFocus: true,
            onCancelled: () {
              _features.text = tags;
              _featureFocus.unfocus();
            },
            onSubmitted: (v) {
              if (v == tags) return;
              final features = v
                  .split(RegExp(r'[\s,]+'))
                  .where((f) => f.isNotEmpty)
                  .toList();
              commitText(ui, target, restyle((s) => s.copyWith(features: features)));
            },
          ),
        ),
      ]),
      tick(
        keyName: 'text-leading-auto',
        label: l10n.textLeadingAuto,
        on: style.leading == null,
        // Unticking keeps the number auto came to, so nothing moves until it
        // is changed.
        change: (v) => (d) => d.copyWith(
            style: v
                ? d.style.copyWith(autoLeading: true)
                : d.style.copyWith(leading: d.size * 1.2)),
      ),
    ];
  }

  /// A number that previews as it is dragged and writes once when let go.
  Widget _number(
    LumitUiState ui,
    TextTarget target, {
    required String keyName,
    required double value,
    required double min,
    required double max,
    required TextChange Function(double) change,
    int decimals = 0,
    String? suffix,
    double? resetTo,
    ControlRow? named,
    String? label,
    List<num>? usual,
  }) =>
      _named(
        SizedBox(
          width: valueCellWidth,
          child: DragValueField(
            key: ValueKey<String>(keyName),
            value: value,
            min: min,
            max: max,
            decimals: decimals,
            suffix: suffix,
            resetTo: resetTo,
            name: label,
            choices: usual?.map(ValueChoice.new).toList(),
            stageLive: false,
            onChangeLive: (v) => previewText(ui, target, change(v.toDouble())),
            onChangeEnd: (v) => commitText(ui, target, change(v.toDouble())),
            onDragCancel: () => cancelTextPreview(ui, target),
            onChanged: (v) => commitText(ui, target, change(v.toDouble())),
          ),
        ),
        named,
        mark: true,
        // What the well's own menu holds, which this one stands in for.
        reset: resetTo == null
            ? null
            : () => commitText(ui, target, change(resetTo)),
        canReset: resetTo == null || (value - resetTo).abs() > 1e-5,
        copy: () => copiedAxes([value]),
        paste: (text) {
          final n = pastedAxes(text, 1);
          if (n == null) return;
          commitText(ui, target, change(n.first.clamp(min, max)));
        },
      );

  /// [control] with the menu of a value a control can name: Add to controls,
  /// after the rows the well's own menu held. With [mark], the mark beside it
  /// while it is a control. [control] alone when [named] is null.
  Widget _named(
    Widget control,
    ControlRow? named, {
    bool mark = false,
    VoidCallback? reset,
    bool canReset = true,
    String Function()? copy,
    void Function(String text)? paste,
    PickedColour Function()? colour,
    void Function(PickedColour colour)? pasteColour,
  }) {
    if (named == null) return control;
    final menued = ParamRowMenu(
      menu: ParamMenu(
        control: named,
        reset: reset,
        canReset: canReset,
        copy: copy,
        paste: paste,
        colour: colour,
        pasteColour: pasteColour,
      ),
      child: control,
    );
    if (!mark) return menued;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [Flexible(child: menued), ControlMark(named.row)],
    );
  }

  Widget _fillRow(
      LumitUiState ui, TextTarget target, bool flat, ControlRow? named) {
    final document = target.document;
    final artwork = widget.artwork;
    final layer = target.layers.firstOrNull;
    final info = artwork?.info ??
        (layer == null ? null : ui.model.byId(layer.internallayerId)?.info);
    final comp = artwork?.source ?? ui.selectedComp;
    final keyed = flat &&
        layer != null &&
        comp != null &&
        info?.transform.ownColour != null;
    Widget cell(Widget swatch) => Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            HouseCheckbox(
              key: _fillOn,
              value: document.style.fillOn,
              onChanged: (on) => commitText(
                  ui, target, restyle((s) => s.copyWith(fillOn: on))),
            ),
            const SizedBox(width: 8),
            swatch,
          ],
        );
    final swatch = ValueListenableBuilder(
      valueListenable: ui.playheadFrame,
      builder: (context, frame, _) {
        final moving = target.artwork == null && layer != null
            ? movingFillAt(ui, layer, frame)
            : null;
        return _swatch(
          named: named,
          mark: !keyed,
          keyName: 'text-fill',
          linked: _linked(context, target, 'fill'),
          colour: moving?.over(document.fill) ?? document.fill,
          // White, as a new Text layer is set.
          resetTo: const PickedColour(1, 1, 1),
          onPicked: (c) {
            if (target.artwork == null && giveMovingFill(ui, target.layers, c)) {
              return;
            }
            commitText(
                ui, target, (d) => d.copyWith(fill: c.over(d.fill)));
          },
        );
      },
    );
    if (!keyed) {
      return textCell(
          ThemeScope.of(context).theme, l10n.toolFill, cell(swatch));
    }
    return TransformRowFrb(
      comp: comp,
      layer: layer,
      artwork: artwork,
      transform: info!.transform,
      group: ownColourGroup(info.kind),
      playheadFrame: ui.playheadFrame.value,
      onSeek: artwork?.seek ?? ui.scrubTo,
      onChanged: ui.model.refresh,
      twoColumn: true,
      control: (own) => cell(artwork == null ? swatch : own),
    );
  }

  bool _linked(BuildContext context, TextTarget target, String slot) =>
      target.artwork == null &&
      target.layers.isNotEmpty &&
      colourLinked(context, target.layers.first,
          target.layers.first.internallayerId, slot);

  /// A scene-linear colour as a chip that opens the picker. A text colour is
  /// chosen as a display colour, the same as a solid's.
  Widget _swatch({
    required String keyName,
    required BridgeColourRgba colour,
    required ValueChanged<PickedColour> onPicked,
    PickedColour? resetTo,
    ControlRow? named,
    bool linked = false,
    bool mark = true,
  }) {
    final now = PickedColour(colour.r, colour.g, colour.b);
    final shown = now.clipped;
    return _named(
      ColourSwatchButton(
        key: ValueKey<String>(keyName),
        resetTo: resetTo,
        rowMenu: named != null,
        linked: linked,
        linear: true,
        colour: shown,
        initial: now,
        onPicked: onPicked,
      ),
      named,
      mark: mark,
      reset: resetTo == null ? null : () => onPicked(resetTo),
      canReset: resetTo == null || resetTo.clipped != shown,
      colour: () => now,
      pasteColour: onPicked,
    );
  }

  /// The family picker: the built-in font first, then every installed family.
  /// A family the layer names and this machine lacks is listed too, so the
  /// picker says what the layer is asking for.
  Widget _familyPicker(LumitUiState ui, TextTarget target) {
    final family = target.document.style.family;
    final all = _families ?? const <String>[];
    final variable = _variableFamilies;
    // The layer's own family stays listed under the filter, so the picker
    // still says what the layer is set in.
    final installed = _variableOnly && variable != null
        ? [
            for (final f in all)
              if (variable.contains(f) || f == family) f
          ]
        : all;
    final missing = family.isNotEmpty && !installed.contains(family);
    final names = ['', ...installed, if (missing) family];
    final labels = [
      l10n.textFontBuiltIn,
      ...installed,
      if (missing) l10n.textFontMissing(family),
    ];
    return BareSearchDropdown(
      key: const ValueKey('text-family'),
      value: names.indexOf(family),
      options: labels,
      hint: l10n.textFontSearch,
      // Each family is listed in its own face. The built-in one is the Inter
      // the app carries, and a missing one has no face to show.
      familyOf: (i) =>
          i == 0 ? 'Inter' : (i <= installed.length ? names[i] : null),
      // A new family starts on its regular face, since the old family's face
      // may not exist in it.
      onChanged: (i) => commitText(
        ui,
        target,
        restyle((s) => s.copyWith(family: names[i], face: '')),
      ),
    );
  }

  Widget _emojiPicker(LumitUiState ui, TextTarget target) {
    final family = target.document.style.emojiFamily ?? '';
    final choices = <String, String>{
      '': l10n.emojiAndroid,
      'Apple Color Emoji': l10n.emojiApple,
      'Fluent Emoji Flat': l10n.emojiWindows,
      'Noto Emoji': l10n.emojiMono,
    };
    final missing = _families != null && !_families!.contains('Apple Color Emoji');
    return BareDropdown<String>(
      key: const ValueKey('text-emoji-style'),
      value: family,
      options: choices.keys.toList(),
      label: (name) => choices[name] ?? name,
      disabledReason: (name) => name == 'Apple Color Emoji' && missing
          ? l10n.textFontMissing(name) : null,
      onChanged: (name) =>
          commitText(ui, target, restyle((s) => s.copyWith(emojiFamily: name))),
    );
  }

  /// The face picker. An unnamed face reads as the family's regular, which is
  /// what the engine draws for it.
  Widget _facePicker(LumitUiState ui, TextTarget target) {
    final style = target.document.style;
    final faces = _facesOf(style.family);
    final regular = faces.firstWhere(
      (f) => f.toLowerCase() == 'regular',
      orElse: () => faces.isEmpty ? l10n.textFaceRegular : faces.first,
    );
    final shown = style.face.isEmpty ? regular : style.face;
    return BareDropdown<String>(
      key: const ValueKey('text-face'),
      value: shown,
      options: faces.contains(shown) ? faces : [shown, ...faces],
      label: (f) => f,
      onChanged: faces.isEmpty
          ? null
          : (f) =>
              commitText(ui, target, restyle((s) => s.copyWith(face: f))),
    );
  }
}

extension on PickedColour {
  BridgeColourRgba over(BridgeColourRgba was) =>
      BridgeColourRgba(r: r, g: g, b: b, a: was.a);
}
