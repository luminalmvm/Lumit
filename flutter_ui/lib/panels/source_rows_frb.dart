import 'animation_lane_controls.dart';
import 'animation_lanes.dart';
// The rows for what a layer is *made of*, above its Transform.
//
// A text layer gets its words, size and fill; a solid gets the asset's colour
// and size. Which rows appear is decided by asking the layer, so a footage
// layer simply has none. A camera's Zoom used to sit here and is now a Camera
// options row in the Transform group, where it can be keyed.
//
// **The solid row says who else it affects, and means it.** A solid is an asset
// in the Project panel, not a per-layer setting, so recolouring one recolours
// every layer drawing it. That is the useful behaviour — one edit repaints every
// backdrop — but it is a surprise if the row does not say so, which is why it
// does.

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/expressions.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:lumit_flutter/src/rust/api/text_keys.dart';
import 'package:lumit_flutter/widgets/autofill.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/comp_settings_frb.dart' show compRatePresets;
import '../state/comp_time.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'clip_artwork_binding.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'layer_fold_frb.dart' show ClipSourceField, textSourcePath;
import 'keyframe_controls_frb.dart';

class SourceRowsFrb extends StatefulWidget {
  final LayerReference layer;
  final BridgeLayerInfo info;
  final VoidCallback onChanged;

  /// The comp, for the Text row's keys.
  final CompositionReference comp;
  final ClipArtworkBinding? artwork;

  /// Whether the section is twirled open, and how to toggle it — held by the
  /// panel so the open set survives a rebuild of these rows.
  final bool open;
  final VoidCallback onToggle;

  const SourceRowsFrb({
    super.key,
    required this.layer,
    required this.info,
    required this.onChanged,
    required this.comp,
    this.artwork,
    required this.open,
    required this.onToggle,
    this.sizeAndFill = true,
  });

  final bool sizeAndFill;

  @override
  State<SourceRowsFrb> createState() => _SourceRowsFrbState();
}

class _SourceRowsFrbState extends State<SourceRowsFrb> {
  TextEditingController? _text;
  TextEditingController? _expression;
  TextEditingController? _prefix;
  TextEditingController? _suffix;
  String? _fault;
  (LayerReference, String)? _faultOf;

  ValueListenable<int> get _playhead => widget.artwork?.playhead ??
      context.read<LumitUiState>().playheadFrame;

  void _seek(int frame) {
    final artwork = widget.artwork;
    if (artwork == null) {
      context.read<LumitUiState>().playheadFrame.value = frame;
    } else {
      artwork.seek(frame);
    }
  }

  void _edit(void Function(LayerReference) write) {
    final artwork = widget.artwork;
    if (artwork == null) {
      write(widget.layer);
    } else {
      artwork.edit(write);
    }
    widget.onChanged();
  }

  Widget? _keyLane(String key, List<BridgeScalar> scalars,
      ValueChanged<List<BridgeScalar>> write) => widget.artwork == null
      ? FxKeyLane(rowKey: key, scalars: scalars, onWrite: write)
      : widget.artwork!.lane(key, scalars, write);

  @override
  void dispose() {
    _text?.dispose();
    _expression?.dispose();
    _prefix?.dispose();
    _suffix?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final info = widget.info;
    final rows = <Widget>[
      if (info.kind == BridgeLayerKind.precomp) ..._cameraRows(t),
        if (info.textSource case final text? when !info.captionRow) ..._textRows(t, text),
      if ((info.source, info.solidSource) case (ItemReference_Solid(:final field0), final definition?))
        ..._solidRows(context, t, field0, definition, widget.onChanged),
      if (widget.artwork == null) ..._retimeRows(t),
    ];
    if (rows.isEmpty) return const SizedBox.shrink();

    return FxSection(
      title: l10n.sourceSection,
      // The Timeline has no rows for these, so the name is this panel's own.
      scope: '${widget.layer.internallayerId}/source',
      open: widget.open,
      onToggle: widget.onToggle,
      rows: rows,
    );
  }

