// The two keyframe dialogues the Animation menu opens, on the shared dialogue
// pattern: how a key is approached and left, and how far its handles reach.
//
// In plain terms: a keyframe has two sides. The one the animation arrives on
// and the one it leaves by, and each is either a *hold* (nothing moves until
// the next key), a straight line, a curve the user aims, or a curve the engine
// aims for them. **Interpolation** picks which of those four each side is;
// **Speed** sets the two numbers each curved side carries, how fast the curve
// runs through the key and how far its handle reaches, as exact figures
// rather than by dragging the handle (`panels/key_ease_fields.dart`).
//
// Neither dialogue writes anything. Each collects an answer and hands it back;
// the menu applies it, so the rule about *which* keys are affected lives in one
// place rather than in two dialogues that would drift.

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

import '../l10n/strings.dart';
import '../panels/easing_editor.dart' show dynamicShapeName;
import '../panels/graph_maths.dart' show KeyEase;
import '../panels/key_ease_fields.dart';
import '../panels/timeline_key_lane_frb.dart'
    show dynamicEaseMenuRows, menuPicker;
import '../widgets/controls.dart';
import 'dialog_frame.dart';

enum KeyframeInterp {
  linear,
  bezier,
  hold,
  auto,
  bounceIn(BridgeDynamicKind.bounce, BridgeEaseDirection.in_),
  bounceOut(BridgeDynamicKind.bounce, BridgeEaseDirection.out),
  bounceInOut(BridgeDynamicKind.bounce, BridgeEaseDirection.inOut),
  elasticIn(BridgeDynamicKind.elastic, BridgeEaseDirection.in_),
  elasticOut(BridgeDynamicKind.elastic, BridgeEaseDirection.out),
  elasticInOut(BridgeDynamicKind.elastic, BridgeEaseDirection.inOut),
  backIn(BridgeDynamicKind.back, BridgeEaseDirection.in_),
  backOut(BridgeDynamicKind.back, BridgeEaseDirection.out),
  backInOut(BridgeDynamicKind.back, BridgeEaseDirection.inOut);

  final BridgeDynamicKind? kind;
  final BridgeEaseDirection? direction;

  const KeyframeInterp([this.kind, this.direction]);
}

String keyframeInterpLabel(KeyframeInterp interp) => switch (interp) {
      KeyframeInterp(:final kind?, :final direction?) =>
        dynamicShapeName(kind, direction),
      KeyframeInterp.bezier => l10n.keyInterpBezier,
      KeyframeInterp.hold => l10n.keyInterpHold,
      KeyframeInterp.auto => l10n.keyInterpAuto,
      _ => l10n.keyInterpLinear,
    };

/// Ask what the keys under the playhead should be approached and left by.
/// Completes with null when dismissed.
Future<({KeyframeInterp inSide, KeyframeInterp outSide})?>
    showKeyframeInterpolationFrb({
  required BuildContext context,
  required KeyframeInterp inSide,
  required KeyframeInterp outSide,
}) =>
        showLumitModal<({KeyframeInterp inSide, KeyframeInterp outSide})>(
          context: context,
          builder: (close) => _InterpBody(
            inSide: inSide,
            outSide: outSide,
            onConfirm: close,
            onCancel: () => close(null),
          ),
        );

class _InterpBody extends StatefulWidget {
  final KeyframeInterp inSide;
  final KeyframeInterp outSide;
  final ValueChanged<({KeyframeInterp inSide, KeyframeInterp outSide})>
      onConfirm;
  final VoidCallback onCancel;

  const _InterpBody({
    required this.inSide,
    required this.outSide,
    required this.onConfirm,
    required this.onCancel,
  });

  @override
  State<_InterpBody> createState() => _InterpBodyState();
}

class _InterpBodyState extends State<_InterpBody> {
  late KeyframeInterp _in = widget.inSide;
  late KeyframeInterp _out = widget.outSide;

  void _confirm() => widget.onConfirm((inSide: _in, outSide: _out));

