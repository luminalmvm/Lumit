// The expression editor: the well an expression is written in.
//
// A property row has room for a few characters of code, which is not enough
// to write in. So the row only shows the expression, and pressing it opens
// this over the row: several lines, wide enough to read, with the number the
// expression works out underneath. The Timeline shows the same text in the
// row's lane and opens the same editor across it.
//
// Clicking away keeps what was typed, as it does for every other value.
// Escape puts back what was there.

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/expressions.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/widgets/autofill.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/expression_language.dart';
import '../widgets/controls.dart';
import 'effect_param_row_frb.dart' show ExpressionTextEditingController;
import 'graph_channels.dart';
import 'graph_edits.dart';
import 'layer_fold_frb.dart' show MaskValue;
import 'property_link.dart';

const double _minWidth = 460;

enum ExpressionResult { number, text, path }

class ContentExpressionCheck {
  bool _busy = false;
  Future<String?> Function()? _pending;

  Future<void> check(
      Future<String?> Function() read, ValueChanged<String?> report) async {
    _pending = read;
    if (_busy) return;
    _busy = true;
    try {
      while (_pending != null) {
        final next = _pending!;
        _pending = null;
        final fault = await next();
        if (_pending == null) report(fault);
      }
    } finally {
      _busy = false;
    }
  }
}

/// Open the editor over [over], a box in window coordinates.
///
/// [onLive] is handed each change as it is typed, for a row that can preview
/// one. [onCommit] is handed what the property ends up holding: the new
/// expression, or what [expressionTakenOff] leaves when it was taken off,
/// unless [onRemove] is given to do that.
/// [fresh] is an expression that was only just put there, holding the number
/// the property had, so it opens selected and the first key typed replaces it.
/// [held] is what the property holds, when that is not [value]. [decimals]
/// is how many its value field shows.
Future<void> showExpressionEditor({
  required BuildContext context,
  required Rect over,
  required BridgeScalar_Expression value,
  required CompositionReference comp,
  required LayerReference layer,
  void Function(BridgeScalar_Expression draft)? onLive,
  required void Function(BridgeScalar next) onCommit,
  VoidCallback? onRemove,
  bool fresh = false,
  BridgeScalar? held,
  BridgeExpressionRow? row,
  int decimals = 2,
  ExpressionResult result = ExpressionResult.number,
  void Function(BridgeScalar_Expression draft)? onConvert,
}) async {
  final frame =
      Provider.of<LumitUiState>(context, listen: false).playheadFrame.value;
  final time = timeOfFrame(onClock(comp, layer), frame);
  var draft = value;
  var cancelled = false;
  var removed = false;
  var converted = false;
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final typing = Provider.of<LumitState?>(context, listen: false)?.heldTyping;
  var kept = value;
  void keep() {
    if (draft == kept) return;
    kept = draft;
    onCommit(draft);
  }

  typing?.add(keep);
  await showLumitPopup<void>(
    context: context,
    position: over.topLeft,
    // The footer's link mark is dragged onto rows behind the editor, so the
    // rows must still feel the pointer while it is up.
    hoverThrough: true,
    builder: (close) => _ExpressionEditor(
      width: math.max(over.width, _minWidth),
      value: value,
      fresh: fresh,
      result: result,
      decimals: decimals,
      layerId: layer.internallayerId,
      sample: (scalar) => sampleScalarWithContext(
          scalar: scalar,
          time: time,
          layer: layer,
          held: held ?? value,
          row: row),
      contentFault: (scalar) => contentExpressionFault(
          expression: scalar.field0,
          layer: layer,
          time: time,
          language: result == ExpressionResult.path ? null : scalar.field1),
      fault: (scalar) => expressionFault(
          expression: scalar.field0,
          language: scalar.field1,
          time: time,
          layer: layer,
          held: held ?? value,
          row: row),
      onDraft: (next) {
        draft = next;
        onLive?.call(next);
      },
      onDone: () => close(null),
      onCancel: () {
        cancelled = true;
        close(null);
      },
      onRemove: () {
        removed = true;
        close(null);
      },
      // An expression only just seeded with the number has nothing to bake.
      onConvert: fresh || result != ExpressionResult.number
          ? null
          : () {
              converted = true;
              close(null);
            },
    ),
  );
  typing?.remove(keep);
  if (converted && onConvert != null) {
    onConvert(draft);
  } else if (converted) {
    final keys = expressionAsKeys(ui,
        expression: draft, comp: comp, layer: layer, held: held, row: row);
    if (keys != null) onCommit(keys);
  } else if (removed && onRemove != null) {
    onRemove();
  } else if (removed && held != null && held is! BridgeScalar_Expression) {
    if (kept != value) onCommit(held);
  } else if (removed) {
    // The number the expression was showing, so the picture does not move.
    onCommit(expressionTakenOff(
        value,
        sampleScalarWithContext(
            scalar: draft,
            time: time,
            layer: layer,
            held: held ?? value,
            row: row)));
  } else if (!cancelled) {
    keep();
  } else if (kept != value || (draft != value && onLive != null)) {
    // A cancelled edit that was previewed has to be written back over it.
    onCommit(value);
  }
}