  List<Widget> _textRows(LumitTheme t, BridgeTextDocument document) {
    final expression = document.expression ?? '';
    if (_expression == null ||
        (_expression!.text != expression && !_expression!.selection.isValid)) {
      _expression?.dispose();
      _expression = ExpressionTextEditingController(text: expression);
    }
    final asked = (widget.layer, expression);
    if (asked != _faultOf) {
      _faultOf = asked;
      _fault = null;
      if (expression.trim().isNotEmpty) {
        WidgetsBinding.instance.addPostFrameCallback((_) {
          if (!mounted || _faultOf != asked) return;
          final fault = textExpressionFault(
            expression: expression,
            time: timeOfFrame(widget.comp, _playhead.value),
            layer: widget.layer,
          );
          if (fault != null) setState(() => _fault = fault);
        });
      }
    }
    final fault = _fault;

    void write({
      String? body,
      String? expression,
      double? size,
      BridgeColourRgba? fill,
      // Sentinel-free: the path is a nullable value whose "clear me" is null,
      // so clearing it is asked for by passing `clearPath` rather than by a
      // null nobody can tell from "leave it alone".
      UuidValue? path,
      bool clearPath = false,
      BridgeScalar? pathOffset,
      BridgeTextKeys? keys,
      BridgeTextNumber? number,
    }) {
      _edit((layer) => layer.setText(
        document: BridgeTextDocument(
          // Keyed words and a number leave `text` alone, as an expression does.
          text: body ??
              (document.keys == null && document.number == null
                  ? _text!.text
                  : document.text),
          // An empty box is no expression at all, which the engine settles —
          // so emptying the field simply hands the layer back to its words.
          expression: expression ?? _expression!.text,
          keys: keys ?? document.keys,
          number: number ?? document.number,
          size: size ?? document.size,
          fill: fill ?? document.fill,
          path: clearPath ? null : (path ?? document.path),
          pathOffset: pathOffset ?? document.pathOffset,
          // Carried through untouched: the animators are edited on their own
          // section, and a document written from here must not drop
          // them — the write takes the whole document, so anything left out is
          // deleted.
          animators: document.animators,
          style: document.style,
          paragraph: document.paragraph,
        ),
      ));
    }

    final offset = document.pathOffset;

    final number = document.number;
    return [
      _row(
        t,
        l10n.sourceTextContent,
        SizedBox(
          width: _cellWidth + 40,
          child: BareDropdown<bool>(
            key: const ValueKey('src-text-content'),
            value: number != null,
            options: const [false, true],
            label: (on) => on ? l10n.sourceTextNumber : l10n.sourceText,
            onChanged: (on) {
              if (on == (number != null)) return;
              _edit((layer) {
                if (on) {
                  layer.startTextNumber(frame: _playhead.value);
                } else {
                  layer.stopTextNumber();
                }
              });
            },
          ),
        ),
      ),
      if (number == null)
        _textRow(t, document, write)
      else
        ..._numberRows(t, number, write),
      // The words can come from an expression instead — the same language the
      // numeric properties use, printed rather than measured, which is how a
      // caption shows a live value. The Text box above stays as it was: it is
      // what the layer says again once this one is empty.
      _row(
        t,
        l10n.fxExpression,
        SizedBox(
          child: HouseTextField(
            key: const ValueKey('src-text-expression'),
            controller: _expression!,
            width: double.infinity,
            style: t.mono,
            submitOnLostFocus: true,
            leading: fault == null
                ? null
                : LumitTooltip(
                    message: fault,
                    maxWidth: 360,
                    child: LumitIcon(LumitIcons.missing,
                        size: 12, colour: t.error),
                  ),
            leadingInteractive: fault != null,
            autofill: ExpressionAutofillGenerator(),
            onSubmitted: (value) => write(expression: value),
          ),
        ),
      ),
      if (widget.sizeAndFill)
      _row(
        t,
        l10n.size,
        SizedBox(
          width: _cellWidth,
          child: DragValueField(
            key: const ValueKey('src-text-size'),
            value: document.size,
            min: 1,
            max: 2000,
            decimals: 1,
            onChanged: (v) => write(size: v.toDouble()),
          ),
        ),
      ),
      if (widget.sizeAndFill)
      _row(
        t,
        l10n.toolFill,
        _sourceSwatch(
          context, t,
          keyName: 'src-text-fill',
          colour: document.fill,
          onPicked: (c) => write(fill: c),
        ),
      ),
      // **Text on a path**: the words run along one of the layer's own
      // masks. "None" is the straight line every text layer starts as, and a
      // layer with no masks drawn yet offers nothing else — which is the
      // honest reading rather than a row that promises a curve there is none
      // of. A mask in None mode is offered like any other: that mode is
      // geometry only, and is exactly the mask somebody draws to run type
      // along.
      _row(
        t,
        l10n.sourceTextPath,
        SizedBox(
          width: _cellWidth + 60,
          child: BareLazyDropdown<UuidValue?>(
            key: const ValueKey('src-text-path'),
            value: document.path,
            label: _pathLabel(document.path),
            options: () => [
              (null, l10n.sourceTextPathNone),
              for (final m in widget.info.masks) (m.id, m.name),
            ],
            onChanged: (picked) =>
                write(path: picked, clearPath: picked == null),
          ),
        ),
      ),
      // Only while there is a curve to slide along: an offset with no path is
      // a dial that does nothing.
      if (document.path != null)
        _row(
          t,
          l10n.sourceTextPathOffset,
          offset is BridgeScalar_Static
              ? SizedBox(
                  width: _cellWidth,
                  child: DragValueField(
                    key: const ValueKey('src-text-path-offset'),
                    value: offset.field0,
                    min: -100000,
                    max: 100000,
                    decimals: 1,
                    onChanged: (v) => write(
                      pathOffset: BridgeScalar.static_(v.toDouble()),
                    ),
                  ),
                )
              : Text(l10n.animated,
                  style: t.small.copyWith(color: t.textMuted)),
        ),
    ];
  }

