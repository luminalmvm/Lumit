import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../state/app_state.dart';
import '../state/comp_model.dart';
import '../state/ui_state.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'package:uuid/uuid.dart';
import 'timeline_extras_frb.dart' show iconForKind;

/// Write [duck] on [layer], or take it off. A duck that would bring the sound
/// back round to itself is refused, and said so.
bool writeDuck(LumitState app, LayerReference layer, BridgeDuck? duck) {
  try {
    layer.setDuck(duck: duck);
    return true;
  } catch (_) {
    app.postNotice(l10n.audioRouteRefused);
    return false;
  }
}

/// A source's name, with the bus glyph in front of a bus. A layer keeps the
/// glyph's room, so every name starts in one column.
Widget duckSourceLabel(LumitTheme t, BridgeLayerEntry source,
        {required bool ticked}) =>
    Row(children: [
      MenuTick(ticked),
      SizedBox(
        width: iconSize,
        child: source.info.kind == BridgeLayerKind.bus
            ? lumitIcon(iconForKind(BridgeLayerKind.bus),
                size: iconSize, color: t.textMuted)
            : null,
      ),
      const SizedBox(width: 4),
      Expanded(
        child: Text(source.info.name,
            maxLines: 1, overflow: TextOverflow.ellipsis),
      ),
    ]);

class LowerBehindFlyout extends StatelessWidget {
  final BridgeLayerEntry entry;
  final VoidCallback dismiss;
  final ValueChanged<UuidValue?> onPick;

