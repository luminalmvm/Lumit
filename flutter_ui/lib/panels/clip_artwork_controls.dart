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
import 'layer_fold_frb.dart'
    show animatorsPath, everyFoldPath, foldRowPath, isUnderPath,
        LayerFoldRow, layerFoldRows, RevealFilter, revealFoldRows,
        withHeadingsShut;
import 'properties_panel_frb.dart' show LayerPropertySections;
import 'source_rows_frb.dart';
import 'text_property_sections.dart';
import 'timeline_layer_rows_frb.dart' show FoldRow;

class ClipArtworkControls extends StatefulWidget {
  final CompositionReference comp;
  final BridgeLayerEntry row;
  final BridgeClip clip;
  final VoidCallback onChanged;
  final void Function(double, ArtworkEditTarget?, List<LayerFoldRow>)? onLayout;
  final List<LayerFoldRow>? revealed;

  const ClipArtworkControls({
    super.key,
    required this.comp,
    required this.row,
    required this.clip,
    required this.onChanged,
    this.onLayout,
    this.revealed,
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
  final animators = animatorsPath(id);
  return rows.where((row) {
    final path = foldRowPath(id, row);
    return path != animators && !isUnderPath(animators, path);
  }).toList();
}

class _ClipArtworkControlsState extends State<ClipArtworkControls> {
  ClipArtworkBinding? _held;
  (SolidReference, BridgeSolidDef)? _solid;
  bool _queued = false;
  bool _measureQueued = false;
  List<LayerFoldRow> _visibleReveal = const [];
  List<LayerFoldRow>? _revealSnapshot;
  LumitUiState? _ui;
  final _changedFolds = <String>{};
  final _shapeFolds = <String>{};
  final _revealShut = <String>{};

  bool _isOpen(String section) {
    final startsOpen = section == 'source' ||
        section == 'text';
    return startsOpen != _changedFolds.contains(section);
  }

  void _toggle(String section) => setState(() {
        if (!_changedFolds.remove(section)) _changedFolds.add(section);
      });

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
      _changedFolds.clear();
      _shapeFolds.clear();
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
        try {
          definition = solid.getDefinition();
        } catch (_) {}
        final next = definition == null ? null : (solid, definition);
        if (next != _solid) setState(() => _solid = next);
        return;
      }
      ClipArtworkBinding? next;
      try {
        next = _read();
      } catch (_) {}
      if (next != null || _held != null) {
        Map<String, String> remap = const {};
        setState(() {
          final previous = _held;
          if (previous != null && next != null && previous.layer != next.layer) {
            final ids = next.propertyIdsFrom(previous);
            remap = ids;
            final paths = [
              for (final path in _shapeFolds)
                path.split('/').map((part) => ids[part] ?? part).join('/'),
            ];
            _shapeFolds
              ..clear()
              ..addAll(paths);
          }
          _held = next;
        });
        if (next != null && remap.isNotEmpty &&
            next.ui.cutClip.value == next.target) {
          final selected = next.ui.selectedProperties;
          selected.value = [
            for (final path in selected.value)
              if (path.startsWith('${next.placement.propertyRoot}/'))
                path.split('/').map((part) => remap[part] ?? part).join('/')
              else
                path,
          ];
        }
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
    return ClipArtworkBinding(
      placement: placement,
      ui: ui,
      text: placement.info.kind == BridgeLayerKind.text ? placement.layer.getText() : null,
      playhead: _ArtworkPlayhead(ui.playheadFrame, placement.sourceFrame),
    );
  }

  @override
  Widget build(BuildContext context) {
    final artwork = _held;
    final reveal = widget.revealed;
    if (_revealSnapshot != reveal) {
      _revealSnapshot = reveal;
      _visibleReveal = withHeadingsShut(reveal ?? const [], _revealShut);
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
      return IgnorePointer(
        ignoring: widget.row.info.switches.locked,
        child: SolidSourceSection(solid: solid, definition: definition,
            scope: 'c:${widget.clip.id}/source', onChanged: changed,
            open: _isOpen('source'), onToggle: () => _toggle('source')),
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
                  clip: widget.clip.id) != null) changed();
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
              artwork: artwork, onChanged: changed)
          : Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.revealed != null)
            ..._sourceRows(artwork, changed)
          else if (artwork.text != null) ...[
            ..._sourceRows(artwork, changed),
            ...textPropertySections(
              layer: artwork.layer,
              comp: artwork.source,
              artwork: artwork,
              showFormatting: true,
              onChanged: changed,
              playheadFrame: 0,
              onSeek: artwork.seek,
              isOpen: _isOpen,
              toggle: _toggle,
            ),
          ] else
            ..._sourceRows(artwork, changed),
        ],
      ),
    );
  }

  Iterable<Widget> _sourceRows(ClipArtworkBinding artwork, VoidCallback changed) sync* {
    final id = artwork.layer.internallayerId.toString();
    final rowHeight = ThemeScope.of(context).theme.density.laneRow;
    final entries = widget.revealed == null
        ? artworkTimelineRows(artwork.placement, open: _shapeFolds)
        : _visibleReveal;
    final ui = artwork.ui;
    void select(String path) {
      if (ui.cutClip.value != artwork.target) {
        ui.selectTimelineClip(artwork.target.layer, artwork.target.clip);
      }
      ui.selectedProperties.value = [artwork.placement.propertyPath(path)];
    }

    for (final row in entries) {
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
              final open = widget.revealed == null ? _shapeFolds : _revealShut;
              if (!open.remove(path)) open.add(path);
              _revealSnapshot = null;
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

class _ArtworkPlayhead implements ValueListenable<int> {
  final ValueListenable<int> programme;
  final int Function(int) map;
  int? _programmeFrame;
  int _sourceFrame = 0;

  _ArtworkPlayhead(this.programme, this.map);

  @override
  int get value {
    final frame = programme.value;
    if (_programmeFrame != frame) {
      _programmeFrame = frame;
      try {
        _sourceFrame = map(frame);
      } catch (_) {}
    }
    return _sourceFrame;
  }

  @override
  void addListener(VoidCallback listener) => programme.addListener(listener);

  @override
  void removeListener(VoidCallback listener) =>
      programme.removeListener(listener);
}
