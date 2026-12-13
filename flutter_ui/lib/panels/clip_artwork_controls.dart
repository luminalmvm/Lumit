import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeSolidDef;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/timeline_columns.dart';
import '../widgets/controls.dart' show HouseButton, ThemeScope;
import 'artwork_edit_target.dart';
import 'clip_artwork_binding.dart';
import 'effect_controls_panel_frb.dart' show TransformCard;
import 'layer_fold_frb.dart'
    show everyFoldPath, foldRowPath,
        LayerFoldRow, layerFoldRows, RevealFilter, revealFoldRows,
        withHeadingsShut;
import 'properties_panel_frb.dart' show LayerPropertySections;
import 'source_rows_frb.dart';
import 'solid_clip_transform.dart';
import 'timeline_layer_rows_frb.dart' show FoldRow;

class ClipArtworkControls extends StatefulWidget {
  final CompositionReference comp;
  final BridgeLayerEntry row;
  final BridgeClip clip;
  final VoidCallback onChanged;
  final void Function(double, ArtworkEditTarget?, List<LayerFoldRow>)? onLayout;
  final List<LayerFoldRow>? revealed;
  final String? effectFilter;

  const ClipArtworkControls({
    super.key,
    required this.comp,
    required this.row,
    required this.clip,
    required this.onChanged,
    this.onLayout,
    this.revealed,
    this.effectFilter,
  });

  @override
  State<ClipArtworkControls> createState() => _ClipArtworkControlsState();
}

List<LayerFoldRow> artworkTimelineRows(ArtworkEditTarget target,
    {required Set<String> open, RevealFilter? reveal, Set<String> picked = const {}}) {
  final entry = target.entry;
  final id = entry.layer.internallayerId.toString();
  final rows = layerFoldRows(
    entry: entry,
    artworkContents: true,
    open: reveal == null ? open : everyFoldPath,
    hasAudio: false,
  );
  if (reveal != null) {
    return withHeadingsShut(revealFoldRows(rows, reveal,
        layerId: id, picked: picked,
        compWidth: target.sourceSettings.width.toDouble(),
        compHeight: target.sourceSettings.height.toDouble()), open);
  }
  return rows;
}

