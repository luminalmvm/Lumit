// The Timeline's puppet rows: a pin, and each of its animatable numbers
// (docs/impl/puppet.md §5).
//
// **In plain terms.** A layer with pins in it grows a **Puppet** heading in the
// Timeline, the way a masked layer grows a Masks one, with a row per pin under
// it and a row per number under each pin. Everything a puppet does over time is
// therefore edited where everything else is: the same stopwatch, the same
// diamonds, the same graph. There is no puppet timeline, because a pin is an
// ordinary animated property and never needed one.
//
// A pin is renamed inline like a mask, and deleted from the same right-click
// menu. The **extent** — how far a starch, overlap or bend pin reaches — sits in
// the value column on the pin's own row, where a mask keeps its opacity, because
// it is the one number on a pin that cannot be animated: which vertices a pin
// reaches is a fact about the mesh at rest, and that is what lets the solver
// factor its matrices once.

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import 'clip_artwork_binding.dart';
import 'effect_param_row_frb.dart' show contentExpressionField;
import 'keyframe_controls_frb.dart';
import 'param_row_menu.dart';
import 'layer_fold_frb.dart';
import 'timeline_mask_rows_frb.dart' show ItemOpacityRow;

LumitIcon puppetPinIcon(BridgePuppetPinKind kind) => switch (kind) {
      BridgePuppetPinKind.position => LumitIcon.puppetPin,
      BridgePuppetPinKind.starch => LumitIcon.puppetStarch,
      BridgePuppetPinKind.overlap => LumitIcon.puppetOverlap,
      BridgePuppetPinKind.bend => LumitIcon.puppetBend,
    };

class PuppetPinRow extends StatelessWidget {
  final ClipArtworkBinding? artwork;
  final LayerReference layer;
  final BridgePuppetPin pin;
  final ValueColumn valueColumn;
  final VoidCallback onChanged;

  const PuppetPinRow({
    super.key,
    required this.layer,
    required this.pin,
    required this.valueColumn,
    required this.onChanged,
    this.artwork,
  });

  void _write(BridgePuppetPin next) {
    try {
      if (artwork case final binding?) {
        binding.editToolItem(pin.id, (layer, id) =>
            layer.setPuppetPin(pin: puppetPinCopy(next, id: id)));
      } else {
        layer.setPuppetPin(pin: next);
      }
      onChanged();
    } catch (_) {
    }
  }

  @override
  Widget build(BuildContext context) => ItemOpacityRow(
        icon: puppetPinIcon(pin.kind),
        name: pin.name,
        keyPrefix: 'tl-puppet-pin',
        id: pin.id.toString(),
        // A position pin reaches nothing — it takes hold of one spot — so its
        // value column is empty rather than showing a number that governs
        // nothing.
        opacity: null,
        valueColumn: valueColumn,
        onRename: (name) => _write(puppetPinCopy(pin, name: name)),
        onDelete: () {
          try {
            if (artwork case final binding?) {
              binding.editToolItem(pin.id, (layer, id) => layer.deletePuppetPin(id: id));
            } else {
              layer.deletePuppetPin(id: pin.id);
            }
            onChanged();
          } catch (_) {
          }
        },
        deleteLabel: l10n.deletePuppetPin,
        extra: pin.kind == BridgePuppetPinKind.position
            ? null
            : _ExtentField(pin: pin, onCommit: _write),
      );
}

/// A starch, overlap or bend pin's **extent**: how far it reaches, in the rest
/// mesh's own pixels.
///
/// Not animatable, so it has no stopwatch and no lane; it is a plain field on
/// the pin's own row, staged during the drag and committed once on release, so
/// one drag is one op and one undo step.
class _ExtentField extends StatefulWidget {
  final BridgePuppetPin pin;
  final void Function(BridgePuppetPin) onCommit;

  const _ExtentField({required this.pin, required this.onCommit});

  @override
  State<_ExtentField> createState() => _ExtentFieldState();
}

class _ExtentFieldState extends State<_ExtentField> {
  double? _staged;

  void _commit(num v) {
    setState(() => _staged = null);
    widget.onCommit(puppetPinCopy(widget.pin, extent: v.toDouble()));
  }

  @override
  Widget build(BuildContext context) => SizedBox(
        width: valueCellWidth,
        child: LumitTooltip(
          message: l10n.tipPuppetExtent,
          child: DragValueField(
            key: ValueKey<String>('tl-puppet-extent-${widget.pin.id}'),
            value: _staged ?? widget.pin.extent,
            min: 1,
            max: 10000,
            suffix: ' px',
            onChanged: _commit,
            onChangeLive: (v) => setState(() => _staged = v.toDouble()),
            onChangeEnd: _commit,
            onDragCancel: () => setState(() => _staged = null),
          ),
        ),
      );
}

