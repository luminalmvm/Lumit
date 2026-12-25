// The Hierarchy panel, on the flutter_rust_bridge API.
//
// The front composition's layers as a tree, with precomp layers expandable to
// show what is inside them. Clicking a row selects that layer; clicking into a
// precomp fronts it, which is how you get from "this shot uses that comp" to
// editing that comp.
//
// **The recursion has a depth limit, and it is not paranoia.** A precomp cycle
// is an invalid document state the engine guards at insertion, but a panel that
// walks the tree has to survive one anyway: a document written by a newer Lumit,
// or a file edited by hand, must open rather than hang the interface. Ten levels
// is far past any real nesting and cheap to enforce.

import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/state/copies.dart' show shownLayerName;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:provider/provider.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry;
import '../widgets/controls.dart';
import 'timeline_extras_frb.dart';
import 'timeline_group_row_frb.dart' show moveTimelineEntries, moveToGroupEntries;
import 'timeline_layer_menu_frb.dart' show revealInProject, showMenuEntriesAt;
import 'timeline_metrics_frb.dart' show groupFolds;
import 'timeline_outline_row_frb.dart' show showLayerRowMenu;

const int _maxDepth = 10;

const double _indent = 14;

class HierarchyPanelFrb extends StatefulWidget {
  const HierarchyPanelFrb({super.key});

  @override
  State<HierarchyPanelFrb> createState() => _HierarchyPanelFrbState();
}

class _HierarchyPanelFrbState extends State<HierarchyPanelFrb> {
  final Set<String> _open = {};
  final Set<String> _closedGroups = {};
  final Set<String> _groupIds = {};

  final Set<String> _openable = {};
  final _branches = <CompositionReference, BridgeCompModel>{};
  (CompositionReference?, int?)? _loaded;
  bool _scheduled = false;

  void _loadBranches(LumitUiState ui) {
    final nested = <CompositionReference, BridgeCompModel>{};
    final revision = (ui.selectedComp, ui.model.heldRevision);
    void collect(List<BridgeLayerEntry> entries, int depth) {
      if (depth >= _maxDepth) return;
      for (final entry in entries) {
        if (!_open.contains(entry.layer.internallayerId.toString())) continue;
        final child = _compOf(entry.info);
        if (child == null || nested.containsKey(child)) continue;
        final held = _loaded == revision ? _branches[child] : null;
        final children = nested[child] = held ?? child.getModel();
        collect(children.layers, depth + 1);
      }
    }

    if (_open.isNotEmpty) collect(ui.model.heldLayers, 1);
    _loaded = revision;
    _branches
      ..clear()
      ..addAll(nested);
  }

  void _toggle(LumitUiState ui, String id) {
    if (!_open.remove(id)) _open.add(id);
    setState(() => _loadBranches(ui));
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    if (ui.selectedComp == null) return const SizedBox.expand();

    // The fronted comp's rows come from the read model — zero bridge calls;
    // an expanded precomp's inside is read as it opens.
    return ListenableBuilder(
      listenable: Listenable.merge([ui.model, ui.selectedGroupHeader]),
      builder: (context, _) {
        final revision = (ui.selectedComp, ui.model.heldRevision);
        if (_open.isNotEmpty && _loaded != revision && !_scheduled) {
          _scheduled = true;
          WidgetsBinding.instance.addPostFrameCallback((_) {
            _scheduled = false;
            if (mounted) {
              setState(() => _loadBranches(
                  Provider.of<LumitUiState>(context, listen: false)));
            }
          });
        }
        final rows = <Widget>[];
        _openable.clear();
        _groupIds.clear();
        _walkEntries(
            context, ui.model.layers, ui.model.groups, ui, rows, 0, 0, '');
        return GestureDetector(
          behavior: HitTestBehavior.opaque,
          onSecondaryTapDown: (d) =>
              _menu(context, d.globalPosition, ui, null, null),
          child: ListView(
            padding: const EdgeInsets.symmetric(vertical: 4),
            children: rows,
          ),
        );
      },
    );
  }

