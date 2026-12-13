import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:provider/provider.dart';
import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/timecode.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import '../widgets/time_readout.dart';
import 'graph_editor_frb.dart';
import 'package:lumit_flutter/state/preview_throttle.dart';
import 'graph_maths.dart';
import 'clip_curve_clock.dart';
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';
import 'expression_editor.dart' show showExpressionEditor;
import 'retime_commands.dart';

/// The layer's Retime: which moment of the source, in seconds, the
/// layer shows at this point on its own timeline.
///
/// An ordinary property row — the same stopwatch, the same navigator, the same
/// lane diamonds and the same graph lanes as Position. It sits above Transform
/// and only exists while the layer has been given a Retime (Ctrl+Alt+T), so
/// unlike Volume its scalar arrives on the fold row rather than being read here
/// (no bridge calls while drawing).
class RetimeRow extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final BridgeScalar scalar;
  final CurvePlacement? placement;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final VoidCallback? onLabelTap;

  const RetimeRow({
    super.key,
    required this.comp,
    required this.layer,
    required this.scalar,
    this.placement,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.onLabelTap,
  });

  @override
  State<RetimeRow> createState() => _RetimeRowState();
}

class _RetimeRowState extends State<RetimeRow> {
  /// The value under the pointer during a drag, held so the whole gesture is
  /// one undo step. The picture keeps up in the meantime: a retime drag decides
  /// which frame is decoded, so it previews through its own door
  /// (`renderFrameWithRetime`) rather than by re-compositing pixels already in
  /// hand — the one edit where watching it move is the whole point.
  double? _staged;

  final PreviewThrottle _preview = PreviewThrottle();

  @override
  void dispose() {
    _preview.cancel();
    super.dispose();
  }

  /// The footage's own rate, probed once when the row mounts. Null until the
  /// probe answers, or when the source is not footage (or carries no video
  /// stream) — the comp rate stands in then, so the clock is always usable.
  (int, int)? _sourceFps;

  @override
  void initState() {
    super.initState();
    _probeSourceFps();
  }

  @override
  void didUpdateWidget(RetimeRow oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (widget.layer != oldWidget.layer ||
        widget.placement?.clip.source != oldWidget.placement?.clip.source) {
      _sourceFps = null;
      _probeSourceFps();
    }
  }

  Future<void> _probeSourceFps() async {
    final layer = widget.layer;
    final clip = widget.placement?.clip;
    final source = clip == null
        ? switch (widget.layer.getSourceItem()) {
            ItemReference_Footage(:final field0) => field0,
            _ => null,
          }
        : clip.sourceIsComp || clip.sourceIsSolid
            ? null
            : FootageReference(
                internalproject: widget.layer.internalprojectId,
                internalid: clip.source);
    if (source == null) return;
    final info = await source.mediaInfo();
    if (!mounted ||
        widget.layer != layer ||
        widget.placement?.clip.source != clip?.source ||
        info == null ||
        info.fpsNum <= 0 ||
        info.fpsDen <= 0) {
      return;
    }
    setState(() => _sourceFps = (info.fpsNum, info.fpsDen));
  }

  /// A drag starting on a frame with **no key plants one** holding the value
  /// already showing: nothing moves, and the preview then *replaces* a real
  /// key instead of inserting beside the document's — the aligned path the
  /// transform rows take. Returns whether it planted one.
  bool _plant(BridgeScalar scalar, int frame) {
    if (scalar is! BridgeScalar_Keyframed ||
        scalar.field0
            .any((k) => widget.comp.frameAtTime(time: k.time) == frame)) {
      return false;
    }
    final held = sampledScalar(scalar, timeOfFrame(widget.comp, frame));
    _write(
      value: scalarWithValueAt(scalar, held, widget.comp, frame),
    );
    widget.onChanged();
    return true;
  }

