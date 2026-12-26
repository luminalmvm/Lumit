part of 'effect_controls_panel_frb.dart';

class _TransformCrop extends StatefulWidget {
  final LayerReference layer;
  final BridgeClip? clip;
  final CompositionReference comp;
  final VoidCallback onChanged;
  final ValueChanged<int> onSeek;
  final int playhead;
  final bool filtered;

  const _TransformCrop(
      {required super.key,
      required this.layer,
      this.clip,
      required this.comp,
      required this.onChanged,
      required this.onSeek,
      required this.playhead,
      required this.filtered});

  @override
  State<_TransformCrop> createState() => _TransformCropState();
}

class _TransformCropState extends State<_TransformCrop> {
  final _editor = EffectStackEditor();
  bool _open = false;
  bool _round = false;

  @override
  void dispose() {
    _editor.clear();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final ui = context.read<LumitUiState>();
    final layer = widget.layer;
    final clip = widget.clip;
    final entry = ui.model.byId(layer.internallayerId, placement: clip != null);
    if (entry == null) return const SizedBox.shrink();
    final EffectTarget target = (layer: layer, clip: clip?.id);
    final open = _open || widget.filtered;
    final stored = (clip?.effects ?? entry.info.effects)
        .where((fx) => fx.transformCrop)
        .firstOrNull;
    final fx = stored == null
        ? target.emptyCrop
        : clip == null
            ? stored
            : clipEffectOnProgrammeClock(stored, (entry: entry, clip: clip));
    final values = {for (final p in fx.values) p.id: p.value};
    void focus() {
      if (!ui.selectedProperties.value.contains(target.cropPath)) {
        ui.focusPictureProperty(target.cropPath);
      }
    }

    void write(Map<String, BridgeEffectValue> changes) {
      focus();
      _editor.creatingCrop = stored == null;
      _editor.writeAll(layer, fx.id, changes, clip: clip?.id);
      widget.onChanged();
    }

    final parameters = cachedListParameters('crop')
        .where((p) => transformCropParams.contains(p.id))
        .toList();
    final corners = {
      for (final group in cachedListParameterGroups('crop')) ...group.params
    };
    BridgeEffectValue initial(BridgeParamInfo p) =>
        p.kind is BridgeParamKind_Bool
            ? const BridgeEffectValue.bool(true)
            : const BridgeEffectValue.float(BridgeScalar.static_(0));
    Widget row(BridgeParamInfo param) => EffectParamRowFrb(
          key: ValueKey('fx-row-${fx.id}-${param.id}'),
          effectId: fx.id,
          param: param,
          comp: widget.comp,
          value: _editor.stagedValue(fx.id, param.id) ??
              values[param.id] ??
              initial(param),
          ownerLayerId: layer.internallayerId,
          ownerLayers: ui.model.heldLayers,
          playheadFrame: widget.playhead,
          onSeek: widget.onSeek,
          onLabelTap: focus,
          enabled: !entry.info.switches.locked,
          twoColumn: true,
          controlRow: stored == null || clip != null
              ? null
              : effectControlRow(layer.internallayerId, fx.id, param),
          onWrite: (id, name, value) => write({name: value}),
          onCancelLive: _editor.clear,
          onLive: (id, name, value) {
            focus();
            _editor.creatingCrop = stored == null;
            _editor.live(widget.comp, layer, id, name, value,
                frame: ui.playheadFrame.value,
                scale: ui.viewerScale,
                clip: clip?.id);
          },
        );
    return _ParamGroupSection(
      headerKey: const ValueKey('transform-crop'),
      label: engineLabel('Crop'),
      open: open,
      onToggle: () {
        setState(() => _open = !open);
        if (_open) {
          focus();
        } else if (ui.selectedProperties.value.contains(target.cropPath)) {
          ui.focusPictureProperty(clip == null
              ? transformPath(target.path)
              : effectPath(target.path, '${clip.transformEffect ?? clip.id}'));
        }
      },
      onReset: stored == null || entry.info.switches.locked
          ? null
          : () => write({for (final p in parameters) p.id: initial(p)}),
      rows: [
        if (open) ...[
          for (final p in parameters)
            if (!corners.contains(p.id)) row(p),
          _ParamGroupSection(
              label: engineLabel('Round corners'),
              open: _round,
              onToggle: () => setState(() => _round = !_round),
              rows: [
                if (_round)
                  for (final p in parameters)
                    if (corners.contains(p.id)) row(p)
              ]),
        ],
      ],
    );
  }
}
