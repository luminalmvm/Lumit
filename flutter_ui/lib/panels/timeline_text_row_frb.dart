import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeTextDocument;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/text_documents.dart';
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'fx_section.dart' show fxKeyframeGutter;
import 'clip_artwork_binding.dart';
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';

class TimelineTextRow extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final BridgeTextDocument source;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;
  final VoidCallback? onLabelTap;
  final ClipArtworkBinding? artwork;

  const TimelineTextRow({
    super.key,
    required this.comp,
    required this.layer,
    required this.source,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.onLabelTap,
    this.artwork,
  });

  @override
  State<TimelineTextRow> createState() => _TimelineTextRowState();
}

class _TimelineTextRowState extends State<TimelineTextRow> {
  TextEditingController? _text;
  final FocusNode _focus = FocusNode();

  @override
  void dispose() {
    _focus.dispose();
    _text?.dispose();
    super.dispose();
  }

  bool get _keyed => widget.source.scalar is BridgeScalar_Keyframed;
  int get _frame => widget.artwork?.playhead.value ?? widget.playheadFrame;

  void _edit(void Function(LayerReference) write) {
    final artwork = widget.artwork;
    if (artwork == null) {
      write(widget.layer);
    } else {
      artwork.edit(write);
    }
    widget.onChanged();
  }

  void _words(String value) {
    final frame = _frame;
    if (value == widget.layer.textAt(frame: frame)) return;
    _edit((layer) => layer.setTextKeyAt(frame: frame, text: value));
  }

  void _writeKeys(List<BridgeScalar> next) {
    final frame = _frame;
    final document = widget.layer.getText();
    if (document == null) return;
    if (widget.source.counts) {
      _edit((layer) => writeTextSourceScalar(layer, true, next.first));
      return;
    }
    final keys = document.keys;
    final keyed = next.first is! BridgeScalar_Static;
    if (keys != null && keyed) {
      var index = next.first;
      if (index case BridgeScalar_Keyframed(:final field0)) {
        final here = keys.words.indexOf(widget.layer.textAt(frame: frame));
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
      _edit((layer) => writeTextSourceScalar(layer, false, index));
    } else if (keys == null && keyed) {
      _edit((layer) => layer.startTextKeys(frame: frame));
    } else if (keys != null) {
      _edit((layer) => layer.stopTextKeys(frame: frame));
    }
  }

  Widget _control(LumitTheme t, BridgeScalar scalar) {
    final source = widget.source;
    if (source.driven) {
      return Text(l10n.animated, style: t.small.copyWith(color: t.textMuted));
    }
    final width = widget.valueColumn.width;
    if (source.counts) {
      final frame = _frame;
      return SizedBox(
        width: width,
        child: DragValueField(
          key: const ValueKey('tl-text-value'),
          value: switch (scalar) {
            BridgeScalar_Static(:final field0) => field0,
            _ => sampledScalar(scalar, timeOfFrame(widget.comp, frame)),
          },
          min: -1e12,
          max: 1e12,
          decimals: source.decimals,
          onChanged: (v) => _writeKeys(
              [scalarWithValueAt(scalar, v.toDouble(), widget.comp, frame)]),
        ),
      );
    }
    final shown = _keyed ? widget.layer.textAt(frame: _frame) : source.text;
    if (_text == null || (_text!.text != shown && !_focus.hasFocus)) {
      _text?.dispose();
      _text = TextEditingController(text: shown);
    }
    return HouseTextField(
      key: const ValueKey('tl-text-words'),
      controller: _text!,
      focusNode: _focus,
      width: width,
      keepsLines: true,
      submitOnLostFocus: true,
      onSubmitted: _words,
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final source = widget.source;
    final scalar = source.scalar;
    final keys = source.driven
        ? null
        : KeyframeControlsFrb(
            scalars: [scalar],
            comp: widget.comp,
            onSeek: widget.onSeek,
            rowKey: 'tl-text',
            playheadOverride: widget.artwork?.playhead,
            steps: widget.artwork?.canSeek ?? true,
            navigatorApart: true,
            onWrite: _writeKeys,
          );
    final row = Row(
      children: [
        keys ?? const SizedBox(width: fxKeyframeGutter + 6),
        const SizedBox(width: 4),
        Expanded(
          child: HoverMark(
            builder: (context, lit) => GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTap: widget.onLabelTap,
              child: Row(children: [propertyLabel(t, null, Text(
                  t.propertyCase(
                      source.counts ? l10n.sourceTextValue : l10n.sourceText),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: t.body.copyWith(
                      color: Color.lerp(t.textMuted, t.textPrimary, lit))))]),
            ),
          ),
        ),
        if (keys?.trailingNavigator case final nav?) nav,
        SizedBox(width: widget.valueColumn.width, child: _control(t, scalar)),
        SizedBox(width: widget.valueColumn.rightInset),
      ],
    );
    return keys == null
        ? row
        : ParamRowMenu(menu: scalarRowMenu(context, keys), child: row);
  }
}