class _ExpressionEditor extends StatefulWidget {
  final double width;
  final BridgeScalar_Expression value;
  final bool fresh;
  final ExpressionResult result;
  final int decimals;
  final double Function(BridgeScalar_Expression scalar) sample;

  /// Why the expression gives no number, or null when it does.
  final String? Function(BridgeScalar_Expression scalar) fault;
  final Future<String?> Function(BridgeScalar_Expression scalar) contentFault;
  final ValueChanged<BridgeScalar_Expression> onDraft;
  final VoidCallback onDone;
  final VoidCallback onCancel;
  final VoidCallback onRemove;
  final VoidCallback? onConvert;

  /// The layer the expression is on, for the short form of a reference.
  final UuidValue layerId;

  const _ExpressionEditor({
    required this.width,
    required this.value,
    required this.fresh,
    required this.result,
    required this.decimals,
    required this.layerId,
    required this.sample,
    required this.fault,
    required this.contentFault,
    required this.onDraft,
    required this.onDone,
    required this.onCancel,
    required this.onRemove,
    this.onConvert,
  });

  @override
  State<_ExpressionEditor> createState() => _ExpressionEditorState();
}

class _ExpressionEditorState extends State<_ExpressionEditor> {
  late final ExpressionTextEditingController _text =
      ExpressionTextEditingController(
          text: widget.value.field0,
          language: expressionGrammar(widget.value.field1));
  final FocusNode _focus = FocusNode();
  late BridgeScalar_Expression _draft = widget.value;
  String? _fault;
  double? _sample;

  final _check = ContentExpressionCheck();

  void _read() {
    if (widget.result == ExpressionResult.number) {
      _fault = widget.fault(_draft);
      _sample = _fault == null ? widget.sample(_draft) : null;
      return;
    }
    final draft = _draft;
    _check.check(
        () => !mounted || draft.field0.trim().isEmpty
            ? Future<String?>.value()
            : widget.contentFault(draft), (fault) {
      if (mounted && fault != _fault) setState(() => _fault = fault);
    });
  }

  @override
  void initState() {
    super.initState();
    if (widget.fresh) {
      _text.selection =
          TextSelection(baseOffset: 0, extentOffset: _text.text.length);
    }
    _read();
    _text.addListener(_changed);
  }

  @override
  void dispose() {
    _text.dispose();
    _focus.dispose();
    super.dispose();
  }

  /// The controller also speaks when only the caret moved, which is no change.
  void _changed() => _write(BridgeScalar_Expression(_text.text, _draft.field1));

