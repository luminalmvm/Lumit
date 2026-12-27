import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/effect.dart';
import '../src/rust/api/layer.dart';
import '../state/ui_state.dart';
import '../widgets/controls.dart';
import 'animation_lane_controls.dart';
import 'fx_key_strip.dart';
import 'fx_section.dart';
import 'keyframe_controls_frb.dart';
import 'layer_fold_frb.dart';
import 'mixer_panel_frb.dart' show panLabel;
import 'volume_band_frb.dart'
    show clipGainTopDb, volumeBandFloorDb, volumeBandTopDb;

class AudioControls extends StatefulWidget {
  final BridgeLayerEntry entry;
  final BridgeClip? clip;
  final CompositionReference comp;
  final VoidCallback onChanged;
  final String filter;
  const AudioControls(
      {super.key,
      required this.entry,
      this.clip,
      required this.comp,
      required this.filter,
      required this.onChanged});
  @override
  State<AudioControls> createState() => _AudioControlsState();
}

class _AudioControlsState extends State<AudioControls> {
  bool open = true;
  double? gain;
  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final t = ThemeScope.of(context).theme;
    final comp = widget.comp;
    final layer = widget.entry.layer;
    final info = widget.entry.info;
    final clip = widget.clip;
    final owner = clip == null
        ? layer.internallayerId.toString()
        : clipFoldPrefix(clip.id);
    final needle = widget.filter.toLowerCase();
    bool show(String name) =>
        l10n.attrAudio.toLowerCase().contains(needle) ||
        name.toLowerCase().contains(needle);
    Widget label(String name) => Text(t.propertyCase(name),
        style: t.body, maxLines: 1, overflow: TextOverflow.ellipsis);

    Widget field(String name, LayerFoldRow row) {
      final path = foldRowPath(owner, row);
      final value = foldRowScalar(row)!;
      final pan = row is FoldPanRow;
      void write(BridgeScalar next) {
        if (writeRowScalar(layer, row, next)) widget.onChanged();
      }

      void put(List<BridgeScalar> next) => write(next.single);
      return effectAnimationRows(
          context,
          fxTwoColumnRow(
              context: context,
              keyframeControls: KeyframeControlsFrb(
                  scalars: [value],
                  onWrite: put,
                  comp: comp,
                  onSeek: ui.scrubTo,
                  rowKey: path,
                  fixedColumns: true),
              name: label(name),
              control: ValueCell(child: PlayheadKeyedField(
                  fieldKey: ValueKey(path),
                  scalar: value,
                  comp: comp,
                  min: pan ? -100 : volumeBandFloorDb,
                  max: pan
                      ? 100
                      : clip != null
                          ? clipGainTopDb
                          : volumeBandTopDb,
                  speed: pan ? 0.5 : 0.2,
                  decimals: pan ? 0 : 1,
                  reading: pan ? (v) => panLabel(v.toDouble()) : null,
                  suffix: pan ? null : ' ${l10n.unitSymbolDb}',
                  resetTo: 0,
                  onWrite: write)),
              lane: FxKeyLane(rowKey: path, scalars: [value], onWrite: put)),
          path,
          comp,
          [value],
          ui.scrubTo,
          widget.onChanged);
    }

    void commit(num db) {
      layer.setAudioGainDb(db: db.toDouble());
      setState(() => gain = null);
      widget.onChanged();
    }

    final rows = <Widget>[
      if (clip != null) ...[
        if (show(l10n.audioGain))
          field(l10n.audioGain,
              FoldVolumeRow(scalar: clip.gain, clip: clip.id, depth: 3)),
      ] else ...[
        if (info.kind != BridgeLayerKind.bus && show(l10n.audioGain))
          fxTwoColumnRow(
              context: context,
              name: label(l10n.audioGain),
              control: ValueCell(child: DragValueField(
                  value: gain ?? info.audioGainDb,
                  min: -24,
                  max: 24,
                  decimals: 1,
                  suffix: ' ${l10n.unitSymbolDb}',
                  speed: 0.2,
                  resetTo: 0,
                  onChanged: commit,
                  onChangeEnd: commit,
                  onChangeLive: (v) => setState(() => gain = v.toDouble()),
                  onDragCancel: () => setState(() => gain = null)))),
        if (show(l10n.volume))
          field(l10n.volume, FoldVolumeRow(scalar: info.volumeDb, depth: 2)),
        if (show(l10n.audioPan))
          field(l10n.audioPan, FoldPanRow(info.pan, depth: 2)),
      ]
    ];
    if (rows.isEmpty) return const SizedBox.shrink();
    return IgnorePointer(
        ignoring: info.switches.locked,
        child: FxSection(
            title: l10n.attrAudio,
            open: open || needle.isNotEmpty,
            onToggle: () => setState(() => open = !open),
            rows: rows));
  }
}
