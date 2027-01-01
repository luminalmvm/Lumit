import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgeNodeRef;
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
import '../state/dock.dart';
import '../widgets/controls.dart';
import 'drive_chain.dart';
import 'driver_levels.dart';
import 'effect_param_row_frb.dart' show cachedListParameters, effectLabelOf;
import 'fx_section.dart';
import 'layer_fold_frb.dart' show ShapeValue, shapeValueLabel;
import 'reaction_dials.dart';
import 'reaction_window.dart';
import 'timeline_extras_frb.dart' show showMenuAt;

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

String reactionKey(BridgeReacting r) => '${r.effect}-${r.params.first}';

typedef ReactionRow = ({String label, Widget control, bool grows});

class ReactionLine extends StatelessWidget {
  final LayerReference layer;
  final List<BridgeEffectInstanceInfo> effects;
  final List<BridgeEffectInstanceInfo> drivers;
  final BridgeReacting reaction;
  final bool open;
  final String filter;
  final VoidCallback onToggle;

  const ReactionLine(
      {super.key,
      required this.layer,
      required this.effects,
      required this.drivers,
      required this.reaction,
      required this.open,
      required this.onToggle,
      this.filter = ''});

  static String titleOf(LayerReference layer,
          List<BridgeEffectInstanceInfo> effects, BridgeReacting r) =>
      '${_rows(layer, effects, r)} · ${reactionName(r.reaction)}';