  const LowerBehindFlyout({
    super.key,
    required this.entry,
    required this.dismiss,
    required this.onPick,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final model = context.read<LumitUiState>().model;
    return ListenableBuilder(
        listenable: model,
        builder: (context, _) {
          final sources = [
            for (final layer in model.heldLayers)
              if (layer.layer != entry.layer && model.media.hasAudio(layer))
                layer,
          ];
          final current = entry.info.duck?.behind;
          return FloatSurface(
            width: 200,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 380),
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    if (sources.isEmpty)
                      Padding(
                        padding: const EdgeInsets.all(8),
                        child: Text(l10n.audioDuckNoSources, style: t.small),
                      ),
                    for (final source in sources)
                      MenuRow(
                        key: ValueKey<String>(
                            'audio-menu-duck-${source.layer.internallayerId}'),
                        onPressed: () {
                        dismiss();
                        onPick(source.layer.internallayerId);
                      },
                        child: duckSourceLabel(t, source,
                            ticked: current == source.layer.internallayerId),
                      ),
                    if (current != null) ...[
                      const MenuDivider(),
                      MenuRow(
                        key: const ValueKey('audio-menu-duck-remove'),
                        onPressed: () {
                          dismiss();
                          onPick(null);
                        },
                        child: MenuLabel(l10n.duckRemove),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          );
        });
  }
}

Future<void> showLowerBehind({
  required BuildContext anchor,
  required BridgeLayerEntry entry,
  required List<BridgeLayerEntry> sources,
  required VoidCallback onChanged,
}) {
  final box = anchor.findRenderObject() as RenderBox?;
  final at = box == null
      ? Offset.zero
      : box.localToGlobal(box.size.bottomLeft(Offset.zero));
  return showLumitPopup<void>(
    context: anchor,
    position: at,
    builder: (close) => _LowerBehindPopover(
      entry: entry,
      sources: sources,
      close: () => close(null),
      onChanged: onChanged,
    ),
  );
}

class _LowerBehindPopover extends StatefulWidget {
  final BridgeLayerEntry entry;
  final List<BridgeLayerEntry> sources;
  final VoidCallback close;
  final VoidCallback onChanged;

  const _LowerBehindPopover({
    required this.entry,
    required this.sources,
    required this.close,
    required this.onChanged,
  });

  @override
  State<_LowerBehindPopover> createState() => _LowerBehindPopoverState();
}

class _LowerBehindPopoverState extends State<_LowerBehindPopover> {
  /// The duck as written, held here since the panel behind does not rebuild
  /// this popover.
  late BridgeDuck? _duck = widget.entry.info.duck;

  final Map<String, double> _staged = {};

  late final CompModel _model =
      Provider.of<LumitUiState>(context, listen: false).model;

  @override
  void initState() {
    super.initState();
    _model.addListener(_follow);
  }

  @override
  void dispose() {
    _model.removeListener(_follow);
    super.dispose();
  }

  void _follow() {
    final id = widget.entry.layer.internallayerId;
    for (final e in _model.heldLayers) {
      if (e.layer.internallayerId == id && e.info.duck != _duck) {
        setState(() => _duck = e.info.duck);
      }
    }
  }

  void _write(BridgeDuck? next) {
    final app = Provider.of<LumitState>(context, listen: false);
    if (writeDuck(app, widget.entry.layer, next)) {
      if (mounted) setState(() => _duck = next);
      widget.onChanged();
    }
  }

  BridgeDuck _with(BridgeDuck d, String row, double v) => BridgeDuck(
        behind: d.behind,
        depthDb: row == 'amount' ? v : d.depthDb,
        thresholdDb: row == 'threshold' ? v : d.thresholdDb,
        attackMs: row == 'attack' ? v : d.attackMs,
        holdMs: d.holdMs,
        releaseMs: row == 'release' ? v : d.releaseMs,
      );

  Widget _row(
      LumitTheme t, BridgeDuck d, String row, String label, double value,
      {required double min,
      required double max,
      required String suffix,
      required int decimals}) {
    void commit(num v) {
      _staged.remove(row);
      _write(_with(d, row, v.toDouble()));
    }

    return Padding(
      padding: const EdgeInsets.only(top: 6),
      child: Row(children: [
        Expanded(
            child: Text(label, style: t.body.copyWith(color: t.textMuted))),
        SizedBox(
          width: 76,
          child: DragValueField(
            key: ValueKey<String>('audio-duck-$row'),
            value: _staged[row] ?? value,
            min: min,
            max: max,
            decimals: decimals,
            suffix: suffix,
            speed: decimals == 0 ? 1 : 0.2,
            onChanged: commit,
            onChangeLive: (v) => setState(() => _staged[row] = v.toDouble()),
            onChangeEnd: commit,
            onDragCancel: () => setState(() => _staged.remove(row)),
          ),
        ),
      ]),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final d = _duck;
    return FloatSurface(
      width: 220,
      child: Padding(
        padding: const EdgeInsets.only(bottom: 8),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ConstrainedBox(
              constraints: const BoxConstraints(maxHeight: 200),
              child: SingleChildScrollView(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    if (widget.sources.isEmpty)
                      Padding(
                        padding: const EdgeInsets.all(8),
                        child: Text(l10n.audioDuckNoSources, style: t.small),
                      ),
                    for (final source in widget.sources)
                      MenuRow(
                        key: ValueKey<String>(
                            'audio-duck-source-${source.layer.internallayerId}'),
                        onPressed: () {
                          final id = source.layer.internallayerId;
                          if (d?.behind == id) return;
                          _write(duckFrom(d, id));
                        },
                        child: duckSourceLabel(t, source,
                            ticked: d?.behind == source.layer.internallayerId),
                      ),
                  ],
                ),
              ),
            ),
            if (d != null)
              Padding(
                padding: const EdgeInsets.fromLTRB(10, 2, 10, 0),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    const MenuDivider(),
                    _row(t, d, 'amount', l10n.duckAmount, d.depthDb,
                        min: -60, max: 0, suffix: ' dB', decimals: 1),
                    _row(t, d, 'threshold', l10n.duckThreshold, d.thresholdDb,
                        min: -60, max: 0, suffix: ' dB', decimals: 1),
                    _row(t, d, 'attack', l10n.duckAttack, d.attackMs,
                        min: 1, max: 500, suffix: ' ms', decimals: 0),
                    _row(t, d, 'release', l10n.duckRelease, d.releaseMs,
                        min: 10, max: 5000, suffix: ' ms', decimals: 0),
                    const SizedBox(height: 8),
                    Align(
                      alignment: Alignment.centerRight,
                      child: HouseButton(
                        key: const ValueKey<String>('audio-duck-remove'),
                        small: true,
                        onPressed: () {
                          _write(null);
                          widget.close();
                        },
                        child: Text(l10n.duckRemove),
                      ),
                    ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

BridgeDuck duckFrom(BridgeDuck? was, UuidValue behind) => was == null
    ? duckBehind(behind: behind)
    : BridgeDuck(
        behind: behind,
        depthDb: was.depthDb,
        thresholdDb: was.thresholdDb,
        attackMs: was.attackMs,
        holdMs: was.holdMs,
        releaseMs: was.releaseMs,
      );
