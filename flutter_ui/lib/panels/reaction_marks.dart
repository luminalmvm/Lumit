import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions/retimed.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'drive_chain.dart';
import 'effect_param_row_frb.dart' show cachedListParameters, effectLabelOf;
import 'fx_key_strip.dart' show FxKeyStripScope;
import 'fx_section.dart';
import 'layer_fold_frb.dart' show ShapeValue, shapeValueLabel;
import 'reaction_dials.dart';
import 'reaction_window.dart';

const String retimeSpeed = 'speed';

String _shapeValueId(ShapeValue value) => value.name.replaceAllMapped(
    RegExp('[A-Z]'), (m) => '_${m[0]!.toLowerCase()}');

String shapePort(UuidValue id, ShapeValue value) =>
    'shape.$id.${_shapeValueId(value)}';

String shapeRowLabel(String port, String name) {
  final value = port.split('.').last;
  final own = ShapeValue.values.where((v) => _shapeValueId(v) == value);
  final label = own.isEmpty ? value : shapeValueLabel(own.first);
  return name.isEmpty ? label : '$name · $label';
}

String _shapeRow(List<BridgeShapeEntry> contents, String port) {
  final id = port.split('.').elementAtOrNull(1);
  for (final entry in contents) {
    final (at, name) = switch (entry.kind) {
      BridgeShapeEntryKind_Item(:final field0) => (field0.id, field0.name),
      BridgeShapeEntryKind_Modifier(:final field0) => (field0.id, field0.name),
      _ => (null, ''),
    };
    if ('$at' == id) return shapeRowLabel(port, name);
  }
  return shapeRowLabel(port, '');
}

List<BridgeReacting> reactionsOf(LumitUiState ui, LayerReference layer) =>
    switch (layer.graphClip) {
      final clip? => ui.model.placement('$clip')?.clip.reactions,
      null => ui.model.byId(layer.internallayerId)?.info.reactions,
    } ??
    const [];

bool carriesSound(LumitUiState ui, LayerReference layer) =>
    layer.graphClip != null && ui.carryTiming([layer.graphClip!]);

String reactionName(String? id) =>
    reactions.where((r) => r.$1 == id).firstOrNull?.$2 ?? l10n.reactionCustom;

Future<void> startRetimeReaction(BuildContext context, LayerReference layer,
    String reaction, BridgeHearing hearing) async {
  final app = Provider.of<LumitState>(context, listen: false);
  final ui = Provider.of<LumitUiState>(context, listen: false);
  app.postNotice(l10n.reactionWriting);
  try {
    await layer.reactRetime(
        change: BridgeRetimeChange.react(reaction: reaction, hearing: hearing),
        linked: carriesSound(ui, layer));
  } catch (_) {
    app.postNotice(l10n.reactionSilent, error: true);
    return;
  }
  app.notifyDocumentChanged();
  ui.model.refresh();
  if (!context.mounted) return;
  showReactionWindow(context,
      layer: layer, effect: retimeSubject(), param: retimeSpeed);
}

class ReactionMark extends StatelessWidget {
  final LayerReference layer;
  final UuidValue? effect;
  final List<String> params;

  const ReactionMark(
      {super.key, required this.layer, this.effect, required this.params});

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState?>(context, listen: false);
    if (ui == null || params.isEmpty) return const SizedBox.shrink();
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        BridgeReacting? now;
        for (final r in reactionsOf(ui, layer)) {
          if ((effect == null ? r.room : r.effect == effect) &&
              r.params.any(params.contains)) {
            now = r;
          }
        }
        final own = effect ?? now?.effect;
        if (own == null || effect == null && now == null) {
          return const SizedBox.shrink();
        }
        if (now == null &&
            (effect == retimeSubject() || effect == shapesSubject())) {
          return const SizedBox.shrink();
        }
        final t = ThemeScope.of(context).theme;
        final param = now?.params.firstWhere(params.contains) ?? params.first;
        void open() => showReactionWindow(context,
            layer: layer, effect: own, param: param);
        return Padding(
          padding: const EdgeInsetsDirectional.only(start: 4),
          child: LumitTooltip(
            message: '${l10n.reactionMenu} · ${reactionName(now?.reaction)}',
            child: HoverMark(
              onPressed: open,
              builder: (context, lit) => GestureDetector(
                behavior: HitTestBehavior.opaque,
                onTap: open,
                child: glyph.LumitIcon(LumitIcons.audio,
                    size: 12, colour: Color.lerp(t.accent, t.textPrimary, lit)!),
              ),
            ),
          ),
        );
      },
    );
  }
}