  /// A reference dropped from the footer's mark: in at the caret, or in place
  /// of what is selected, with the caret after it.
  void _insert(String reference) {
    final v = _text.value;
    final sel = v.selection.isValid
        ? v.selection
        : TextSelection.collapsed(offset: v.text.length);
    final text = v.text.replaceRange(sel.start, sel.end, reference);
    _text.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: sel.start + reference.length),
    );
    _focus.requestFocus();
  }

  void _write(BridgeScalar_Expression next) {
    if (next == _draft) return;
    setState(() {
      _draft = next;
      _read();
    });
    widget.onDraft(next);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    _text.language = expressionGrammar(_draft.field1);
    // The well grows with what is written, between a few lines and a page.
    final lines = '\n'.allMatches(_text.text).length + 1;
    final lineHeight = (t.mono.fontSize ?? 11) * (t.mono.height ?? 1.4);
    final fault = _fault;
    return FloatSurface(
      width: widget.width,
      // Ctrl+Enter is done, since Enter alone is a new line.
      child: Focus(
        canRequestFocus: false,
        skipTraversal: true,
        onKeyEvent: (_, event) {
          final keys = HardwareKeyboard.instance;
          if (event is KeyDownEvent &&
              event.logicalKey == LogicalKeyboardKey.enter &&
              (keys.isControlPressed || keys.isMetaPressed)) {
            widget.onDone();
            return KeyEventResult.handled;
          }
          return KeyEventResult.ignored;
        },
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              height: lines.clamp(4, 18) * lineHeight + 8,
              child: HouseTextField(
                key: const ValueKey('expression-editor-text'),
                controller: _text,
                focusNode: _focus,
                width: double.infinity,
                autofocus: true,
                multiline: true,
                indentOnTab: true,
                topAlign: true,
                style: t.mono,
                hint: widget.result == ExpressionResult.number
                    ? l10n.expressionHint
                    : null,
                autofill: _draft.field1 == BridgeExpressionLanguage.rhai
                    ? ExpressionAutofillGenerator()
                    : null,
                onCancelled: widget.onCancel,
              ),
            ),
            Padding(
              padding: const EdgeInsets.only(top: 6),
              child: LayoutBuilder(builder: (context, box) {
                // The two words share what the number, the mark and the
                // language leave, and shorten rather than run off the edge.
                final words = widget.onConvert == null ? 1 : 2;
                final room = math.max(40.0,
                    (box.maxWidth - 56 - 22 - 6 - 110 - 12 * words) / words);
                Widget word(String text) => ConstrainedBox(
                      constraints: BoxConstraints(maxWidth: room),
                      child: Text(text,
                          style: t.small,
                          maxLines: 1,
                          softWrap: false,
                          overflow: TextOverflow.ellipsis),
                    );
                return Row(
                  children: [
                    // What it comes to, or why it comes to nothing. The engine
                    // words the reason, and it names the line.
                    Expanded(
                      child: fault != null
                          ? Text(
                              fault,
                              key: const ValueKey('expression-editor-fault'),
                              style: t.small.copyWith(color: t.error),
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                            )
                          : _sample == null
                              ? const SizedBox.shrink()
                              : Text(
                                  '= ${_sample!.toStringAsFixed(widget.decimals)}',
                                  key:
                                      const ValueKey('expression-editor-value'),
                                  style: t.mono.copyWith(color: t.textMuted),
                                  softWrap: false,
                                  overflow: TextOverflow.ellipsis,
                                ),
                    ),
                    LinkMark(
                      key: const ValueKey('expression-editor-link'),
                      always: true,
                      name: l10n.menuAddExpression,
                      link: PropertyLink(
                        layer: widget.layerId,
                        language: _draft.field1,
                        insert: _insert,
                      ),
                    ),
                    if (widget.onConvert case final convert?)
                      HouseButton(
                        key: const ValueKey('expression-editor-convert'),
                        small: true,
                        frameless: true,
                        onPressed: convert,
                        child: word(l10n.expressionConvertToKeyframes),
                      ),
                    HouseButton(
                      key: const ValueKey('expression-editor-remove'),
                      small: true,
                      frameless: true,
                      onPressed: widget.onRemove,
                      child: word(l10n.removeExpression),
                    ),
                    const SizedBox(width: 6),
                    if (widget.result != ExpressionResult.path)
                      SizedBox(
                        width: 110,
                        height: 22,
                        child: ExpressionLanguagePicker(
                          key: const ValueKey('expression-editor-language'),
                          value: _draft.field1,
                          onChanged: (language) {
                            _write(
                                BridgeScalar_Expression(_text.text, language));
                            // Back to the text, so Escape still reaches it.
                            _focus.requestFocus();
                          },
                        ),
                      ),
                  ],
                );
              }),
            ),
          ],
        ),
      ),
    );
  }
}