  /// The Text row. It can be keyed, so it has the stopwatch, the navigator and
  /// a lane, and keyed words show what the engine has at the playhead.
  Widget _textRow(LumitTheme t, BridgeTextDocument document,
      void Function({String? body, BridgeTextKeys? keys}) write) {
    final playhead = _playhead;
    final keys = document.keys;
    // An expression writes the words, so there is nothing to key.
    final keyable = (document.expression ?? '').trim().isEmpty;
    final scalars = [keys?.index ?? const BridgeScalar.static_(0)];

    // The stopwatch, the navigator and the lane write the keys. Turning the
    // stopwatch on or off is the engine's to do, so the words stay put.
    void writeKeys(List<BridgeScalar> next) {
      final keyed = next.first is! BridgeScalar_Static;
      if (keys != null && keyed) {
        // A key the navigator adds partway through a fade lands between two
        // words. It takes the words shown there.
        var index = next.first;
        if (index case BridgeScalar_Keyframed(:final field0)) {
          final here = keys.words.indexOf(
              widget.layer.textAt(frame: playhead.value));
          index = BridgeScalar.keyframed([
            for (final k in field0)
              if (here >= 0 && (k.value - k.value.roundToDouble()).abs() > 1e-6)
                BridgeKeyframe(
                    time: k.time,
                    value: here.toDouble(),
                    interpIn: k.interpIn,
                    interpOut: k.interpOut)
              else
                k,
          ]);
        }
        write(keys: BridgeTextKeys(words: keys.words, index: index));
        return;
      }
      if (keys == null && keyed) {
        _edit((layer) => layer.startTextKeys(frame: playhead.value));
      } else if (keys != null) {
        _edit((layer) => layer.stopTextKeys(frame: playhead.value));
      } else {
        return;
      }
    }

    Widget at(int frame) {
      final shown =
          keys == null ? document.text : widget.layer.textAt(frame: frame);
      // Rebuilt only when the words changed underneath us, otherwise typing
      // would fight the rebuild its own commit triggers.
      if (_text == null ||
          (_text!.text != shown && !_text!.selection.isValid)) {
        _text?.dispose();
        _text = TextEditingController(text: shown);
      }
      return fxTwoColumnRow(
        context: context,
        keyframeControls: keyable
            ? KeyframeControlsFrb(
                scalars: scalars,
                onWrite: writeKeys,
                comp: widget.comp,
                onSeek: _seek,
                playheadOverride: widget.artwork?.playhead,
                steps: widget.artwork?.canSeek ?? true,
                rowKey: widget.artwork?.keyOf('src-text') ?? 'src-text',
                fixedColumns: true,
              )
            : null,
        lane: keyable
            ? _keyLane('src-text', scalars, writeKeys)
            : null,
        name: Text(t.propertyCase(l10n.sourceText),
            style: t.body, overflow: TextOverflow.ellipsis),
        control: SizedBox(
          width: _cellWidth + 60,
          child: HouseTextField(
            key: const ValueKey('src-text'),
            controller: _text!,
            width: _cellWidth + 60,
            submitOnLostFocus: true,
            onSubmitted: (value) {
              if (keys == null) {
                if (value == document.text) return;
                return write(body: value);
              }
              if (value == widget.layer.textAt(frame: playhead.value)) return;
              _edit((layer) => layer.setTextKeyAt(frame: playhead.value, text: value));
            },
          ),
        ),
      );
    }

    // Only keyed words change under the playhead, so only they listen to it.
    if (keys == null) return at(playhead.value);
    return ValueListenableBuilder<int>(
      valueListenable: playhead,
      builder: (context, frame, _) => at(frame),
    );
  }

