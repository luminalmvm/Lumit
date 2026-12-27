import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions/retimed.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'drive_chain.dart';
import 'effect_param_row_frb.dart' show cachedListParameters, effectLabelOf;
import 'reaction_window.dart';
import 'timeline_extras_frb.dart' show showMenuAt;

const String retimeSpeed = 'speed';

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
        if (effect == retimeSubject() && now == null) {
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

class ReactionsButton extends StatelessWidget {
  final LayerReference layer;
  const ReactionsButton(this.layer, {super.key});

  static String _row(BridgeLayerInfo info, BridgeReacting r) {
    if (r.effect == retimeSubject()) return l10n.retime;
    final fx = info.effects.where((fx) => fx.id == r.effect).firstOrNull;
    if (fx == null) return l10n.reactionMenu;
    final names = {
      for (final p in [...cachedListParameters(fx.name), ...fx.derivedParams])
        p.id: engineLabel(p.label),
    };
    final rows = r.params.map((id) => names[id] ?? id).join(', ');
    if (r.room) return rows;
    return '${fx.customName ?? effectLabelOf(fx.name)} · $rows';
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) {
        final info = ui.model.byId(layer.internallayerId)?.info;
        if (info == null || info.reactions.isEmpty) {
          return const SizedBox.shrink();
        }
        final t = ThemeScope.of(context).theme;
        return LumitTooltip(
          message: l10n.reactionList,
          child: Builder(
            builder: (button) => HouseButton(
              key: const ValueKey('fx-reactions'),
              small: true,
              frameless: true,
              padding: const EdgeInsets.all(1),
              onPressed: () {
                final box = button.findRenderObject();
                if (box is! RenderBox) return;
                showMenuAt<void>(
                  context: context,
                  position: box.localToGlobal(Offset(0, box.size.height + 4)),
                  width: 260,
                  rows: (close) => [
                    for (final r in info.reactions)
                      MenuRow(
                        key: ValueKey<String>(
                            'fx-reactions-${r.effect}-${r.params.first}'),
                        onPressed: () {
                          close(null);
                          showReactionWindow(context,
                              layer: layer,
                              effect: r.effect,
                              param: r.params.first);
                        },
                        child: Row(children: [
                          Expanded(child: MenuLabel(_row(info, r))),
                          const SizedBox(width: 8),
                          Text(reactionName(r.reaction),
                              style: t.small.copyWith(color: t.textMuted)),
                        ]),
                      ),
                  ],
                );
              },
              child: glyph.LumitIcon(LumitIcons.audio,
                  size: 16, colour: t.accent),
            ),
          ),
        );
      },
    );
  }
}