/// [expression] as keys, one a frame across [layer]'s span, each holding the
/// number it comes to there, for Convert to keyframes. Null when the layer is
/// not in the open composition.
BridgeScalar? axisAsKeys(BridgeScalar held, BridgeScalar first,
        BridgeScalar_Expression draft,
        BridgeScalar? Function(BridgeScalar_Expression expression) keysOf) =>
    switch (held) {
      _ when held == first || first is! BridgeScalar_Expression =>
        keysOf(draft),
      final BridgeScalar_Expression own => keysOf(own),
      _ => held,
    };

BridgeScalar? expressionAsKeys(
  LumitUiState ui, {
  required BridgeScalar_Expression expression,
  required CompositionReference comp,
  required LayerReference layer,
  BridgeScalar? held,
  BridgeExpressionRow? row,
}) {
  final info = ui.model.byId(layer.internallayerId)?.info;
  if (info == null) return null;
  final last = math.max(info.inFrame, info.outFrame - 1);
  final own = flatComp(comp);
  try {
    return BridgeScalar.keyframed([
      for (var frame = info.inFrame; frame <= last; frame++)
        BridgeKeyframe(
          time: timeOfFrame(own, frame),
          value: sampleScalarWithContext(
              scalar: expression,
              time: timeOfFrame(own, frame),
              layer: layer,
              held: held ?? expression,
              row: row),
          interpIn: const BridgeSideInterp.linear(),
          interpOut: const BridgeSideInterp.linear(),
        ),
    ]);
  } catch (_) {
    // The layer or its comp went away under the press.
    return null;
  }
}

/// What Remove expression leaves on a row that held [expression]: the keys
/// kept under it, or [number], the number it was showing, when it kept none.
BridgeScalar expressionTakenOff(BridgeScalar expression, double number) =>
    switch (expression) {
      BridgeScalar_Expression(field2: final keys?) when keys.isNotEmpty =>
        BridgeScalar.keyframed(keys),
      _ => BridgeScalar.static_(number),
    };

/// How many decimals [channel]'s value field shows, which the number its
/// expression comes to is shown with too.
int expressionDecimals(GraphChannel channel) {
  if (channel.param case final param?) {
    return param.kind is BridgeParamKind_Int ? 0 : 2;
  }
  if (channel.maskValue case final value?) {
    return value == MaskValue.opacity ? 0 : 1;
  }
  return switch (channel.prop) {
    BridgeTransformProp.opacity || BridgeTransformProp.zoom => 0,
    null => 2,
    _ => 1,
  };
}

Map<GraphChannel, BridgeScalar> rowWithoutExpression(
        LumitUiState ui, CompositionReference comp, GraphChannel channel) =>
    {
      for (final axis in [channel, ...rowHalvesOf(channel)])
        axis: switch (axis.scalar) {
          final BridgeScalar_Expression e => expressionTakenOff(
              e,
              sampleScalarWithContext(
                  scalar: e,
                  time: ui.timeOn(axis.entry.layer, comp),
                  layer: axis.entry.layer,
                  row: axis.expressionRow)),
          final other => other,
        },
    };