  /// The menu on a row, or with no [layer] on the ground under the rows. A
  /// layer of the comp in front has the one layer menu it has everywhere, with
  /// this panel's own rows in it, and a layer inside a Precomp has what can be
  /// done from here. A row opens or closes itself; the ground does them all.
  void _menu(BuildContext context, Offset at, LumitUiState ui,
      LayerReference? layer, CompositionReference? nested) {
    final id = layer?.internallayerId.toString();
    final view = [
      if (nested != null)
        MenuEntry(_open.contains(id) ? l10n.collapse : l10n.expand,
            () => _toggle(ui, id!)),
      if (layer == null && _openable.isNotEmpty) ...[
        MenuEntry(
            l10n.expandAll,
            () => setState(() {
                  _open.addAll(_openable);
                  _loadBranches(ui);
                    _closedGroups.clear();
                })),
        MenuEntry(
            l10n.collapseAll,
            _open.isEmpty && _closedGroups.containsAll(_groupIds)
                ? null
                : () => setState(() {
                      _open.clear();
                      _branches.clear();
                    _closedGroups.addAll(_groupIds);
                    })),
      ],
    ];
    if (layer != null &&
        ui.model.layers
            .any((e) => e.layer.internallayerId == layer.internallayerId)) {
      showLayerRowMenu(context, layer.internallayerId, at, view: view);
      return;
    }
    final ground = [
      if (layer == null) ...[
        MenuEntry(
            l10n.menuSelectAll,
            ui.model.layers.isEmpty
                ? null
                : () =>
                    ui.setSelection([for (final e in ui.model.layers) e.layer]),
            action: 'edit.select.all'),
        MenuEntry(l10n.menuDeselectAll,
            ui.selectedLayerIds.isEmpty ? null : ui.clearSelection,
            action: 'edit.deselect.all'),
      ],
    ];
    // Read here: a menu is a gesture. A text layer or a camera has no item.
    final source = layer?.getSourceItem();
    showMenuEntriesAt(context, at, [
      if (layer != null && nested != null)
        MenuEntry(l10n.projectOpen, () => ui.openNestedComp(layer, nested)),
      ...ground,
      if (ground.isNotEmpty && view.isNotEmpty) MenuEntry.divider(),
      ...view,
      if (layer != null) ...[
        if (view.isNotEmpty) MenuEntry.divider(),
        MenuEntry(l10n.menuRevealInProject,
            source == null ? null : () => revealInProject(ui, source)),
      ],
    ]);
  }

  void _walkEntries(
    BuildContext context,
    List<BridgeLayerEntry> entries,
    List<BridgeLayerGroup> groups,
    LumitUiState ui,
    List<Widget> rows,
    int depth,
    int compDepth, [
    String parentPath = '',
  ]) {
    if (compDepth >= _maxDepth) return;

    final folds = groupFolds(groups: groups, folded: _closedGroups);
    var groupDepth = 0;
    for (var index = 0; index <= entries.length; index++) {
      for (final header in folds.headers[index] ?? const []) {
        final group = header.group;
        final id = header.id;
        _openable.add(id);
        _groupIds.add(id);
        rows.add(_HierarchyRow(
          key: ValueKey<String>('hierarchy-group-$parentPath$id'),
          name: group.name,
          label: group.label,
          depth: (depth + group.depth).clamp(0, _maxDepth).toInt(),
          selected: ui.selectedGroupHeader.value == group.id,
          expandable: true,
          open: !header.folded,
          onTap: () {
            ui.setSelection([
              for (final entry in entries)
                if (group.members.contains(entry.layer.internallayerId)) entry.layer,
            ]);
            ui.selectedGroupHeader.value = group.id;
          },
          onToggle: () => setState(() {
            if (!_closedGroups.remove(id)) _closedGroups.add(id);
          }),
          onMenu: (at) => _groupMenu(context, at, ui, group),
        ));
      }
      if (index == entries.length) break;
      groupDepth += folds.depthChanges[index] ?? 0;
      final entry = entries[index];
      final layer = entry.layer;
      final id = layer.internallayerId.toString();
      if (folds.hidden.contains(id)) continue;
      final info = entry.info;
      final kind = info.kind;
      final nested = kind == BridgeLayerKind.precomp ? _compOf(info) : null;
      final open = _open.contains(id);
      if (nested != null) _openable.add(id);

      rows.add(_HierarchyRow(
        key: ValueKey<String>('hierarchy-row-$parentPath$id'),
        name: shownLayerName(info),
        kind: kind,
        label: info.label,
        depth: (depth + groupDepth).clamp(0, _maxDepth).toInt(),
        // The whole selection, not just the primary: a layer chosen in
        // the Timeline with Ctrl held reads as chosen here too, or the two
        // panels would be showing two different answers to one question.
        selected: ui.selectedLayerIds.contains(layer.internallayerId),
        expandable: nested != null,
        open: open,
        onTap: () => setState(() {
          final keys = HardwareKeyboard.instance;
          if (keys.isControlPressed || keys.isMetaPressed) {
            ui.toggleSelected(layer);
          } else {
            ui.setSelection([layer]);
          }
        }),
        onToggle: nested == null ? null : () => _toggle(ui, id),
        onOpenComp: nested == null
            ? null
            : () => setState(() => ui.openNestedComp(layer, nested)),
        onMenu: (at) => _menu(context, at, ui, layer, nested),
      ));

      final children = open ? _branches[nested] : null;
      if (children != null) {
        _walkEntries(context, children.layers, children.groups, ui, rows,
            depth + groupDepth + 1, compDepth + 1, '$parentPath$id/');
      }
    }
  }