  static String _rows(LayerReference layer,
      List<BridgeEffectInstanceInfo> effects, BridgeReacting r) {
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
        'opacity': l10n.transformOpacity,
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

  static void _write(BuildContext context, void Function() write) {
    try {
      write();
    } catch (_) {
      sayDriveRefused(context);
      return;
    }
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    Provider.of<LumitUiState>(context, listen: false).model.refresh();
  }

  static void _bake(BuildContext context, LayerReference layer,
      BridgeRetimeChange change) {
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

  static List<ReactionRow> rowsOf(
      BuildContext context, LayerReference layer, BridgeReacting r,
      {bool line = false}) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final retime = r.effect == retimeSubject();
    final param = r.params.first;
    final key = 'fx-reaction-${line ? 'line-' : ''}${reactionKey(r)}';
    final band = r.band;
    final loose = levelledReactions.contains(r.reaction) || r.reaction == null;
    void change(BridgeRetimeChange baked, void Function() written) =>
        retime ? _bake(context, layer, baked) : _write(context, written);
    void shape(double decay, double threshold) {
      final to = BridgeBand(
          id: band!.id,
          from: band.from,
          to: band.to,
          floor: band.floor,
          ceiling: band.ceiling,
          threshold: threshold);
      change(
          BridgeRetimeChange.shape(band: to, decay: decay),
          () => layer.shapeBand(
              band: to, decay: decay, frame: ui.playheadFrame.value));
    }

    return [
      for (final dial in reactionDials(
          reaction: r.reaction,
          retime: retime,
          amount: r.amount,
          base: r.base,
          speed: r.speed,
          steps: r.steps,
          shape: r.shape))
        (
          label: dial.label,
          grows: false,
          control: ReactionDialControl(dial,
              shape: r.shape,
              keyPrefix: key,
              onBend: (side, curve) => change(
                  BridgeRetimeChange.bend(side: side, curve: curve),
                  () => layer.bendReaction(
                      effect: r.effect, param: param, side: side, curve: curve)),
              onChanged: (v) => change(
                  BridgeRetimeChange.tune(dial: dial.dial, value: v),
                  () => layer.tuneReaction(
                      effect: r.effect,
                      param: param,
                      dial: dial.dial,
                      value: v))),
        ),
      if (reactionSwitch(r.reaction, colour: r.colours.isNotEmpty)
          case final way?)
        (
          label: way.label,
          grows: false,
          control: HouseCheckbox(
            key: ValueKey<String>('$key-switch'),
            value: way.on,
            onChanged: (_) => change(
                BridgeRetimeChange.swap(reaction: way.other),
                () => layer.swapReaction(
                    effect: r.effect,
                    param: param,
                    reaction: way.other,
                    frame: ui.playheadFrame.value)),
          ),
        ),
      if (r.colours.isNotEmpty)
        (
          label: l10n.reactionColours,
          grows: true,
          control: Padding(
            padding: EdgeInsets.symmetric(vertical: line ? 0 : 3),
            child: ReactionColours(
              colours: r.colours,
              one: line || r.reaction == 'gate',
              keyPrefix: key,
              onChanged: (to) => _write(
                  context,
                  () => layer.paintReaction(
                      effect: r.effect, param: param, colours: to)),
            ),
          ),
        ),
      if (band != null && loose)
        (
          label: l10n.reactionSmooth,
          grows: false,
          control: DragValueField(
            key: ValueKey<String>('$key-decay'),
            value: r.decay,
            min: 0,
            max: 2,
            speed: 0.01,
            decimals: 2,
            suffix: ' s',
            stageLive: !retime,
            onChanged: (v) => shape(v.toDouble(), band.threshold),
          ),
        ),
      if (band != null && !levelledReactions.contains(r.reaction))
        (
          label: l10n.reactionThreshold,
          grows: false,
          control: DragValueField(
            key: ValueKey<String>('$key-threshold'),
            value: band.threshold,
            min: 0,
            max: 100,
            speed: 0.5,
            decimals: 0,
            suffix: '%',
            stageLive: !retime,
            onChanged: (v) => shape(r.decay, v.toDouble()),
          ),
        ),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final r = reaction;
    final key = reactionKey(r);
    final retime = r.effect == retimeSubject();
    final param = r.params.first;
    final locked = ReadOnlyRows.of(context);
    final band = r.band?.id ??
        drivers
            .where((d) =>
                d.name == 'frequency_band' && r.parts.contains(d.id))
            .firstOrNull
            ?.id;
    void edit() => showReactionWindow(context,
        layer: layer, effect: r.effect, param: param);
    void remove() {
      final settle = keepFocusNear(context);
      _write(
          context,
          () => retime
              ? layer.removeRetimeReaction(linked: carriesSound(ui, layer))
              : layer.removeReaction(effect: r.effect, param: param));
      settle();
    }

    Widget action(String id, String mark, String tip, VoidCallback run) =>
        LumitTooltip(
          message: tip,
          child: HouseButton(
            key: ValueKey<String>('fx-reaction-$id-$key'),
            frameless: true,
            small: true,
            padding: const EdgeInsets.all(1),
            onPressed: run,
            child: glyph.LumitIcon(mark, size: 14, colour: t.textMuted),
          ),
        );
    void menu(Offset at) => showMenuAt<void>(
          context: context,
          position: at,
          rows: (close) {
            Widget row(String id, String label, VoidCallback? run) => MenuRow(
                  key: ValueKey<String>('fx-reaction-menu-$id'),
                  enabled: run != null,
                  onPressed: () {
                    close(null);
                    run?.call();
                  },
                  child: MenuLabel(label, enabled: run != null),
                );
            return [
              row('edit', l10n.reactionEdit, edit),
              if (band != null && !retime)
                row(
                    'graph',
                    l10n.reactionShowNodes,
                    () => ui.showNodeIn(
                        Panel.graph, layer, BridgeNodeRef.driver(band))),
              const MenuDivider(),
              row('remove', l10n.reactionRemove, locked ? null : remove),
            ];
          },
        );
    final headline = open
        ? null
        : rowsOf(context, layer, r, line: true)
            .where((row) =>
                row.label == l10n.reactionAmount ||
                row.label == l10n.reactionColours)
            .firstOrNull;
    return FxSection(
      title: titleOf(layer, effects, r),
      headline: headline == null
          ? const SizedBox.shrink()
          : LumitTooltip(
              message: headline.label,
              child: Semantics(label: headline.label, child: headline.control),
            ),
      enabled: r.on_,
      open: open,
      onToggle: onToggle,
      onSelect: edit,
      onContextMenu: menu,
      twirlKey: ValueKey<String>('fx-twirl-reaction-$key'),
      leading: retime
          ? null
          : fxEnableSwitch(
              id: 'reaction-$key',
              on: r.on_,
              onChanged: (on) => _write(
                  context,
                  () => layer.switchReaction(
                      effect: r.effect, param: param, on_: on)),
            ),
      status: band == null || retime ? null : DriverLevelBar(driver: band),
      hoverActions: [
        action('edit', LumitIcons.settings, l10n.reactionEdit, edit),
        action('remove', LumitIcons.close, l10n.reactionRemove, remove),
      ],
      rows: [
        for (final row in rowsOf(context, layer, r))
          if (row.label.toLowerCase().contains(filter))
            fxTwoColumnRow(
              context: context,
              grows: row.grows,
              name: Text(t.propertyCase(row.label),
                  style: t.body, overflow: TextOverflow.ellipsis),
              control: row.control,
            ),
      ],
    );
  }
}