Map<GraphChannel, BridgeScalar> rowAsKeys(LumitUiState ui,
        CompositionReference comp, GraphChannel channel,
        BridgeScalar_Expression expression) =>
    {
      for (final axis in [channel, ...rowHalvesOf(channel)])
        if (axisAsKeys(
                axis.scalar,
                channel.scalar,
                expression,
                (e) => expressionAsKeys(ui,
                    expression: e,
                    comp: comp,
                    layer: axis.entry.layer,
                    held: axis.scalar,
                    row: axis.expressionRow))
            case final keys?)
          axis: keys,
    };

InlineSpan expressionLine(
        BuildContext context, BridgeScalar_Expression value) =>
    ExpressionTextEditingController.spanOf(
      context,
      value.field0.replaceAll(RegExp(r'\s*\n\s*'), ' '),
      expressionGrammar(value.field1),
    );

/// The lane of a property row an expression drives.
///
/// Such a row has no keys to draw, so its lane shows the expression instead,
/// and pressing it opens the editor across the lane. A row of two axes shows
/// each axis's own.
class ExpressionLane extends StatelessWidget {
  final List<GraphChannel> channels;

  /// Whether each is named, which a row of more than one axis needs.
  final bool named;
  final CompositionReference comp;

  /// The lanes' sideways scroll, so the text stays in view as they move.
  final ScrollController? hScroll;
  final bool locked;
  final VoidCallback onChanged;

  const ExpressionLane({
    super.key,
    required this.channels,
    required this.named,
    required this.comp,
    required this.hScroll,
    required this.locked,
    required this.onChanged,
  });

  Widget _cell(BuildContext context, GraphChannel channel) {
    final t = ThemeScope.of(context).theme;
    final value = channel.scalar as BridgeScalar_Expression;
    return Expanded(
      child: HoverMark(
        cursor: SystemMouseCursors.text,
        builder: (context, lit) => GestureDetector(
          key: ValueKey<String>('tl-expression-${channel.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: locked
              ? null
              : () {
                  final box = context.findRenderObject() as RenderBox;
                  final ui = Provider.of<LumitUiState>(context, listen: false);
                  void write(Map<GraphChannel, BridgeScalar> edits) {
                    commitChannelEdits(edits, replace: true);
                    onChanged();
                  }

                  showExpressionEditor(
                    context: context,
                    over: box.localToGlobal(Offset.zero) & box.size,
                    value: value,
                    comp: comp,
                    layer: channel.entry.layer,
                    row: channel.expressionRow,
                    decimals: expressionDecimals(channel),
                    onRemove: () =>
                        write(rowWithoutExpression(ui, comp, channel)),
                    onConvert: (draft) =>
                        write(rowAsKeys(ui, comp, channel, draft)),
                    onCommit: (next) => write({channel: next}),
                  );
                },
          child: Container(
            alignment: Alignment.centerLeft,
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Opacity(
              opacity: 0.7 + 0.3 * lit,
              child: Text.rich(
                TextSpan(children: [
                  // The axis letter, which a channel's label ends in.
                  if (named)
                    TextSpan(
                      text: '${channel.label.split(' ').last}  ',
                      style: t.small.copyWith(color: t.textMuted),
                    ),
                  expressionLine(context, value),
                ]),
                maxLines: 1,
                softWrap: false,
                overflow: TextOverflow.ellipsis,
              ),
            ),
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final row = Row(
      children: [for (final channel in channels) _cell(context, channel)],
    );
    final scroll = hScroll;
    if (scroll == null) return row;
    // The lane is as long as the composition and slides under the panel, so
    // the text is held to the part of it on screen.
    return AnimatedBuilder(
      animation: scroll,
      child: row,
      builder: (context, child) {
        final position = scroll.hasClients ? scroll.positions.first : null;
        final laidOut = position != null &&
            position.hasPixels &&
            position.hasViewportDimension;
        return Align(
          alignment: Alignment.centerLeft,
          child: Padding(
            padding: EdgeInsets.only(left: laidOut ? position.pixels : 0),
            child: SizedBox(
              width: laidOut ? position.viewportDimension : null,
              child: child,
            ),
          ),
        );
      },
    );
  }
}
