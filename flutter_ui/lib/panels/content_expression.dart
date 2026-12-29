import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/expressions.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../widgets/controls.dart';
import 'effect_param_row_frb.dart' show newExpressionLanguage;
import 'expression_editor.dart';
import 'clip_artwork_binding.dart';
import 'package:flutter/foundation.dart' show ValueListenable;

void editContentExpression(BuildContext context, CompositionReference comp,
    LayerReference layer, String? expression, VoidCallback onChanged,
    {BridgeShapeItem? item, Rect? over, ClipArtworkBinding? artwork}) {
  final path = item != null;
  final language = path
      ? BridgeExpressionLanguage.javaScript
      : expression == null
          ? newExpressionLanguage(context)
          : textExpressionLanguage(layer: layer);
  final size = MediaQuery.sizeOf(context);
  final time = artwork == null
      ? context.read<LumitUiState>().timeOn(layer, comp)
      : timeOfFrame(comp, artwork.playhead.value);

  void write(BridgeScalar_Expression? next) {
    final text = next?.field0.trim().isEmpty == true ? null : next?.field0;
    void apply(LayerReference target) {
      if (item != null) {
        final id = artwork?.placement.member(target, item.id) ?? item.id;
        target.setShapePathExpression(id: id, expression: text, time: time);
      } else {
        setTextExpression(
            layer: target,
            expression: text ?? '',
            language: next?.field1 ?? language);
      }
    }
    if (artwork == null) {
      apply(layer);
    } else {
      artwork.edit(apply);
    }
    onChanged();
  }

  showExpressionEditor(
    context: context,
    over:
        over ?? Rect.fromLTWH((size.width - 520) / 2, size.height / 3, 520, 0),
    comp: comp,
    layer: layer,
    value: BridgeScalar_Expression(expression ?? '', language),
    result: path ? ExpressionResult.path : ExpressionResult.text,
    fresh: expression == null,
    onCommit: (next) {
      if (next is BridgeScalar_Expression) write(next);
    },
    onRemove: () {
      if (expression != null) write(null);
    },
  );
}

class ContentExpression extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final ClipArtworkBinding? artwork;
  final BridgeShapeItem? item;
  final String? expression;
  final VoidCallback onChanged;

  const ContentExpression(
      {super.key,
      required this.comp,
      required this.layer,
      this.item,
      this.artwork,
      required this.expression,
      required this.onChanged});

  @override
  State<ContentExpression> createState() => _ContentExpressionState();
}

class _ContentExpressionState extends State<ContentExpression> {
  String? _fault;
  late ValueListenable<int> _frame;
  int? _revision;
  final _validation = ContentExpressionCheck();
  BridgeExpressionLanguage? _language;

  @override
  void initState() {
    super.initState();
    _frame = widget.artwork?.playhead ?? context.read<LumitUiState>().playheadFrame;
    _frame.addListener(_check);
    _refresh();
  }

  @override
  void didUpdateWidget(ContentExpression oldWidget) {
    super.didUpdateWidget(oldWidget);
    final frame = widget.artwork?.playhead ?? context.read<LumitUiState>().playheadFrame;
    final changed = _frame != frame;
    if (changed) {
      _frame.removeListener(_check);
      _frame = frame;
      _frame.addListener(_check);
    }
    if (changed || widget.expression != oldWidget.expression ||
        widget.layer.internallayerId != oldWidget.layer.internallayerId ||
        _revision != context.read<LumitUiState>().model.heldRevision) {
      _refresh();
    }
  }

  void _refresh() {
    _revision = context.read<LumitUiState>().model.heldRevision;
    _language = null;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _check();
    });
  }

  void _check() {
    final expression = widget.expression;
    _validation.check(() {
      if (!mounted || expression == null) return Future<String?>.value();
      if (widget.item == null) {
        _language ??= textExpressionLanguage(layer: widget.layer);
      }
      return contentExpressionFault(
          expression: expression,
          language: _language,
          layer: widget.layer,
          time: timeOfFrame(
              onClock(widget.comp, widget.layer), _frame.value));
    }, (fault) {
      if (mounted && fault != _fault) setState(() => _fault = fault);
    });
  }

  @override
  void dispose() {
    _frame.removeListener(_check);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return HouseButton(
      small: true,
      frameless: true,
      onPressed: () {
        final box = context.findRenderObject() as RenderBox;
        editContentExpression(context, widget.comp, widget.layer,
            widget.expression, widget.onChanged,
            item: widget.item, artwork: widget.artwork, over: box.localToGlobal(Offset.zero) & box.size);
      },
      child: Row(mainAxisSize: MainAxisSize.min, children: [
        if (_fault case final why?)
          LumitTooltip(
              message: why,
              maxWidth: 360,
              child: LumitIcon(LumitIcons.missing, size: 12, colour: t.error)),
        Flexible(
            child: Text(widget.expression ?? l10n.menuAddExpression,
                style: widget.expression == null ? t.body : t.mono,
                maxLines: 1,
                overflow: TextOverflow.ellipsis)),
      ]),
    );
  }
}