Future<void> _baking = Future.value();

class ReactionsBox extends StatelessWidget {
  final LayerReference layer;
  final List<BridgeEffectInstanceInfo> effects;
  final List<BridgeReacting> reactions;
  final bool open;
  final VoidCallback onToggle;

  const ReactionsBox(
      {super.key,
      required this.layer,
      required this.effects,
      required this.reactions,
      required this.open,
      required this.onToggle});

  String _rows(BridgeReacting r) {
    if (r.effect == retimeSubject()) return l10n.retime;
    if (r.effect == shapesSubject()) {
      try {
        return _shapeRow(layer.getShapeContents(), r.params.first);
      } catch (_) {
        return l10n.reactionMenu;
      }
    }
    final fx = effects.where((fx) => fx.id == r.effect).firstOrNull;
    if (fx == null) return l10n.reactionMenu;
    final names = {
      for (final p in [...cachedListParameters(fx.name), ...fx.derivedParams])
        p.id: engineLabel(p.label),
      if (r.room) ...{
        'scale_x': l10n.transformScaleX,
        'scale_y': l10n.transformScaleY,
      },
    };
    if (r.room &&
        r.params.length == 2 &&
        r.params.every((id) => id.startsWith('scale_'))) {
      return l10n.transformScale;
    }
    final rows = r.params.map((id) => names[id] ?? id).join(', ');
    if (r.room) return rows;
    return '${fx.customName ?? effectLabelOf(fx.name)} · $rows';
  }

  void _write(BuildContext context, void Function() write) {
    try {
      write();
    } catch (_) {
      sayDriveRefused(context);
      return;
    }
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    Provider.of<LumitUiState>(context, listen: false).model.refresh();
  }

  void _bake(BuildContext context, BridgeRetimeChange change) {
    final app = Provider.of<LumitState>(context, listen: false);
    final ui = Provider.of<LumitUiState>(context, listen: false);
    app.postNotice(l10n.reactionWriting);
    _baking = _baking.then((_) async {
      try {
        await layer.reactRetime(
            change: change, linked: carriesSound(ui, layer));
      } catch (_) {
        app.postNotice(l10n.driveNotBuilt, error: true);
      }
      app.notifyDocumentChanged();
      ui.model.refresh();
    });
  }

  List<Widget> _of(BuildContext context, BridgeReacting r) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final retime = r.effect == retimeSubject();
    final param = r.params.first;
    final name = '${r.effect}-$param';
    final band = r.band;
    final held = ui.model
            .byId(layer.internallayerId)
            ?.info
            .switches
            .locked ??
        false;
    final loose = levelledReactions.contains(r.reaction) || r.reaction == null;
    void open() => showReactionWindow(context,
        layer: layer, effect: r.effect, param: param);
    void shape(double decay, double threshold) {
      final to = BridgeBand(
          id: band!.id,
          from: band.from,
          to: band.to,
          floor: band.floor,
          ceiling: band.ceiling,
          threshold: threshold);
      if (retime) {
        _bake(context, BridgeRetimeChange.shape(band: to, decay: decay));
        return;
      }
      _write(
          context,
          () => layer.shapeBand(
              band: to, decay: decay, frame: ui.playheadFrame.value));
    }