  List<Widget> _numberRows(LumitTheme t, BridgeTextNumber number,
      void Function({BridgeTextNumber? number}) write) {
    void put({
      BridgeScalar? value,
      int? decimals,
      String? prefix,
      String? suffix,
      bool? separator,
      BridgeNumberFormat? format,
      (int, int)? rate,
    }) =>
        write(
          number: BridgeTextNumber(
            value: value ?? number.value,
            decimals: decimals ?? number.decimals,
            prefix: prefix ?? number.prefix,
            suffix: suffix ?? number.suffix,
            separator: separator ?? number.separator,
            format: format ?? number.format,
            rateNum: rate?.$1 ?? number.rateNum,
            rateDen: rate?.$2 ?? number.rateDen,
          ),
        );
    final clock = number.format == BridgeNumberFormat.timecode;
    _prefix = _held(_prefix, number.prefix);
    _suffix = _held(_suffix, number.suffix);
    final playhead = _playhead;
    final scalars = [number.value];
    final path = '${textSourcePath(widget.layer.internallayerId.toString())}/words';
    void writeValue(List<BridgeScalar> next) => put(value: next.first);

    Widget valueAt(int frame) => fxTwoColumnRow(
          context: context,
          keyframeControls: KeyframeControlsFrb(
            scalars: scalars,
            onWrite: writeValue,
            comp: widget.comp,
            onSeek: _seek,
            playheadOverride: widget.artwork?.playhead,
            steps: widget.artwork?.canSeek ?? true,
            rowKey: widget.artwork?.keyOf('src-number-value') ?? 'src-number-value',
            fixedColumns: true,
          ),
          lane: _keyLane('src-number-value', scalars, writeValue),
          name: Text(t.propertyCase(l10n.sourceTextValue),
              style: t.body, overflow: TextOverflow.ellipsis),
          control: SizedBox(
            width: _cellWidth,
            child: DragValueField(
              key: const ValueKey('src-number-value'),
              value: switch (number.value.baseCurve) {
                BridgeScalar_Static(:final field0) => field0,
                final s => sampledScalar(s, timeOfFrame(widget.comp, frame)),
              },
              min: -1e12,
              max: 1e12,
              decimals: number.decimals,
              onChanged: (v) => put(
                  value: scalarWithValueAt(
                      number.value, v.toDouble(), widget.comp, frame)),
            ),
          ),
        );

    return [
      effectAnimationRows(context,number.value is BridgeScalar_Static ? valueAt(playhead.value)
        : ValueListenableBuilder<int>(valueListenable:playhead,builder:(context, frame, _) => valueAt(frame)),
        widget.artwork?.placement.propertyPath(path) ?? path,widget.comp,
        [widget.artwork?.placement.onProgrammeClock(number.value) ?? number.value],_seek,widget.onChanged),
      _row(
        t,
        l10n.sourceTextFormat,
        SizedBox(
          width: _cellWidth + 40,
          child: BareDropdown<BridgeNumberFormat>(
            key: const ValueKey('src-number-format'),
            value: number.format,
            options: BridgeNumberFormat.values,
            label: (f) => switch (f) {
              BridgeNumberFormat.number => l10n.sourceTextNumber,
              BridgeNumberFormat.timecode => l10n.sourceTextTimecode,
            },
            onChanged: (f) => put(format: f),
          ),
        ),
      ),
      if (clock)
        _row(
          t,
          l10n.sourceTextRate,
          SizedBox(
            width: _cellWidth + 40,
            child: BareDropdown<(int, int)>(
              key: const ValueKey('src-number-rate'),
              value: (number.rateNum, number.rateDen),
              options: [
                (0, 0),
                for (final (_, n, d) in compRatePresets) (n, d),
              ],
              label: (r) => r == (0, 0)
                  ? l10n.sourceTextRateComp
                  : compRatePresets
                          .where((p) => (p.$2, p.$3) == r)
                          .firstOrNull
                          ?.$1 ??
                      (r.$1 / r.$2).toStringAsFixed(r.$2 == 1 ? 0 : 3),
              onChanged: (r) => put(rate: r),
            ),
          ),
        ),
      if (!clock)
      _row(
        t,
        l10n.sourceTextDecimals,
        SizedBox(
          width: _cellWidth,
          child: DragValueField(
            key: const ValueKey('src-number-decimals'),
            value: number.decimals,
            min: 0,
            max: 10,
            onChanged: (v) => put(decimals: v.round()),
          ),
        ),
      ),
      _row(
        t,
        l10n.sourceTextPrefix,
        HouseTextField(
          key: const ValueKey('src-number-prefix'),
          controller: _prefix!,
          width: _cellWidth + 60,
          submitOnLostFocus: true,
          onSubmitted: (value) => put(prefix: value),
        ),
      ),
      _row(
        t,
        l10n.sourceTextSuffix,
        HouseTextField(
          key: const ValueKey('src-number-suffix'),
          controller: _suffix!,
          width: _cellWidth + 60,
          submitOnLostFocus: true,
          onSubmitted: (value) => put(suffix: value),
        ),
      ),
      if (!clock)
      _row(
        t,
        l10n.sourceTextSeparator,
        SizedBox(
          width: _cellWidth,
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: HouseCheckbox(
              key: const ValueKey('src-number-separator'),
              value: number.separator,
              onChanged: (on) => put(separator: on),
            ),
          ),
        ),
      ),
    ];
  }

  TextEditingController _held(TextEditingController? held, String text) {
    if (held != null && (held.text == text || held.selection.isValid)) {
      return held;
    }
    held?.dispose();
    return TextEditingController(text: text);
  }

  /// The name of the mask the words run along, the straight-line entry when
  /// there is none, and a calm "missing" when the mask has since been deleted —
  /// which renders straight rather than empty, so the row and the picture say
  /// the same thing.
  String _pathLabel(UuidValue? id) {
    if (id == null) return l10n.sourceTextPathNone;
    for (final m in widget.info.masks) {
      if (m.id == id) return m.name;
    }
    return l10n.missingMask;
  }

  /// How in-between frames are made — the one retiming-adjacent control that
  /// belongs on a card rather than in a graph.
  ///
  /// This card used to carry a whole second retiming system beside it: an
  /// enable switch, a constant speed and a reverse gate, writing a segment
  /// store that rivalled the Retime property. An earlier change deleted it.
  /// Retiming is **Ctrl+Alt+T** and the Retime graph now, which is the only
  /// place a ramp was ever editable anyway; what is left here was never part
  /// of the map (docs/04 §10) and applies whether or not the layer is retimed.
  ///
  /// Shown on footage only. Every layer *has* the setting — it is a plain
  /// field with a default, and the engine asks any layer for it — but a layer
  /// with no frames of its own has no in-betweens to make, and a row that
  /// changes nothing is worse than no row. It is also what puts the Source
  /// card on screen at all, so an offer here would give an adjustment layer a
  /// source card describing a source it does not have.
  ///
  /// **Flow is not one of the choices here.** It used to be a third
  /// entry in this dropdown, which made it look like a peer of Nearest and
  /// Blend — a small setting you pick and forget. It is not: it carries eight
  /// parameters of its own and is the most expensive thing a layer can ask for.
  /// It is the Flow switch in the layer's switch cluster instead, which reveals
  /// the Flow group. Choosing Nearest or Blend here turns it off, since
  /// they are the same setting underneath.
  List<Widget> _retimeRows(LumitTheme t) {
    if (widget.info.kind != BridgeLayerKind.footage) return const [];
    // Flow has its own switch; a layer that is on it shows Nearest here, which
    // is what it falls back to whenever flow cannot help.
    const choices = [BridgeRetimeInterp.nearest, BridgeRetimeInterp.blend];
    final live = widget.info.interpolation ?? BridgeRetimeInterp.nearest;
    return [
      _row(
        t,
        l10n.sourceInBetweenFrames,
        SizedBox(
          width: _cellWidth + 40,
          child: BareDropdown<BridgeRetimeInterp>(
            key: const ValueKey('src-retime-interp'),
            value: choices.contains(live) ? live : BridgeRetimeInterp.nearest,
            options: choices,
            label: (i) => switch (i) {
              BridgeRetimeInterp.nearest => l10n.interpNearest,
              BridgeRetimeInterp.blend => l10n.interpBlend,
              BridgeRetimeInterp.flow => l10n.interpOpticalFlow,
            },
            onChanged: (i) {
              widget.layer.setInterpolation(interpolation: i);
              widget.onChanged();
            },
          ),
        ),
      ),
    ];
  }

  List<Widget> _cameraRows(LumitTheme t) {
    final camera = widget.info.precompCamera;
    if (camera == null) return const [];
    final layer = widget.layer;
    return [
      _row(
        t,
        l10n.sourcePrecompCamera,
        SizedBox(
          width: _cellWidth + 60,
          child: BareLazyDropdown<UuidValue?>(
            key: const ValueKey('src-precomp-camera'),
            value: camera.id,
            label: camera.id == null
                ? l10n.sourcePrecompCameraActive
                : camera.name,
            options: () => [
              (null, l10n.sourcePrecompCameraActive),
              for (final c in layer.precompCameras()) (c.id, c.name),
            ],
            onChanged: (picked) {
              if (!mounted || widget.layer != layer || picked == camera.id) {
                return;
              }
              layer.setPrecompCamera(camera: picked);
              widget.onChanged();
            },
          ),
        ),
      ),
    ];
  }

  Widget _row(LumitTheme t, String label, Widget control) =>
      _sourceRow(context, t, label, control);
}

