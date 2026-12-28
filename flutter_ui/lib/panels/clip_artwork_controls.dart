import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/layer/clip_transform.dart';
import '../l10n/strings.dart';
import '../widgets/controls.dart';
import 'fx_section.dart';
import '../state/copies.dart' show clipHasAuthoredLayer, clipNeedsCoverage;
import 'keyframe_controls_frb.dart' show RowPlayhead;
import 'layer_fold_frb.dart' show ClipSourceField, PlacementTransform;
import 'clip_artwork_binding.dart';
import 'effect_controls_panel_frb.dart' show TransformCard;
import 'properties_panel_frb.dart' show LayerPropertySections;
import 'source_rows_frb.dart';

class ClipArtworkControls extends StatefulWidget {
  final CompositionReference comp;
  final BridgeLayerEntry row;
  final BridgeClip clip;
  final VoidCallback onChanged;
  final String? effectFilter;

  const ClipArtworkControls({
    super.key,
    required this.comp,
    required this.row,
    required this.clip,
    required this.onChanged,
    this.effectFilter,
  });

  @override
  State<ClipArtworkControls> createState() => _ClipArtworkControlsState();
}

class _ClipArtworkControlsState extends State<ClipArtworkControls> {
  ClipArtworkBinding? _held;
  bool _queued = false;
  LumitUiState? _ui;
  bool _solidOpen = true;
  bool _transformOpen = true;

  @override
  void initState() {
    super.initState();
    _schedule();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final ui = context.watch<LumitUiState>();
    if (_ui == ui) return;
    _ui?.model.removeListener(_schedule);
    _ui = ui;
    ui.model.addListener(_schedule);
  }

  @override
  void dispose() {
    _ui?.model.removeListener(_schedule);
    super.dispose();
  }

  @override
  void didUpdateWidget(ClipArtworkControls oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.row != widget.row || oldWidget.clip != widget.clip) {
      _schedule();
    }
    if (oldWidget.comp != widget.comp || oldWidget.clip.id != widget.clip.id) {
      _held = null;
      _solidOpen = true;
      _transformOpen = true;
      _schedule();
    }
  }

  void _schedule() {
    if (_queued) return;
    _queued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _queued = false;
      if (!mounted) return;
      if (!clipHasAuthoredLayer(widget.clip)) return;
      ClipArtworkBinding? next;
      try {
        next = _read();
      } catch (_) {}
      if (next == _held) return;
      if (next != null || _held != null) {
        setState(() => _held = next);
      }
    });
  }

  ClipArtworkBinding? _read() {
    final ui = context.read<LumitUiState>();
    final comp = widget.comp;
    final row = widget.row;
    final clip = widget.clip;
    final target = (layer: row.layer, clip: clip.id);
    if (ui.selectedComp != comp) return null;
    final placement = ui.artworkTargets.read(comp, ui.model, target);
    if (placement == null) return null;
    if (_held?.placement == placement) return _held;
    return ClipArtworkBinding.read(ui, placement);
  }

  @override
  Widget build(BuildContext context) {
    final artwork = _held;
    void changed() {
      widget.onChanged();
      _schedule();
    }

    if (widget.clip.placementTransform case final content? when !clipHasAuthoredLayer(widget.clip)) {
      final ui = context.read<LumitUiState>();
      return IgnorePointer(
        ignoring: widget.row.info.switches.locked,
        child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          TransformCard(
            placement: widget.clip,
            filter: widget.effectFilter ?? '',
            layer: widget.row.layer,
            comp: widget.comp,
            transform: content.transform,
            threeD: false,
            axisModes: content.modes,
            kind: widget.clip.pictureKind,
            twoNode: false,
            light: null,
            acceptsLights: false,
            material: null,
            corrected: false,
            playheadFrame: ui.playheadFrame.value,
            onSeek: ui.scrubTo,
            onChanged: changed,
            open: _transformOpen,
            onToggle: () => setState(() => _transformOpen = !_transformOpen),
          ),
          if (content.masks.isNotEmpty || content.paint.isNotEmpty || content.puppet != null)
            LayerPropertySections(entry: widget.row, comp: widget.comp, toolsFor: widget.clip,
                onChanged: changed, effectFilter: widget.effectFilter),
          if (widget.clip.solid case final definition?)
            SolidSourceSection(
              solid: SolidReference(internalproject: widget.comp.internalproject,
                  internalid: widget.clip.source),
              definition: definition,
              scope: 'c:${widget.clip.id}/source', onChanged: changed,
              open: _solidOpen, onToggle: () => setState(() => _solidOpen = !_solidOpen)),
        ]),
      );
    }
    if (artwork == null && clipNeedsCoverage(widget.clip)) {
      return clipSourceControl(context, widget.comp, widget.row.layer, widget.clip,
        ClipSourceField.coverage, changed, locked: widget.row.info.switches.locked);
    }
    if (artwork == null) return const SizedBox.shrink();
    return IgnorePointer(
      ignoring: widget.row.info.switches.locked || artwork.info.switches.locked,
      child: RowPlayhead(
          frame: artwork.playhead,
          child: LayerPropertySections(entry: artwork.placement.entry, comp: artwork.source,
              artwork: artwork, onChanged: changed, effectFilter: widget.effectFilter)),
    );
  }
}

Widget clipSizingRow(BuildContext context, LayerReference layer, BridgeClip clip, VoidCallback changed) {
  final theme = ThemeScope.of(context).theme;
  final sizing = clip.placementTransform!.sizing;
  return fxTwoColumnRow(
    context: context,
    name: Text(theme.propertyCase(l10n.clipPictureSizing), style: theme.body, overflow: TextOverflow.ellipsis),
    control: SizedBox(
      width: 118,
      child: BareDropdown<BridgePictureSizing>(
        value: sizing,
        options: BridgePictureSizing.values,
        label: (value) => switch (value) {
          BridgePictureSizing.fit => l10n.clipSizeFit,
          BridgePictureSizing.fill => l10n.clipSizeFill,
          BridgePictureSizing.original => l10n.clipSizeOriginal,
          BridgePictureSizing.stretch => l10n.clipSizeStretch,
        },
        onChanged: (value) {
          if (value == sizing) return;
          layer.setClipSizing(clip: clip.id, sizing: value);
          changed();
        },
      ),
    ),
  );
}