    Widget row(String label, Widget control, {bool grows = false}) =>
        fxTwoColumnRow(
          context: context,
          grows: grows,
          name: Padding(
            padding: const EdgeInsetsDirectional.only(start: 10),
            child: Text(t.propertyCase(label),
                style: t.body, overflow: TextOverflow.ellipsis),
          ),
          control: reactionHeld(held, control),
        );
    return [
      SizedBox(
        height: fxRowHeight(t),
        child: Row(children: [
          Expanded(
            child: LumitTooltip(
              message: l10n.reactionEdit,
              child: HoverMark(
                onPressed: open,
                builder: (context, lit) => GestureDetector(
                  key: ValueKey<String>('fx-reaction-$name'),
                  behavior: HitTestBehavior.opaque,
                  onTap: open,
                  child: Row(children: [
                    SizedBox(
                      width: fxKeyColumnWidth,
                      child: glyph.LumitIcon(reactionGlyph(r.reaction),
                          size: 14,
                          colour: Color.lerp(t.accent, t.textPrimary, lit)!),
                    ),
                    const SizedBox(width: 4),
                    Expanded(
                      child: Text('${_rows(r)} · ${reactionName(r.reaction)}',
                          style: t.body.copyWith(color: t.textPrimary),
                          overflow: TextOverflow.ellipsis),
                    ),
                  ]),
                ),
              ),
            ),
          ),
          LumitTooltip(
            message: l10n.reactionRemove,
            child: HouseButton(
              key: ValueKey<String>('fx-reaction-remove-$name'),
              small: true,
              frameless: true,
              padding: const EdgeInsets.all(1),
              onPressed: held
                  ? null
                  : () => _write(
                      context,
                      () => retime
                          ? layer.removeRetimeReaction(
                              linked: carriesSound(ui, layer))
                          : layer.removeReaction(
                              effect: r.effect, param: param)),
              child: glyph.LumitIcon(LumitIcons.close,
                  size: 12, colour: t.textMuted),
            ),
          ),
          SizedBox(width: FxKeyStripScope.widthOf(context)),
        ]),
      ),
      for (final dial in reactionDials(
          reaction: r.reaction,
          retime: retime,
          amount: r.amount,
          base: r.base,
          speed: r.speed,
          steps: r.steps,
          shape: r.shape))
        row(
            dial.label,
            ReactionDialControl(dial,
                shape: r.shape,
                keyPrefix: 'fx-reaction-$name',
                onBend: (side, curve) => retime
                    ? _bake(context,
                        BridgeRetimeChange.bend(side: side, curve: curve))
                    : _write(
                        context,
                        () => layer.bendReaction(
                            effect: r.effect,
                            param: param,
                            side: side,
                            curve: curve)),
                onChanged: (v) {
              if (retime) {
                _bake(
                    context, BridgeRetimeChange.tune(dial: dial.dial, value: v));
                return;
              }
              _write(
                  context,
                  () => layer.tuneReaction(
                      effect: r.effect,
                      param: param,
                      dial: dial.dial,
                      value: v));
            })),
      if (r.colours.isNotEmpty)
        row(
            l10n.reactionColours,
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 3),
              child: ReactionColours(
                colours: r.colours,
                one: r.reaction == 'gate',
                keyPrefix: 'fx-reaction-$name',
                onChanged: (to) => _write(
                    context,
                    () => layer.paintReaction(
                        effect: r.effect, param: param, colours: to)),
              ),
            ),
            grows: true),
      if (band != null && loose)
        row(
            l10n.reactionSmooth,
            DragValueField(
              key: ValueKey<String>('fx-reaction-$name-decay'),
              value: r.decay,
              min: 0,
              max: 2,
              speed: 0.01,
              decimals: 2,
              suffix: ' s',
              stageLive: !retime,
              onChanged: (v) => shape(v.toDouble(), band.threshold),
            )),
      if (band != null && !levelledReactions.contains(r.reaction))
        row(
            l10n.reactionThreshold,
            DragValueField(
              key: ValueKey<String>('fx-reaction-$name-threshold'),
              value: band.threshold,
              min: 0,
              max: 100,
              speed: 0.5,
              decimals: 0,
              suffix: '%',
              stageLive: !retime,
              onChanged: (v) => shape(r.decay, v.toDouble()),
            )),
    ];
  }

  @override
  Widget build(BuildContext context) => FxSection(
        title: l10n.reactionsBox,
        open: open,
        onToggle: onToggle,
        rows: [for (final r in reactions) ..._of(context, r)],
      );
}
