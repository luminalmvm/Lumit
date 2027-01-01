import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'easing_curve.dart';
import 'easing_editor.dart' show showEasingPopup;
import 'easing_painters.dart' show EasingTilePainter;
import 'graph_maths.dart' show keysOf;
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
      'shape' => LumitIcons.reactionShape,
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
  bool live,
});

List<ReactionDial> reactionDials(
    {required String? reaction,
    required bool retime,
    required double? amount,
    required double? base,
    required double? speed,
    required double? steps,
    required BridgeHitShape? shape}) {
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
        live: !retime,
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
        live: !retime,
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
        live: !retime,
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
        live: !retime,
      ),
    if (shape != null)
      for (final (dial, label, value) in [
        (BridgeDial.attack, l10n.reactionAttack, shape.attack),
        (BridgeDial.release, l10n.reactionRelease, shape.release),
      ])
        (
          dial: dial,
          label: label,
          value: value,
          suffix: ' s',
          speed: 0.01,
          decimals: 2,
          min: 0,
          live: !retime,
        ),
  ];
}

typedef BendReaction = void Function(BridgeHitSide side, BridgeScalar curve);

class ReactionDialControl extends StatelessWidget {
  final ReactionDial dial;
  final BridgeHitShape? shape;
  final String keyPrefix;
  final ValueChanged<double> onChanged;
  final BendReaction onBend;

  const ReactionDialControl(this.dial,
      {super.key,
      required this.shape,
      required this.keyPrefix,
      required this.onChanged,
      required this.onBend});

  @override
  Widget build(BuildContext context) {
    final number =
        ReactionNumber(dial, keyPrefix: keyPrefix, onChanged: onChanged);
    final (side, held) = switch (dial.dial) {
      BridgeDial.attack => (BridgeHitSide.attack, shape?.attackCurve),
      BridgeDial.release => (BridgeHitSide.release, shape?.releaseCurve),
      _ => (BridgeHitSide.attack, null),
    };
    if (held == null) return number;
    return Row(mainAxisSize: MainAxisSize.min, children: [
      Flexible(child: number),
      const SizedBox(width: 6),
      _HitCurve(
          key: ValueKey<String>('$keyPrefix-curve-${side.name}'),
          label: dial.label,
          curve: held,
          falls: side == BridgeHitSide.release,
          onChanged: (to) => onBend(side, to)),
    ]);
  }
}

class _HitCurve extends StatelessWidget {
  final String label;
  final BridgeScalar curve;
  final bool falls;
  final ValueChanged<BridgeScalar> onChanged;

  const _HitCurve(
      {super.key,
      required this.label,
      required this.curve,
      required this.falls,
      required this.onChanged});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final keys = [...keysOf(curve)];
    final shown = easingCurveOfSpan(keys, 0);
    void open() {
      final box = context.findRenderObject() as RenderBox;
      showEasingPopup(
        context: context,
        position: box.localToGlobal(Offset(0, box.size.height)),
        initial: shown,
        onApply: (to, sides) {
          if (!context.mounted) return;
          easeSpan(keys, 0, to, sides);
          onChanged(BridgeScalar.keyframed(List.of(keys)));
        },
      );
    }

    return LumitTooltip(
      message: l10n.reactionCurve,
      child: Semantics(
        button: true,
        label: '$label, ${l10n.reactionCurve}',
        excludeSemantics: true,
        onTap: open,
        child: MouseRegion(
          cursor: SystemMouseCursors.click,
          child: ControlTap(
            onTap: open,
            child: Transform.flip(
              flipY: falls,
              child: CustomPaint(
                size: const Size(36, 18),
                painter: shown == null
                    ? null
                    : EasingTilePainter(curve: shown, theme: t, current: true),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

Widget reactionHeld(bool held, Widget child) => ExcludeFocus(
      excluding: held,
      child: IgnorePointer(
        ignoring: held,
        child: Opacity(opacity: held ? 0.4 : 1, child: child),
      ),
    );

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
        stageLive: dial.live,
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
  final _pickers = List.generate(
      _mostColours, (_) => GlobalKey<ColourPickerTapState>());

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
          for (final (id, label, to) in [
            ('earlier', l10n.reactionColourEarlier, at - 1),
            ('later', l10n.reactionColourLater, at + 1),
          ])
            MenuRow(
              key: ValueKey<String>('${widget.keyPrefix}-colour-$id'),
              enabled: to >= 0 && to < widget.colours.length,
              onPressed: () {
                close(null);
                _move(at, to > at ? to + 1 : to);
              },
              child: MenuLabel(label,
                  enabled: to >= 0 && to < widget.colours.length),
            ),
          const MenuDivider(),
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

  KeyEventResult _onKey(BuildContext chip, int at, KeyEvent event) {
    final key = event.logicalKey;
    final asks = key == LogicalKeyboardKey.contextMenu ||
        key == LogicalKeyboardKey.f10 &&
            HardwareKeyboard.instance.isShiftPressed;
    final box = chip.findRenderObject();
    if (event is! KeyDownEvent || !asks || box is! RenderBox) {
      return KeyEventResult.ignored;
    }
    _menu(at, box.localToGlobal(Offset(0, box.size.height)));
    return KeyEventResult.handled;
  }

  Widget _chip(int at) {
    final c = widget.colours[at];
    final now = switch (_staged) {
      (final i, final to) when i == at => to,
      _ => PickedColour(c.r, c.g, c.b),
    };
    Widget swatch([GlobalKey<ColourPickerTapState>? picker]) =>
        ColourSwatchButton(
          key: ValueKey<String>('${widget.keyPrefix}-colour-$at'),
          picker: picker,
          colour: now.clipped,
          initial: now,
          scale: ColourScale.unit,
          linear: true,
          rowMenu: true,
          onPreview: (to) => setState(() => _staged = (at, to)),
          onPicked: (to) => _put(at, to),
        );
    final chip = Semantics(
      button: true,
      label: '${l10n.reactionColours}, ${at + 1}',
      value: '#${formatHex(now.onScreen.clipped)}',
      child: ControlTap(
        onTap: () => _pickers[at].currentState?.open(),
        onSecondaryTapUp:
            widget.one ? null : (d) => _menu(at, d.globalPosition),
        child: swatch(_pickers[at]),
      ),
    );
    if (widget.one) return chip;
    return DragTarget<int>(
      onWillAcceptWithDetails: (d) => d.data != at,
      onAcceptWithDetails: (d) =>
          _move(d.data, d.data < at ? at + 1 : at),
      builder: (context, over, _) => Opacity(
        opacity: over.isEmpty ? 1 : 0.5,
        child: Focus(
          canRequestFocus: false,
          skipTraversal: true,
          onKeyEvent: (_, event) => _onKey(context, at, event),
          child: Draggable<int>(
            data: at,
            maxSimultaneousDrags: 1,
            feedback: IgnorePointer(child: swatch()),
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