/// One of a pin's animatable numbers — where it stands, how much it stiffens,
/// the turn and the size it makes.
///
/// The same shape as the mask and stroke value rows beside it, and for the same
/// reasons: the value is staged while it is dragged, the release commits one op,
/// and an edit on an animated one lands on the key under the playhead rather
/// than flattening the curve.
///
/// **No live preview while it drags**, like the text animator rows: a puppet has
/// no preview call of its own, so the picture catches up when the drag is let
/// go. The op, the undo step and the committed value are the same either way.
class PuppetPinValueRow extends StatefulWidget {
  final ClipArtworkBinding? artwork;
  final CompositionReference comp;
  final LayerReference layer;
  final BridgePuppetPin pin;
  final PuppetValue value;
  final ValueColumn valueColumn;
  final int playheadFrame;
  final ValueChanged<int> onSeek;
  final VoidCallback onChanged;

  final String? nameGroup;

  const PuppetPinValueRow({
    this.nameGroup,
    super.key,
    required this.comp,
    required this.layer,
    required this.pin,
    required this.value,
    required this.valueColumn,
    required this.playheadFrame,
    required this.onSeek,
    required this.onChanged,
    this.artwork,
  });

  @override
  State<PuppetPinValueRow> createState() => _PuppetPinValueRowState();
}

class _PuppetPinValueRowState extends State<PuppetPinValueRow> {
  double? _staged;

  BridgeScalar get _scalar => puppetScalarOf(widget.pin, widget.value);

  String get _rowKey => 'tl-puppet-${widget.value.name}-${widget.pin.id}';

  /// The range and the unit each number is read in. Position is layer pixels
  /// and unbounded in practice; a starch amount runs 0..100 and an overlap's
  /// −100..100, positive in front; a bend turns in degrees and scales in per
  /// cent, with 100 the natural size.
  (double, double, String) get _range => switch (widget.value) {
        PuppetValue.positionX || PuppetValue.positionY => (-100000, 100000, ' px'),
        PuppetValue.rotation => (-100000, 100000, '°'),
        PuppetValue.scale => (1, 1000, '%'),
        PuppetValue.amount =>
          widget.pin.kind == BridgePuppetPinKind.overlap
              ? (-100, 100, '%')
              : (0, 100, '%'),
      };

  void _write(BridgeScalar v) {
    setState(() => _staged = null);
    try {
      final next = puppetPinWithScalar(widget.pin, widget.value, v);
      if (widget.artwork case final artwork?) {
        artwork.editToolItem(next.id, (layer, id) =>
            layer.setPuppetPin(pin: puppetPinCopy(next, id: id)));
      } else {
        widget.layer.setPuppetPin(pin: next);
      }
      widget.onChanged();
    } catch (_) {
    }
  }

  void _commitStatic(num v) => _write(BridgeScalar.static_(v.toDouble()));

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final keys = KeyframeControlsFrb(
      scalars: [_scalar],
      onWrite: (s) => _write(s.first),
      comp: widget.comp,
      onSeek: widget.onSeek,
      rowKey: _rowKey,
      playheadOverride: widget.artwork?.playhead,
      navigatorApart: true,
    );
    return ParamRowMenu(
      menu: scalarRowMenu(context, keys,
          defaults: switch (widget.value) {
            PuppetValue.rotation => const [0],
            PuppetValue.scale => const [100],
            _ => null,
          }),
      child: Row(
        children: [
          keys,
          const SizedBox(width: 4),
          Expanded(
            child: Row(children: [
              propertyLabel(t, widget.nameGroup, Text(t.propertyCase(puppetValueLabel(widget.value)),
                  style: t.body.copyWith(color: t.textMuted), overflow: TextOverflow.ellipsis)),
            ]),
          ),
          if (keys.trailingNavigator case final nav?) nav,
          SizedBox(
            width: widget.valueColumn.width,
            child: Align(
              alignment: Alignment.centerLeft,
              child: SizedBox(width: valueCellWidth, child: _field()),
            ),
          ),
          SizedBox(width: widget.valueColumn.rightInset),
        ],
      ),
    );
  }

  Widget _field() {
    final key = ValueKey<String>(_rowKey);
    final (min, max, suffix) = _range;
    final scalar = _scalar;
    if (scalar is BridgeScalar_Expression) {
      return contentExpressionField(scalar,
          layer: widget.layer,
          comp: widget.comp,
          frame: widget.playheadFrame,
          onWrite: _write);
    }
    if (scalar is! BridgeScalar_Keyframed) {
      final stored =
          _staged ?? (scalar is BridgeScalar_Static ? scalar.field0 : 0.0);
      return DragValueField(
        key: key,
        value: stored,
        min: min,
        max: max,
        decimals: 1,
        suffix: suffix,
        onChanged: _commitStatic,
        onChangeLive: (v) => setState(() => _staged = v.toDouble()),
        onChangeEnd: _commitStatic,
        onDragCancel: () => setState(() => _staged = null),
      );
    }
    return PlayheadKeyedField(
      fieldKey: key,
      scalar: scalar,
      comp: widget.comp,
      min: min,
      max: max,
      suffix: suffix,
      onWrite: _write,
      playheadOverride: widget.artwork?.playhead,
    );
  }
}