  void _groupMenu(BuildContext context, Offset at, LumitUiState ui, BridgeLayerGroup group) {
    if (!ui.model.groups.any((front) => front.id == group.id)) return;
    final comp = ui.selectedComp;
    if (comp == null) return;
    final entries = [group.id];
    final destinations = moveToGroupEntries(context, comp, entries, source: group);
    showMenuEntriesAt(context, at, [
      if (destinations.isNotEmpty) MenuEntry.submenu(l10n.moveToGroup, destinations),
      if (group.parent != null) MenuEntry(l10n.moveOutOfGroup, () =>
          moveTimelineEntries(context, comp, entries, group.id, BridgeGroupDrop.outside)),
      MenuEntry(l10n.menuUngroup, () {
        comp.ungroup(group: group.id);
        ui.model.refresh();
      }),
    ]);
  }

  CompositionReference? _compOf(BridgeLayerInfo info) {
    final item = info.source;
    return item is ItemReference_Composition ? item.field0 : null;
  }
}

class _HierarchyRow extends StatelessWidget {
  final String name;
  final BridgeLayerKind? kind;
  final int label;
  final int depth;
  final bool selected;
  final bool expandable;
  final bool open;
  final VoidCallback onTap;
  final VoidCallback? onToggle;
  final VoidCallback? onOpenComp;
  final ValueChanged<Offset> onMenu;

  const _HierarchyRow({
    super.key,
    required this.name,
    this.kind,
    required this.label,
    required this.depth,
    required this.selected,
    required this.expandable,
    required this.open,
    required this.onTap,
    required this.onMenu,
    this.onToggle,
    this.onOpenComp,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return HoverFill(
      selected: selected,
      inset: true,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onSecondaryTapDown: (d) {
          if (!selected) onTap();
          onMenu(d.globalPosition);
        },
        child: SizedBox(
          height: 22,
          child: Stack(
            children: [
              for (var level = 0; level < depth; level++)
                PositionedDirectional(
                  start: 6 + level * _indent + 6,
                  top: 0,
                  bottom: 0,
                  child: Container(width: 1, color: t.hairline),
                ),
              Padding(
                padding: EdgeInsetsDirectional.only(
                    start: 6 + depth * _indent, end: 6),
                child: Row(
                  children: [
                    SizedBox(
                      width: _indent,
                      child: expandable
                          ? HoverMark(
                              builder: (context, lit) => GestureDetector(
                                key: ValueKey<String>('hierarchy-twirl-$name'),
                                behavior: HitTestBehavior.opaque,
                                onTap: onToggle,
                                child: TwirlTurn(
                                  open: open,
                                  child: lumitIcon(
                                    open
                                        ? LumitIcon.twirlOpen
                                        : LumitIcon.twirlClosed,
                                    size: iconSize,
                                    color: Color.lerp(
                                        t.textMuted, t.textPrimary, lit)!,
                                  ),
                                ),
                              ),
                            )
                          : null,
                    ),
                    // On the down stroke beside the twirl, not on it: waiting
                    // out a double-click on a precomp read as the panel lagging.
                    Expanded(
                      child: Listener(
                        onPointerDown: (e) {
                          if (e.buttons == kPrimaryButton) onTap();
                        },
                        child: GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onDoubleTap: onOpenComp,
                          child: Row(
                            children: [
                              lumitIcon(kind == null ? LumitIcon.folder : iconForKind(kind!),
                                  size: iconSize,
                                  color: label != 0
                                      ? t.labelColour(label)
                                      : selected
                                          ? t.textPrimary
                                          : t.textMuted),
                              const SizedBox(width: 6),
                              Expanded(
                                child: Text(name,
                                    style: t.body.copyWith(
                                        color: selected
                                            ? t.textPrimary
                                            : t.textSecondary),
                                    overflow: TextOverflow.ellipsis),
                              ),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