  @override
  Widget build(BuildContext context) => _dialogue(
        context,
        title: l10n.menuKeyframeInterpolation,
        onConfirm: _confirm,
        onCancel: widget.onCancel,
        rows: [
          _labelled(
            context,
            l10n.keyInterpIn,
            BareDropdown<KeyframeInterp>(
              key: const ValueKey('key-interp-in'),
              value: _in,
              options: [
                for (final v in KeyframeInterp.values)
                  if (v.kind == null) v,
              ],
              label: keyframeInterpLabel,
              onChanged: (v) => setState(() => _in = v),
            ),
          ),
          _labelled(
            context,
            l10n.keyInterpOut,
            menuPicker<KeyframeInterp>(
              key: const ValueKey('key-interp-out'),
              label: keyframeInterpLabel(_out),
              onPicked: (v) => setState(() => _out = v),
              rows: (close) => [
                for (final v in KeyframeInterp.values)
                  if (v.kind == null)
                    MenuRow(
                      key: ValueKey<String>('key-interp-out-${v.name}'),
                      selected: v == _out,
                      onPressed: () => close(v),
                      child: Text(keyframeInterpLabel(v)),
                    ),
                ...dynamicEaseMenuRows(
                  keyPrefix: 'key-interp-out',
                  current: (_out.kind, _out.direction),
                  close: () => close(null),
                  onPick: (side) => close(KeyframeInterp.values.firstWhere(
                      (v) => v.kind == side.kind && v.direction == side.direction)),
                ),
              ],
            ),
          ),
        ],
      );
}

/// Ask for a key's speed and influence on each side it has. Opens on [ease],
/// whose sides with no numbers are not offered - an end key, or the one dot
/// the speed graph's menu was opened on. [unit] is what the speed is per
/// second of.
///
/// Completes with the numbers that were changed, and only those, or null when
/// dismissed. Nothing changed comes back as an empty [KeyEase].
Future<KeyEase?> showKeyframeSpeedFrb({
  required BuildContext context,
  required KeyEase ease,
  required String? unit,
}) =>
    showLumitModal<KeyEase>(
      context: context,
      builder: (close) => _SpeedBody(
        ease: ease,
        unit: unit,
        onConfirm: close,
        onCancel: () => close(null),
      ),
    );

class _SpeedBody extends StatefulWidget {
  final KeyEase ease;
  final String? unit;
  final ValueChanged<KeyEase> onConfirm;
  final VoidCallback onCancel;

  const _SpeedBody({
    required this.ease,
    required this.unit,
    required this.onConfirm,
    required this.onCancel,
  });

  @override
  State<_SpeedBody> createState() => _SpeedBodyState();
}

class _SpeedBodyState extends State<_SpeedBody> {
  /// What has been typed so far, each edit laid over the last, so Apply hands
  /// back one answer however many wells were visited.
  KeyEase _edit = const KeyEase();

  @override
  Widget build(BuildContext context) => _dialogue(
        context,
        title: l10n.menuKeyframeSpeed,
        onConfirm: () => widget.onConfirm(_edit),
        onCancel: widget.onCancel,
        rows: [
          KeyEaseFields(
            ease: widget.ease,
            unit: widget.unit,
            keyPrefix: 'key',
            onChanged: (edit) => _edit = _edit.merge(edit),
          ),
        ],
      );
}

/// The shape both of these wear: the shared frame, label-left rows, and the
/// footer with its filled action last. Enter applies wherever the focus sits.
Widget _dialogue(
  BuildContext context, {
  required String title,
  required List<Widget> rows,
  required VoidCallback onConfirm,
  required VoidCallback onCancel,
}) {
  final t = ThemeScope.of(context).theme;
  return Focus(
    autofocus: true,
    onKeyEvent: (_, event) {
      if (event is! KeyDownEvent) return KeyEventResult.ignored;
      if (event.logicalKey != LogicalKeyboardKey.enter &&
          event.logicalKey != LogicalKeyboardKey.numpadEnter) {
        return KeyEventResult.ignored;
      }
      onConfirm();
      return KeyEventResult.handled;
    },
    child: DialogFrame(
      width: 320,
      children: [
        dialogTitleBar(t,
            title: title.replaceAll('…', ''),
            onClose: onCancel,
            keyPrefix: 'keyframe'),
        Padding(
          padding: const EdgeInsets.all(dialogPadding),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: rows,
          ),
        ),
        dialogFooter(
          t,
          keyPrefix: 'keyframe',
          actions: [
            dialogPlainAction(t,
                key: const ValueKey('keyframe-cancel'),
                label: l10n.cancel,
                onPressed: onCancel),
            dialogFilledAction(t,
                key: const ValueKey('keyframe-confirm'),
                label: l10n.apply,
                onPressed: onConfirm),
          ],
        ),
      ],
    ),
  );
}

Widget _labelled(BuildContext context, String label, Widget child) =>
    dialogRow(ThemeScope.of(context).theme, label, child, labelColumn: 64);