  /// A drag tick: render the map the release will write, without writing it —
  /// and publish it, so the graph's Retime curve follows the drag.
  void _live(BridgeScalar scalar, double value, int frame) {
    setState(() => _staged = value);
    final written = scalarWithValueAt(scalar, value, widget.comp, frame);
    rowValueDrag.value = RowValueDrag(
      layer: widget.layer.internallayerId.toString(),
      retime: true,
      frame: frame,
      value: value,
      keys: written is BridgeScalar_Keyframed ? written.field0 : null,
    );
    final ui = Provider.of<LumitUiState>(context, listen: false);
    _preview.request(() {
      if (widget.placement case final p?) {
        widget.comp.renderFrameWithClipRetime(
            frame: ui.playheadFrame.value,
            scale: ui.viewerScale,
            layer: widget.layer,
            clip: p.clip.id,
            retime: clipCurveClock(written, p.entry, p.clip, local: true));
        return;
      }
      widget.comp.renderFrameWithRetime(
        frame: ui.playheadFrame.value,
        scale: ui.viewerScale,
        layer: widget.layer,
        retime: written,
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final scalar = widget.scalar;
    final animated = scalar is BridgeScalar_Keyframed;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final playhead = ui.playheadFrame;
    final seconds = ui.workspace.interface.retimeInSeconds;
    // The clock face counts *source* frames, so it runs at the footage's own
    // rate — 600 fps footage counts to :599 whatever the comp's rate says.
    final (fpsNum, fpsDen) = _sourceFps ?? ui.model.fpsExact;

    return ValueListenableBuilder<int>(
      valueListenable: playhead,
      builder: (context, frame, _) {
        final value = _staged ??
            switch (scalar) {
              BridgeScalar_Static(:final field0) => field0,
              _ => sampledScalar(scalar, timeOfFrame(widget.comp, frame)),
            };
        final keys = KeyframeControlsFrb(
          scalars: [scalar],
          comp: widget.comp,
          onSeek: widget.onSeek,
          rowKey: 'tl-retime',
          navigatorApart: true,
          // Alt+click: an expression on the map, `loopOut("cycle")` for one.
          onExpression: () {
            final size = MediaQuery.sizeOf(context);
            showExpressionEditor(
              context: context,
              over: Rect.fromLTWH(
                  (size.width - 520) / 2, size.height / 3, 520, 0),
              value: scalar is BridgeScalar_Expression
                  ? scalar
                  : BridgeScalar_Expression(
                      value.toString(), ui.workspace.defaultExpressionLanguage),
              fresh: scalar is! BridgeScalar_Expression,
              held: scalar,
              comp: widget.comp,
              layer: widget.layer,
              decimals: 3,
              onCommit: (next) {
                _write(value: next);
                widget.onChanged();
              },
            );
          },
          onWrite: (next) {
            _write(value: next.single);
            widget.onChanged();
          },
        );
        final row = Row(
          children: [
            keys,
            const SizedBox(width: 4),
            Expanded(
              child: HoverMark(
                builder: (context, lit) => GestureDetector(
                  key: const ValueKey('tl-retime-name'),
                  behavior: HitTestBehavior.opaque,
                  onTap: widget.onLabelTap,
                  child: Row(
                    children: [
                      Flexible(
                        child: Text(t.propertyCase(l10n.retime),
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: t.body.copyWith(
                                color: Color.lerp(
                                    t.body.color, t.textPrimary, lit))),
                      ),
                      if (_speedAt(frame) case final speed?) ...[
                        const SizedBox(width: 8),
                        Text(
                          '${speedText(speed, fine: false)}'
                          '${l10n.unitSymbolPercent}',
                          key: const ValueKey('tl-retime-speed'),
                          style: t.mono.copyWith(
                              fontSize: wellTextSize, color: t.textMuted),
                        ),
                      ],
                    ],
                  ),
                ),
              ),
            ),
            if (keys.trailingNavigator case final nav?) nav,
            SizedBox(
              width: widget.valueColumn.width,
              child: seconds
                  ? (animated
                      ? KeyedValueField(
                          fieldKey: const ValueKey('tl-retime-seconds'),
                          onLive: (v) => _live(scalar, v, frame),
                          onStart: () => _plant(scalar, frame),
                          value: value,
                          // The same open range a transform axis gets: a
                          // source time before zero or past the end simply
                          // holds the end frame (docs/04 §7), so clamping the
                          // field would only fight the drag.
                          min: -100000,
                          max: 100000,
                          decimals: 3,
                          suffix: ' s',
                          speed: 0.02,
                          onCommit: (v) => _commitAt(scalar, v, frame),
                        )
                      : DragValueField(
                          key: const ValueKey('tl-retime-seconds'),
                          value: value,
                          min: -100000,
                          max: 100000,
                          decimals: 3,
                          suffix: ' s',
                          speed: 0.02,
                          onChanged: (v) => _commitAt(scalar, v, frame),
                          onChangeLive: (v) =>
                              _live(scalar, v.toDouble(), frame),
                          onChangeEnd: (v) => _commitAt(scalar, v, frame),
                          onDragCancel: () => setState(() => _staged = null),
                        ))
                  // The clock face: which moment of the source is showing,
                  // written the way every other time in the editor is written.
                  // Dragged and typed in whole source frames — a timecode
                  // cannot say "between two frames", which is what the seconds
                  // setting is for.
                  : TimeReadout(
                      key: const ValueKey('tl-retime-seconds'),
                      frame: _frameOfSeconds(value, fpsNum, fpsDen),
                      format: (f) => timecodeOfRateSigned(f, fpsNum, fpsDen),
                      parse: (text) =>
                          framesOfTimecodeSigned(text, fpsNum, fpsDen),
                      widthChars: timecodeChars(fpsNum, fpsDen) + 1,
                      // A value in a property row, so the value well's own
                      // 11px mono (§12A.6) — `t.mono` bare is 12, a size no
                      // mockup draws anywhere and the one number in the
                      // Timeline that still read a step larger than the rest.
                      style: t.mono.copyWith(fontSize: wellTextSize),
                      // **In a well, like every other property row's value**:
                      // the clock face is dragged and typed into exactly as
                      // the seconds face beside it is, and that face has
                      // always been a `DragValueField` with a recess round it.
                      // This one was bare text that happened to answer a drag,
                      // which is the one thing a value must never be.
                      well: true,
                      minFrame: -100000,
                      maxFrame: 100000,
                      draggable: true,
                      onDragLive: (f) => _live(
                          scalar, _secondsOfFrame(f, fpsNum, fpsDen), frame),
                      onCommit: (f) => _commitAt(
                          scalar, _secondsOfFrame(f, fpsNum, fpsDen), frame),
                      onDragCancel: () => setState(() => _staged = null),
                    ),
            ),
            SizedBox(width: widget.valueColumn.rightInset),
          ],
        );
        return ParamRowMenu(
          menu: scalarRowMenu(context, keys, host: (context, at, rows) {
            if (widget.placement case final p?) {
              showClipRetimeMenu(
                  context, ui, [(layer: widget.layer, clip: p.clip)], at,
                  more: rows);
            } else {
              showRetimeMenuFor(context, widget.layer, at, more: rows);
            }
          }),
          child: row,
        );
      },
    );
  }

  /// The map's speed at comp frame [frame], in per cent, or null where it is
  /// playing at 100% or isn't keyed.
  double? _speedAt(int frame) {
    final scalar = widget.scalar;
    if (scalar is! BridgeScalar_Keyframed) return null;
    final fps = Provider.of<LumitUiState>(context, listen: false).model.fps;
    if (fps <= 0) return null;
    final speed = evaluateKeysSpeed(scalar.field0, frame / fps) * 100;
    return (speed - 100).abs() < 0.05 ? null : speed;
  }

  /// A source time in seconds as a whole source frame, and back.
  ///
  /// At the footage's own rate where the source is footage whose rate is
  /// known; at the composition's rate until the probe answers, and for
  /// everything else.
  static int _frameOfSeconds(double seconds, int fpsNum, int fpsDen) {
    if (fpsDen <= 0 || fpsNum <= 0) return 0;
    return (seconds * fpsNum / fpsDen).round();
  }

  static double _secondsOfFrame(int frame, int fpsNum, int fpsDen) =>
      fpsNum <= 0 ? 0 : frame * (fpsDen <= 0 ? 1 : fpsDen) / fpsNum;

  void _commitAt(BridgeScalar scalar, num value, int frame) {
    // The write is the last word on the gesture: a held preview tick after it
    // would put the provisional picture back.
    _preview.cancel();
    rowValueDrag.value = null;
    _write(
      value: scalarWithValueAt(scalar, value.toDouble(), widget.comp, frame),
    );
    setState(() => _staged = null);
    widget.onChanged();
  }

  void _write({required BridgeScalar value}) {
    if (widget.placement case final p?) {
      widget.layer.setClipRetime(
          clip: p.clip.id,
          value: clipCurveClock(value, p.entry, p.clip, local: true));
    } else {
      widget.layer.setRetimeProperty(value: value);
    }
  }
}
