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

class ClipPropertyList extends StatelessWidget {
  const ClipPropertyList({
    super.key,
    this.before = const [],
    this.properties,
    this.after = const [],
  });

  final List<Widget> before;
  final ClipArtworkControls? properties;
  final List<Widget> after;

  @override
  Widget build(BuildContext context) => CustomScrollView(
        slivers: [
          SliverPadding(
            padding: const EdgeInsets.symmetric(vertical: 4),
            sliver: SliverMainAxisGroup(slivers: [
              if (before.isNotEmpty) SliverList.list(children: before),
              if (properties != null) properties!,
              if (after.isNotEmpty) SliverList.list(children: after),
            ]),
          ),
        ],
      );
}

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
  bool _queued = false;
  bool _solidOpen = true;
  bool _transformOpen = true;

  @override
  void didUpdateWidget(ClipArtworkControls oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.comp != widget.comp || oldWidget.clip.id != widget.clip.id) {
      _solidOpen = true;
      _transformOpen = true;
    }
  }

  ClipArtworkBinding? _binding(LumitUiState ui) {
    final comp = widget.comp;
    final target = (layer: widget.row.layer, clip: widget.clip.id);
    final targets = ui.artworkTargets;
    final held = targets.held(comp, ui.model, target);
    if (held != null) return ClipArtworkBinding.read(ui, held);
    if (!_queued && !targets.hasRead(comp, ui.model, target)) {
      _queued = true;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        _queued = false;
        if (!mounted || ui.selectedComp != widget.comp ||
            !clipHasAuthoredLayer(widget.clip)) {
          return;
        }
        final pick = (layer: widget.row.layer, clip: widget.clip.id);
        final ready = targets.read(widget.comp, ui.model, pick);
        if (ready != null) setState(() {});
      });
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final ui = context.watch<LumitUiState>();
    final changed = widget.onChanged;
    if (widget.clip.placementTransform case final content? when !clipHasAuthoredLayer(widget.clip)) {
      return SliverToBoxAdapter(child: IgnorePointer(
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
      ));
    }
    final artwork = clipHasAuthoredLayer(widget.clip) ? _binding(ui) : null;
    if (artwork == null && clipNeedsCoverage(widget.clip)) {
      return SliverToBoxAdapter(
        child: clipSourceControl(context, widget.comp, widget.row.layer, widget.clip,
            ClipSourceField.coverage, changed, locked: widget.row.info.switches.locked),
      );
    }
    if (artwork == null) return const SliverToBoxAdapter();
    return SliverIgnorePointer(
      ignoring: widget.row.info.switches.locked || artwork.info.switches.locked,
      sliver: RowPlayhead(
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
