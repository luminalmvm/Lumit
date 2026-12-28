import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'timeline_extras_frb.dart' show showMenuAt;

const int _mostColours = 12;

String reactionGlyph(String? id) => switch (id) {
      'pulse' => LumitIcons.reactionPulse,
      'pulse_running' => LumitIcons.reactionPulseRunning,
      'oscillate' => LumitIcons.reactionOscillate,
      'oscillate_running' => LumitIcons.reactionOscillateRunning,
      'wiggle' => LumitIcons.reactionWiggle,
      'strobe' => LumitIcons.reactionStrobe,
      'gate' => LumitIcons.reactionGate,
      'step' => LumitIcons.reactionStep,
      'step_back' => LumitIcons.reactionStepBack,
      'rise' => LumitIcons.reactionRise,
      'bounce' => LumitIcons.reactionBounce,
      _ => LumitIcons.audio,
    };

typedef ReactionDial = ({
  BridgeDial dial,
  String label,
  double value,
  String? suffix,
  double speed,
  int decimals,
  double min,
});

List<ReactionDial> reactionDials(
    {required String? reaction,
    required bool retime,
    required double? amount,
    required double? base,
    required double? speed,
    required double? steps}) {
  final percent = retime ? l10n.unitSymbolPercent : null;
  final adds = const {'pulse_running', 'rise'}.contains(reaction);
  return [
    if (amount != null)
      (
        dial: BridgeDial.amount,
        label: l10n.reactionAmount,
        value: amount,
        suffix: adds ? '${percent ?? ''}${l10n.reactionPerSecond}' : percent,
        speed: math.max(amount.abs() / 100, 0.01),
        decimals: 2,
        min: -1e6,
      ),
    if (base != null)
      (
        dial: BridgeDial.base,
        label: l10n.reactionStartsAt,
        value: base,
        suffix: percent,
        speed: 0.1,
        decimals: 2,
        min: -1e6,
      ),
    if (speed != null)
      (
        dial: BridgeDial.speed,
        label: l10n.reactionSpeed,
        value: speed,
        suffix: l10n.reactionPerSecond,
        speed: 0.1,
        decimals: 1,
        min: 0,
      ),
    if (steps != null)
      (
        dial: BridgeDial.steps,
        label: l10n.reactionSteps,
        value: steps,
        suffix: null,
        speed: 0.1,
        decimals: 0,
        min: 2,
      ),
  ];
}

class ReactionNumber extends StatelessWidget {
  final ReactionDial dial;
  final String keyPrefix;
  final ValueChanged<double> onChanged;

  const ReactionNumber(this.dial,
      {super.key, required this.keyPrefix, required this.onChanged});

  @override
  Widget build(BuildContext context) => DragValueField(
        key: ValueKey<String>('$keyPrefix-${dial.dial.name}'),
        value: dial.value,
        min: dial.min,
        max: 1e6,
        speed: dial.speed,
        decimals: dial.decimals,
        suffix: dial.suffix,
        onChanged: (v) => onChanged(v.toDouble()),
      );
}

class ReactionColours extends StatefulWidget {
  final List<BridgeListedColour> colours;
  final bool one;
  final String keyPrefix;
  final ValueChanged<List<BridgeListedColour>> onChanged;

  const ReactionColours(
      {super.key,
      required this.colours,
      required this.one,
      required this.keyPrefix,
      required this.onChanged});

  @override
  State<ReactionColours> createState() => _ReactionColoursState();
}

class _ReactionColoursState extends State<ReactionColours> {
  (int, PickedColour)? _staged;

  void _put(int at, PickedColour to) {
    setState(() => _staged = null);
    widget.onChanged([...widget.colours]
      ..[at] = BridgeListedColour(r: to.r, g: to.g, b: to.b));
  }

  void _move(int from, int to) => widget.onChanged(
      [...widget.colours]..insert(to, widget.colours[from])..removeAt(from < to ? from : from + 1));

  void _menu(int at, Offset where) => showMenuAt<void>(
        context: context,
        position: where,
        width: 150,
        rows: (close) => [
          MenuRow(
            key: ValueKey<String>('${widget.keyPrefix}-colour-remove'),
            enabled: widget.colours.length > 1,
            onPressed: () {
              close(null);
              widget.onChanged([...widget.colours]..removeAt(at));
            },
            child: MenuLabel(l10n.reactionColourRemove,
                enabled: widget.colours.length > 1),
          ),
        ],
      );

  Widget _chip(int at) {
    final c = widget.colours[at];
    final now = switch (_staged) {
      (final i, final to) when i == at => to,
      _ => PickedColour(c.r, c.g, c.b),
    };
    final chip = ColourSwatchButton(
      key: ValueKey<String>('${widget.keyPrefix}-colour-$at'),
      colour: now.clipped,
      initial: now,
      scale: ColourScale.unit,
      linear: true,
      rowMenu: true,
      onPreview: (to) => setState(() => _staged = (at, to)),
      onPicked: (to) => _put(at, to),
    );
    if (widget.one) return chip;
    return DragTarget<int>(
      onWillAcceptWithDetails: (d) => d.data != at,
      onAcceptWithDetails: (d) =>
          _move(d.data, d.data < at ? at + 1 : at),
      builder: (context, over, _) => Opacity(
        opacity: over.isEmpty ? 1 : 0.5,
        child: GestureDetector(
          onSecondaryTapUp: (d) => _menu(at, d.globalPosition),
          child: Draggable<int>(
            data: at,
            maxSimultaneousDrags: 1,
            feedback: IgnorePointer(child: chip),
            child: chip,
          ),
        ),
      ),
    );
  }

  void _add() {
    final listed = widget.colours;
    widget.onChanged([...listed, listed.last]);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final shown = widget.one ? 1 : widget.colours.length;
    return Wrap(
      spacing: 4,
      runSpacing: 4,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        for (var i = 0; i < shown; i++) _chip(i),
        if (!widget.one && widget.colours.length < _mostColours)
          LumitTooltip(
            message: l10n.reactionColourAdd,
            child: HouseButton(
              key: ValueKey<String>('${widget.keyPrefix}-colour-add'),
              small: true,
              frameless: true,
              padding: const EdgeInsets.all(1),
              onPressed: _add,
              child: glyph.LumitIcon(LumitIcons.addEffect,
                  size: 14, colour: t.textSecondary),
            ),
          ),
      ],
    );
  }
}