/// Matches the Effect controls panel's own cell width, so the two sections'
/// values line up down the panel.
const double _cellWidth = 78;

class SolidSourceSection extends StatelessWidget {
  final SolidReference solid;
  final BridgeSolidDef definition;
  final String scope;
  final VoidCallback onChanged;
  final bool open;
  final VoidCallback onToggle;

  const SolidSourceSection({
    super.key,
    required this.solid,
    required this.definition,
    required this.scope,
    required this.onChanged,
    required this.open,
    required this.onToggle,
  });

  @override
  Widget build(BuildContext context) => FxSection(
        title: l10n.sourceSection,
        scope: scope,
        open: open,
        onToggle: onToggle,
        rows: _solidRows(context, ThemeScope.of(context).theme, solid, definition, onChanged),
      );
}

Widget clipSourceControl(BuildContext context, CompositionReference comp,
    LayerReference layer, BridgeClip clip, ClipSourceField field, VoidCallback onChanged,
    {bool locked = false}) {
  if (field == ClipSourceField.coverage) {
    return Align(
      alignment: AlignmentDirectional.centerStart,
      child: HouseButton(
        small: true,
        onPressed: locked ? null : () {
          if (comp.editArtworkLayer(layer: layer.internallayerId, clip: clip.id) != null) {
            onChanged();
          }
        },
        child: Text(l10n.enableAdjustmentCoverage),
      ),
    );
  }
  final solid = SolidReference(internalproject: comp.internalproject, internalid: clip.source);
  final fields = _solidRows(context, ThemeScope.of(context).theme,
      solid, clip.solid!, onChanged);
  return fields[field == ClipSourceField.colour ? 0 : 1];
}

