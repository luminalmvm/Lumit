import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../shell/fx_console_frb.dart'
    show lastKnownPointerPosition, pointerInWindow;
import '../state/timeline_columns.dart';
import '../widgets/controls.dart';
import 'layer_fold_frb.dart';
import 'timeline_layer_rows_frb.dart';
import 'transform_rows_frb.dart' show TransformGroup, transformCellWidth;

typedef RevealPaths = List<String> Function(
    String id, BridgeLayerEntry entry, String action);

const double _nameWidth = 176;
const double _cellGap = 4;

class PropertyMenu {
  PropertyMenu(this.paths);

  final RevealPaths paths;

  ValueNotifier<String>? _shown;
  VoidCallback? _close;

  void hold(BuildContext context, LumitUiState ui, String action) {
    if (lumitModalOpen) return;
    if (_shown case final shown?) {
      shown.value == action ? _close?.call() : shown.value = action;
      return;
    }
    final comp = ui.selectedComp;
    final layer = ui.selectedLayer.value;
    if (comp == null || layer == null) return;
    final shown = _shown = ValueNotifier(action);
    showLumitPopup<void>(
      context: context,
      position: _anchor(context),
      builder: (close) {
        _close = () => close(null);
        return _PropertyMenuBody(
          ui: ui,
          comp: comp,
          layer: layer,
          shown: shown,
          paths: paths,
          close: () => close(null),
        );
      },
    ).whenComplete(() {
      if (identical(_shown, shown)) _shown = _close = null;
    });
  }

  static Offset _anchor(BuildContext context) {
    final pointer = lastKnownPointerPosition;
    if (pointer != null && pointerInWindow) return pointer;
    final box = context.findRenderObject()! as RenderBox;
    return box.localToGlobal(box.size.center(Offset.zero));
  }

  void dispose() {
    if (_close case final close?) {
      WidgetsBinding.instance.addPostFrameCallback((_) => close());
    }
  }
}

class _PropertyMenuBody extends StatefulWidget {
  final LumitUiState ui;
  final CompositionReference comp;
  final LayerReference layer;
  final ValueNotifier<String> shown;
  final RevealPaths paths;
  final VoidCallback close;

  const _PropertyMenuBody({
    required this.ui,
    required this.comp,
    required this.layer,
    required this.shown,
    required this.paths,
    required this.close,
  });

  @override
  State<_PropertyMenuBody> createState() => _PropertyMenuBodyState();
}

class _PropertyMenuBodyState extends State<_PropertyMenuBody> {
  late final LumitUiState _ui = widget.ui;
  late final Set<UuidValue> _picked;
  late final Listenable _shows = Listenable.merge([_ui.model, widget.shown]);

  @override
  void initState() {
    super.initState();
    _picked = _ui.selectedLayerIds;
    _ui.selectedLayers.addListener(_leave);
    _ui.model.addListener(_leave);
  }

  @override
  void dispose() {
    _ui.selectedLayers.removeListener(_leave);
    _ui.model.removeListener(_leave);
    super.dispose();
  }

  void _leave() {
    final now = _ui.selectedLayerIds;
    if (now.length != _picked.length ||
        !now.containsAll(_picked) ||
        _ui.model.byId(widget.layer.internallayerId) == null) {
      widget.close();
    }
  }

  List<FoldTransformRow> _rowsOf(String id, BridgeLayerEntry entry) {
    final open = widget.paths(id, entry, widget.shown.value).toSet();
    if (open.isEmpty) return const [];
    return [
      ...layerFoldRows(entry: entry, open: open, hasAudio: false)
          .whereType<FoldTransformRow>(),
    ];
  }

  static int _cells(TransformGroup group) =>
      group.colour || (group.isLinked && group.axes.length < 3)
          ? 1
          : group.axes.length;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: _shows,
        builder: (context, _) {
          final entry = _ui.model.byId(widget.layer.internallayerId);
          if (entry == null) return const SizedBox.shrink();
          final t = ThemeScope.of(context).theme;
          final id = widget.layer.internallayerId.toString();
          final rows = _rowsOf(id, entry);
          if (rows.isEmpty) {
            return FloatSurface(
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
                child: Text(l10n.propertyMenuEmpty, style: t.body),
              ),
            );
          }
          final cells = rows.map((r) => _cells(r.group)).reduce(math.max);
          final values = cells * transformCellWidth + (cells - 1) * _cellGap;
          return FloatSurface(
            width: _nameWidth + values + outlineRowTrailing,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final row in rows)
                  FoldRow(
                    key: ValueKey<String>(
                        'property-menu-${foldRowPath(id, row)}'),
                    comp: widget.comp,
                    layer: widget.layer,
                    row: row,
                    valueColumn: ValueColumn(values, 0),
                    timingsColumn: const ValueColumn(0, 0),
                    baseIndent: -(row.depth - 1) * 12.0,
                    path: foldRowPath(id, row),
                    selectedProperties: const [],
                    graphColours: const {},
                    onSelectProperty: _ui.touchProperty,
                    onEditProperty: _ui.touchProperty,
                    playheadFrame: _ui.playheadFrame.value,
                    onSeek: (frame) => _ui.playheadFrame.value = frame,
                    onToggle: (_) {},
                    onChanged: _ui.model.refresh,
                    locked: entry.info.switches.locked,
                  ),
              ],
            ),
          );
        },
      );
}