class _ClipArtworkControlsState extends State<ClipArtworkControls> {
  ClipArtworkBinding? _held;
  (SolidReference, BridgeSolidDef)? _solid;
  SolidClipTransform? _solidTransform;
  bool _queued = false;
  bool _measureQueued = false;
  List<LayerFoldRow> _visibleReveal = const [];
  LumitUiState? _ui;
  bool _solidOpen = true;
  bool _transformOpen = true;
  final _revealShut = <String>{};
  ClipArtworkBinding? _laidOutArtwork;
  List<LayerFoldRow>? _laidOutReveal;
  Set<String> _laidOutFolds = const {};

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
      _solid = null;
      _solidTransform = null;
      _solidOpen = true;
      _transformOpen = true;
      _schedule();
    }
    if (oldWidget.revealed == null || widget.revealed == null) {
      _revealShut.clear();
    }
  }

  void _schedule() {
    if (_queued) return;
    _queued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _queued = false;
      if (!mounted) return;
      if (widget.clip.sourceIsSolid) {
        final solid = SolidReference(internalproject: widget.comp.internalproject,
            internalid: widget.clip.source);
        BridgeSolidDef? definition;
        SolidClipTransform? transform;
        try {
          definition = solid.getDefinition();
          if (widget.onLayout == null) {
            final clip = widget.clip;
            final placement = (entry: widget.row, clip: clip);
            final fallback = clip.transformEffect != null ? null : widget.row.layer
                .getClipEffects(clip: clip.id, onCompClock: false, includeTransform: true)
                .where((fx) => fx.id() == clip.id).firstOrNull?.getInfo();
            transform = SolidClipTransform.read(placement, fallback);
          }
        } catch (_) {}
        final next = definition == null ? null : (solid, definition);
        if (next != _solid || transform?.effect != _solidTransform?.effect) {
          setState(() {
            _solid = next;
            _solidTransform = transform;
          });
        }
        return;
      }
      ClipArtworkBinding? next;
      try {
        next = _read();
      } catch (_) {}
      if (next == _held) return;
      if (next != null || _held != null) {
        final previous = _held;
        if (next != null && previous != null && previous.layer != next.layer) {
          next.followSourceCopy(previous);
        }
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
    final reveal = widget.revealed;
    final openFolds = artwork == null ? const <String>{}
        : artwork.placement.toLayerPaths(
            artwork.ui.folds.timelineOpen.where(
              (path) => path.startsWith('${artwork.placement.propertyRoot}/'),
            ).toList()).toSet();
    if (_laidOutArtwork != artwork || _laidOutReveal != reveal ||
        !setEquals(_laidOutFolds, reveal == null ? openFolds : _revealShut)) {
      _laidOutArtwork = artwork;
      _laidOutReveal = reveal;
      _laidOutFolds = Set.of(reveal == null ? openFolds : _revealShut);
      _visibleReveal = reveal != null
          ? withHeadingsShut(reveal, _revealShut)
          : artwork == null || widget.onLayout == null
              ? const []
              : artworkTimelineRows(artwork.placement, open: openFolds);
    }
    final child = _body(artwork);
    if (widget.onLayout == null) return child;
    _measure();
    return NotificationListener<SizeChangedLayoutNotification>(
      onNotification: (_) {
        _measure();
        return true;
      },
      child: SizeChangedLayoutNotifier(child: child),
    );
  }

  void _measure() {
    if (_measureQueued) return;
    _measureQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _measureQueued = false;
      if (!mounted) return;
      final height = context.size?.height;
      if (height != null) {
        widget.onLayout?.call(height, _held?.placement, _visibleReveal);
      }
    });
  }

  Widget _body(ClipArtworkBinding? artwork) {
    void changed() {
      widget.onChanged();
      _schedule();
    }

    if (_solid case (final solid, final definition)) {
      final ui = context.read<LumitUiState>();
      return IgnorePointer(
        ignoring: widget.row.info.switches.locked,
        child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          if (_solidTransform case final transform?) TransformCard(
            solidClip: transform,
            layer: widget.row.layer,
            comp: widget.comp,
            transform: transform.value,
            threeD: false,
            axisModes: transform.modes,
            kind: BridgeLayerKind.solid,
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
          SolidSourceSection(solid: solid, definition: definition,
            scope: 'c:${widget.clip.id}/source', onChanged: changed,
            open: _solidOpen, onToggle: () => setState(() => _solidOpen = !_solidOpen)),
        ]),
      );
    }
    if (artwork == null && widget.clip.sourceIsAdjustment &&
        widget.clip.source.toString() == '00000000-0000-0000-0000-000000000000') {
      return Align(
        alignment: AlignmentDirectional.centerStart,
        child: HouseButton(
          small: true,
          onPressed: widget.row.info.switches.locked ? null : () {
            try {
              if (widget.comp.editArtworkLayer(layer: widget.row.layer.internallayerId,
                  clip: widget.clip.id) != null) {
                changed();
              }
            } catch (_) {}
          },
          child: Text(l10n.enableAdjustmentCoverage),
        ),
      );
    }
    if (artwork == null) return const SizedBox.shrink();
    return IgnorePointer(
      ignoring: widget.row.info.switches.locked || artwork.info.switches.locked,
      child: widget.onLayout == null && widget.revealed == null
          ? LayerPropertySections(entry: artwork.placement.entry, comp: artwork.source,
              artwork: artwork, onChanged: changed, effectFilter: widget.effectFilter)
          : Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: _sourceRows(artwork, changed).toList(),
      ),
    );
  }

  Iterable<Widget> _sourceRows(ClipArtworkBinding artwork, VoidCallback changed) sync* {
    final id = artwork.layer.internallayerId.toString();
    final rowHeight = ThemeScope.of(context).theme.density.laneRow;
    final ui = artwork.ui;
    void select(String path) {
      if (ui.cutClip.value != artwork.target) {
        ui.selectTimelineClip(artwork.target.layer, artwork.target.clip);
      }
      ui.selectedProperties.value = [artwork.placement.propertyPath(path)];
    }

    for (final row in _visibleReveal) {
      final path = foldRowPath(id, row);
      yield SizedBox(
        key: ValueKey(path),
        height: rowHeight,
        child: ValueListenableBuilder<List<String>>(
          valueListenable: ui.selectedProperties,
          builder: (_, selected, __) => FoldRow(
            comp: artwork.source,
            layer: artwork.layer,
            row: row,
            artwork: artwork,
            path: path,
            valueColumn: const ValueColumn(renderGroupWidth, 2),
            timingsColumn: const ValueColumn(0, 0),
            eyeX: 5,
            baseIndent: 6,
            selectedProperties: [
              for (final path in selected)
                if (path.startsWith('${artwork.placement.propertyRoot}/'))
                  artwork.placement.layerPath(path),
            ],
            graphColours: const {},
            onSelectProperty: select,
            onEditProperty: select,
            playheadFrame: 0,
            onSeek: artwork.seek,
            onToggle: (path) => setState(() {
              final revealed = widget.revealed != null;
              final open = revealed ? _revealShut : artwork.ui.folds.timelineOpen;
              final key = revealed ? path : artwork.placement.propertyPath(path);
              if (!open.remove(key)) open.add(key);
            }),
            onChanged: changed,
            locked: artwork.info.switches.locked ||
                artwork.placement.owner.info.switches.locked,
          ),
        ),
      );
    }
  }
}