List<Widget> _solidRows(BuildContext context, LumitTheme t, SolidReference solid,
    BridgeSolidDef definition, VoidCallback onChanged) {
  void write({BridgeColourRgba? colour, int? width, int? height}) {
    solid.setDefinition(
      definition: BridgeSolidDef(
        name: definition.name,
        colour: colour ?? definition.colour,
        width: width ?? definition.width,
        height: height ?? definition.height,
      ),
    );
    onChanged();
  }

  return [
    _sourceRow(
      context, t,
      l10n.sourceSolidColour,
      _sourceSwatch(
        context, t,
        keyName: 'src-solid-colour',
        colour: definition.colour,
        onPicked: (c) => write(colour: c),
      ),
    ),
    _sourceRow(
      context, t,
      l10n.sourceSolidSize,
      Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(child: SizedBox(
            width: _cellWidth,
            child: DragValueField(
              key: const ValueKey('src-solid-width'),
              value: definition.width,
              min: 1,
              max: 16384,
              onChanged: (v) => write(width: v.toInt()),
            ),
          )),
          const SizedBox(width: 6),
          Flexible(child: SizedBox(
            width: _cellWidth,
            child: DragValueField(
              key: const ValueKey('src-solid-height'),
              value: definition.height,
              min: 1,
              max: 16384,
              onChanged: (v) => write(height: v.toInt()),
            ),
          )),
        ],
      ),
    ),
  ];
}

Widget _sourceSwatch(
  BuildContext context, LumitTheme t, {
  required String keyName,
  required BridgeColourRgba colour,
  required ValueChanged<BridgeColourRgba> onPicked,
}) {
  // Kept in linear light, drawn as the Viewer shows it.
  final exact = PickedColour(colour.r, colour.g, colour.b);
  final shown = exact.onScreen.clipped;
  void pick(PickedColour picked) => onPicked(
      BridgeColourRgba(r: picked.r, g: picked.g, b: picked.b, a: colour.a));

  return SizedBox(
    width: _cellWidth,
    child: Align(
      alignment: AlignmentDirectional.centerStart,
      child: GestureDetector(
        key: ValueKey<String>(keyName),
        behavior: HitTestBehavior.opaque,
        onTap: () async {
          final box = context.findRenderObject();
          if (box is! RenderBox) return;
          await showColourPicker(
            context: context,
            position: box.localToGlobal(Offset(0, box.size.height + 4)),
            initial: exact,
            // A solid's colour is chosen as a display colour, so its
            // channels read 0–255: the colour as the Viewer shows it.
            scale: ColourScale.bytes,
            linear: true,
            // It applies as it is chosen — there is no cheaper preview of a
            // solid than the solid itself.
            onCommit: pick,
          );
        },
        onSecondaryTapUp: (details) => showColourWellMenu(
          context,
          details.globalPosition,
          current: PickedColour(colour.r, colour.g, colour.b),
          onPicked: pick,
          linear: true,
        ),
        child: HoverMark(
          swells: true,
          builder: (_, lit) => Container(
            width: 28,
            height: 18,
            decoration: BoxDecoration(
              color: shown,
              borderRadius: BorderRadius.circular(t.m.rSm),
              border: Border.all(
                  color:
                      Color.lerp(t.m.lineStrong, t.m.ink, 0.7 * lit)!),
            ),
          ),
        ),
      ),
    ),
  );
}

Widget _sourceRow(BuildContext context, LumitTheme t, String label, Widget control) => fxTwoColumnRow(
      context: context,
      // A source row is not a keyable property, so its name is plain text —
      // there is no curve for the graph editor to aim at.
      name: Text(t.propertyCase(label),
          style: t.body, overflow: TextOverflow.ellipsis),
      control: control,
    );
