import 'dart:math';

import 'package:flutter/gestures.dart'
    show DragStartBehavior, GestureBinding;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeScalar;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart' show MenuEntry, deleteGroupFrb, duplicateGroupFrb;
import '../state/timeline_columns.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import '../widgets/drag_out.dart';
import '../widgets/twirl_sweep.dart';
import 'text_animator_tools.dart' show DoubleClickListener;
import 'timeline_extras_frb.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_outline_frb.dart';
import 'timeline_switch.dart';
import 'package:lumit_flutter/state/group_clock.dart';

const groupIndent = 12.0;

/// The member count's own cell at the end of a group header's name column.
const groupCountCellWidth = 24.0;

typedef GroupEntryDrag = ({UuidValue id, bool group});

String groupModeLabel(bool passThrough) =>
    passThrough ? l10n.groupPassThrough : l10n.groupComposite;

void setGroupRetime(BuildContext context, CompositionReference comp,
    BridgeLayerGroup group, bool enabled, [BridgeScalar? value]) {
  try {
    comp.setGroupRetime(group: group.id, enabled: enabled, value: value);
    context.read<LumitUiState>().model.refreshIfMoved();
  } catch (error) {
    context.read<LumitState>().postNotice(l10n.groupRetimeRefused, cause: error);
  }
}

void setGroupMode(BuildContext context, CompositionReference comp,
    BridgeLayerGroup group, bool passThrough) {
  try {
    comp.setGroupPassThrough(group: group.id, enabled: passThrough);
    context.read<LumitUiState>().model.refreshIfMoved();
  } catch (_) {
    context.read<LumitState>().postNotice(l10n.groupEffectRefused);
  }
}

void moveTimelineEntries(BuildContext context, CompositionReference comp,
    List<UuidValue> entries, UuidValue target, BridgeGroupDrop drop) {
  final ui = context.read<LumitUiState>();
  final app = context.read<LumitState>();
  try {
    comp.moveGroupEntries(entries: entries, target: target, drop: drop);
    ui.model.refreshIfMoved();
  } catch (error) {
    app.postNotice(l10n.groupMoveRefused, cause: error);
  }
}

List<MenuEntry> moveToGroupEntries(BuildContext context, CompositionReference comp,
    List<UuidValue> entries, {BridgeLayerGroup? source}) {
  final groups = context.read<LumitUiState>().model.groups;
  final blocked = <UuidValue>{if (source != null) source.id};
  final destinations = <MenuEntry>[];
  for (final group in groups) {
    if (blocked.contains(group.parent)) blocked.add(group.id);
    if (blocked.contains(group.id)) continue;
    destinations.add(MenuEntry('${'  ' * group.depth}${group.name}',
        () => moveTimelineEntries(context, comp, entries, group.id, BridgeGroupDrop.inside)));
  }
  return destinations;
}

List<UuidValue> _carried(LumitUiState ui, GroupEntryDrag drag) =>
    !drag.group && ui.selectedLayerIds.contains(drag.id)
        ? [
            for (final id in ui.selectedLayerIds)
              if (id == drag.id ||
                  !(ui.model.byId(id)?.info.switches.locked ?? false))
                id,
          ]
        : [drag.id];

class TimelineEntryDrag extends StatelessWidget {
  final GroupEntryDrag entry;
  final bool nested;
  final String label;
  final ValueNotifier<int?> raised;
  final int index;
  final Widget child;

  const TimelineEntryDrag({super.key, required this.entry,
    required this.nested, required this.label, required this.raised,
    required this.index, required this.child});

  static final DragEscape _escape = DragEscape();
  static final ValueNotifier<bool> _live = ValueNotifier(false);

  static PointerMoveEvent? _at;
  static ScrollPosition? _rows;
  static EdgeDraggingAutoScroller? _edge;

  static void _nearEdge() {
    if (_at case final at?) {
      _edge?.startAutoScrollIfNecessary(
          Rect.fromCenter(center: at.position, width: 1, height: 20));
    }
  }

  static void _scrolled() =>
      WidgetsBinding.instance.addPostFrameCallback((_) {
        final at = _at;
        if (_rows == null || at == null) return;
        GestureBinding.instance
            .handlePointerEvent(at.copyWith(delta: Offset.zero));
      });

  static void _follow(ScrollableState? rows) {
    _edge?.stopAutoScroll();
    _rows?.removeListener(_scrolled);
    _rows = rows?.position?..addListener(_scrolled);
    _edge = rows == null
        ? null
        : EdgeDraggingAutoScroller(rows,
            velocityScalar: 50, onScrollViewScrolled: _nearEdge);
  }

  @override
  Widget build(BuildContext context) {
    final theme = ThemeScope.of(context).theme;
    return Draggable<GroupEntryDrag>(
      data: entry,
      dragAnchorStrategy: pointerDragAnchorStrategy,
      onDragStarted: () {
        dragOut.start();
        _live.value = true;
        raised.value = index;
        _follow(Scrollable.maybeOf(context, axis: Axis.vertical));
        _escape.begin(() {
          _live.value = false;
          _follow(null);
        });
      },
      onDragUpdate: nested ? dragOut.move : null,
      onDragEnd: (_) {
        _follow(null);
        raised.value = null;
        final ui = context.read<LumitUiState>();
        final comp = ui.selectedComp;
        final kept = _escape.end();
        if (!dragOut.end() || !kept || comp == null) return;
        moveTimelineEntries(context, comp, _carried(ui, entry), entry.id,
            BridgeGroupDrop.outside);
      },
      feedback: ValueListenableBuilder(
        valueListenable: _live,
        builder: (_, live, child) => live ? child! : const SizedBox.shrink(),
        child: DecoratedBox(
          decoration: BoxDecoration(color: theme.m.fill),
          child: Padding(padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
              child: ValueListenableBuilder<bool>(valueListenable: dragOut,
                  builder: (_, out, __) => Text(out ? l10n.moveOutOfGroup : label,
                      style: theme.bodyPrimary))),
        ),
      ),
      child: Listener(
          onPointerMove: (e) {
            _at = e.original as PointerMoveEvent? ?? e;
            _nearEdge();
          },
          onPointerCancel: (_) => dragOut.start(),
          child: child),
    );
  }
}

class TimelineEntryDrop extends StatefulWidget {
  final CompositionReference comp;
  final UuidValue id;
  final bool group;
  final Widget child;

  const TimelineEntryDrop({super.key, required this.comp, required this.id,
    this.group = false, required this.child});

  @override
  State<TimelineEntryDrop> createState() => _TimelineEntryDropState();
}

class _TimelineEntryDropState extends State<TimelineEntryDrop> {
  BridgeGroupDrop? _drop;

  BridgeGroupDrop _slot(Offset global) {
    final box = context.findRenderObject();
    if (box is! RenderBox || box.size.height == 0) return BridgeGroupDrop.before;
    final fraction = box.globalToLocal(global).dy / box.size.height;
    if (widget.group && fraction >= .25 && fraction <= .75) return BridgeGroupDrop.inside;
    return fraction < .5 ? BridgeGroupDrop.before : BridgeGroupDrop.after;
  }

  @override
  Widget build(BuildContext context) {
    final theme = ThemeScope.of(context).theme;
    return DragTarget<GroupEntryDrag>(
      onWillAcceptWithDetails: (details) => details.data.id != widget.id,
      onMove: (details) {
        final next =
            TimelineEntryDrag._live.value ? _slot(details.offset) : null;
        if (next != _drop) setState(() => _drop = next);
      },
      onLeave: (_) => setState(() => _drop = null),
      onAcceptWithDetails: (details) {
        final entries = _carried(context.read<LumitUiState>(), details.data);
        setState(() => _drop = null);
        if (dragOut.value || !TimelineEntryDrag._live.value) return;
        moveTimelineEntries(context, widget.comp, entries, widget.id, _slot(details.offset));
      },
      builder: (_, candidates, __) {
        final slot = candidates.isEmpty ? null : _drop;
        return Stack(
          children: [
            widget.child,
            if (slot != null)
              Positioned(
                left: 0, right: 0,
                top: slot == BridgeGroupDrop.after ? null : 0,
                bottom: slot == BridgeGroupDrop.before ? null : 0,
                height: slot == BridgeGroupDrop.inside ? null : 2,
                child: IgnorePointer(child: ValueListenableBuilder<bool>(
                  valueListenable: dragOut,
                  builder: (_, out, __) => out ? const SizedBox.shrink() : ColoredBox(
                    color: slot == BridgeGroupDrop.inside ? theme.m.wash : theme.textPrimary))),
              ),
          ],
        );
      },
    );
  }
}

/// Fold the given layers into a new group, and answer whether it happened.
///
/// **One implementation, three callers** — Ctrl+G, the Layer menu's row and
/// anything that grows one later — which is the same rule Pre-compose already
/// follows. The refusal is the engine's: a selection that is not an unbroken
/// run of the stack, or one already in a group, comes back false and the stack
/// is left exactly as it was rather than rearranged to make the group possible.
bool groupSelectedLayers({
  required CompositionReference comp,
  required List<UuidValue> layerIds,
  required String name,
}) {
  if (layerIds.isEmpty) return false;
  try {
    comp.groupLayers(layerIds: layerIds, name: name);
    return true;
  } catch (_) {
    return false;
  }
}

/// Take away every group the given layers touch, and answer whether any went.
///
/// Every group rather than one, so Ctrl+Shift+G on a band picked by its header
/// row does the obvious thing without asking which of the layers in hand was
/// meant. A plain forward: the engine resolves the touched bands and commits
/// them as **one** undo step — one commit per band was one undo step
/// per band, which is not what one keypress did.
bool ungroupSelection({
  required CompositionReference comp,
  required Set<UuidValue> layerIds,
}) =>
    comp.ungroupSelection(layerIds: [...layerIds]);

/// A group as one **carrier row** of the table sees it: the group itself, and
/// whether its fold is shut.
///
/// Carried on the topmost member's [LayerRow] rather than standing as a row of
/// its own, which is the whole reason the rest of the Timeline needed no
/// changes: `rows` stays one entry per visible layer, so the block heights, the
/// stack-drag arithmetic and both halves' [LazyBlocks] windows keep the shapes
/// they already had. The header is simply drawn above its carrier's own row,
/// inside the carrier's block.
///
/// When [folded] is true the carrier draws **only** the header: its own row,
/// its fold-out and its bar all stand down, and the members below it are gone
/// from the row list entirely — the same filter the shy switch already
/// performs, which is why folding needed no new machinery either.
@immutable
class GroupHeader {
  final BridgeLayerGroup group;
  final bool folded;

  const GroupHeader(this.group, this.folded);

  String get id => group.id.toString();

  @override
  bool operator ==(Object other) =>
      other is GroupHeader &&
      other.group == group &&
      other.folded == folded;

  @override
  int get hashCode => Object.hash(group, folded);
}

/// What the group header row can be asked to do. One object rather than eight
/// callbacks threaded through two widget trees, because the outline row, the
/// lane bar and the context menu all want the same set.
@immutable
class GroupActions {
  final ValueChanged<String> onToggleFold;

  /// Choose every member of the group (what makes the stack drag and every
  /// selection-wide command reach the whole band).
  final ValueChanged<BridgeLayerGroup> onSelect;
  final void Function(BridgeLayerGroup group, String name) onRename;
  final void Function(BridgeLayerGroup group, int label) onLabel;

  /// One of the four switches, broadcast to every member as one undo step.
  final void Function(BridgeLayerGroup group, BridgeGroupSwitch which, bool on)
      onSwitch;
  final ValueChanged<BridgeLayerGroup> onUngroup;

  final ValueChanged<BridgeLayerGroup> onPrecompose;

  /// The combined bar was dragged by this many frames — every member moves.
  final void Function(BridgeLayerGroup group, int deltaFrames) onShift;

  const GroupActions({
    required this.onToggleFold,
    required this.onSelect,
    required this.onRename,
    required this.onLabel,
    required this.onSwitch,
    required this.onUngroup,
    required this.onPrecompose,
    required this.onShift,
  });
}

/// The header row in the outline: twirl · colour tick · name · member count,
/// with the four broadcast switches in the switches column.
///
/// It draws its cells into the same column groups a layer's row does, at the
/// same widths, so the header sits *in* the table rather than across it — a
/// full-width band would have cut the switch columns in half every few rows.
class GroupOutlineRow extends StatefulWidget {
  final GroupHeader header;
  final List<TimelineGroup> groupOrder;
  final Map<TimelineGroup, double> widths;
  final GroupActions actions;

  /// The id `Enter` has just asked to rename — reached for a group when its
  /// header was the last thing chosen. The panel's one notifier, shared with
  /// the layer rows: a group's id and a layer's are both [UuidValue]s, and
  /// only the row the value names has anything to do.
  final ValueNotifier<UuidValue?> renameRequest;
  final ValueNotifier<int?> raised;
  final int index;
  const GroupOutlineRow({
    super.key,
    required this.header,
    required this.groupOrder,
    required this.widths,
    required this.actions,
    required this.renameRequest,
    required this.raised,
    required this.index,
  });

  @override
  State<GroupOutlineRow> createState() => _GroupOutlineRowState();
}

class _GroupOutlineRowState extends State<GroupOutlineRow> {
  TextEditingController? _rename;

  bool _hover = false;

  BridgeLayerGroup get _group => widget.header.group;

  @override
  void initState() {
    super.initState();
    widget.renameRequest.addListener(_maybeRename);
  }

  @override
  void dispose() {
    widget.renameRequest.removeListener(_maybeRename);
    _rename?.dispose();
    super.dispose();
  }

  void _maybeRename() {
    if (!mounted || _rename != null) return;
    if (widget.renameRequest.value != _group.id) return;
    setState(() => _rename = TextEditingController(text: _group.name));
  }

  /// Clear the request this header answered, so pressing `Enter` again opens
  /// the editor a second time rather than seeing no change.
  void _clearRequest() {
    if (widget.renameRequest.value == _group.id) {
      widget.renameRequest.value = null;
    }
  }

  void _commitRename() {
    if (!mounted || _rename == null) return;
    final text = _rename?.text.trim() ?? '';
    setState(() {
      _rename?.dispose();
      _rename = null;
    });
    _clearRequest();
    if (text.isEmpty || text == _group.name) return;
    widget.actions.onRename(_group, text);
  }

  void _cancelRename() {
    if (!mounted || _rename == null) return;
    setState(() {
      _rename?.dispose();
      _rename = null;
    });
    _clearRequest();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return ValueListenableBuilder<UuidValue?>(
      valueListenable: context.read<LumitUiState>().selectedGroupHeader,
      builder: (_, selected, __) => GestureDetector(
      key: ValueKey<String>('tl-group-row-${widget.header.id}'),
      behavior: HitTestBehavior.opaque,
      // Choosing the header chooses the band: every command that runs over the
      // selection then runs over the whole group, which is what makes the
      // stack drag carry the members together without a second drag road.
      onTap: () => widget.actions.onSelect(_group),
      onSecondaryTapDown: (d) => _menu(context, d.globalPosition),
      child: MouseRegion(
        opaque: false,
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hover = true),
        onExit: (_) {
          if (mounted) setState(() => _hover = false);
        },
        child: Container(
        height: t.density.laneRow,
        decoration: BoxDecoration(
          // A shade above the panel's ground, so a band of rows reads as one
          // region without a border round it. `surface_2` is the raised value
          // the mockup gives a grouping strip.
          color: _hover || selected == _group.id ? t.m.fill : t.m.wash,
        ),
        padding: const EdgeInsets.symmetric(horizontal: 8),
        child: Row(
          children: [
            for (var i = 0; i < widget.groupOrder.length; i++) ...[
              if (i > 0) rowSeam,
              SizedBox(
                width: widget.widths[widget.groupOrder[i]],
                child: switch (widget.groupOrder[i]) {
                  TimelineGroup.identity => _identity(t),
                  TimelineGroup.switches =>
                    _switches(t, widget.widths[TimelineGroup.switches] ?? 0),
                  // Every other column belongs to a layer, not to a band over
                  // one: a group has no blend mode, no matte and no parent,
                  // and a control that does nothing is worse than none.
                  _ => const SizedBox.shrink(),
                },
              ),
            ],
          ],
        ),
      ),
      ),
    ));
  }

  Widget _identity(LumitTheme t) {
    final folded = widget.header.folded;
    return Row(
      children: [
        SizedBox(width: _group.depth.clamp(0, 6).toDouble() * groupIndent),
        LumitTooltip(
          message: folded ? l10n.tipUnfoldGroup : l10n.tipFoldGroup,
          child: HoverMark(
            snaps: true,
            builder: (context, lit) => TwirlSweep(
              open: !folded,
              onToggle: () => widget.actions.onToggleFold(widget.header.id),
              child: GestureDetector(
              key: ValueKey<String>('tl-group-twirl-${widget.header.id}'),
              behavior: HitTestBehavior.opaque,
              onTap: () => widget.actions.onToggleFold(widget.header.id),
              child: SizedBox(
                width: 16,
                height: t.density.laneRow,
                child: Center(
                  child: TwirlTurn(
                    open: !folded,
                    child: glyph.LumitIcon(
                      folded ? LumitIcons.expand : LumitIcons.collapse,
                      size: iconSize,
                      colour: t.textPrimary,
                    ),
                  ),
                ),
              ),
            )),
          ),
        ),
        const SizedBox(width: identityGap),
        // Where a layer row puts its number, a group puts nothing: it has no
        // place in the stack of its own, and a blank keeps the names below it
        // in one column.
        const SizedBox(width: numberCellWidth),
        const SizedBox(width: identityGap),
        LumitTooltip(
          message: l10n.tipGroupColour,
          child: _tick(t),
        ),
        Expanded(child: _name(t)),
        // How many layers the fold holds — the one number worth showing on a
        // shut group, because it is the thing the fold hid. In a cell of its
        // own at the column's end, so the counts of every header stand in one
        // column whatever the names' lengths.
        SizedBox(
          key: ValueKey<String>('tl-group-count-${widget.header.id}'),
          width: groupCountCellWidth,
          child: Text('${_group.members.length}',
              textAlign: TextAlign.center,
              style: t.mono.copyWith(fontSize: 10, color: t.textMuted)),
        ),
      ],
    );
  }

  Widget _name(LumitTheme t) {
    final editor = _rename;
    if (editor != null) {
      return HouseTextField(
        key: ValueKey<String>('tl-group-rename-${widget.header.id}'),
        controller: editor,
        autofocus: true,
        onSubmitted: (_) => _commitRename(),
        onTapOutside: _commitRename,
        onCancelled: _cancelRename,
      );
    }
    return TimelineEntryDrag(
      nested: _group.parent != null,
      entry: (id: _group.id, group: true),
      label: _group.name,
      raised: widget.raised,
      index: widget.index,
      child: DoubleClickListener(
      key: ValueKey<String>('tl-group-name-${widget.header.id}'),
      onDoubleClick: () =>
          setState(() => _rename = TextEditingController(text: _group.name)),
      child: SizedBox(
        height: t.density.laneRow,
        child: Align(
          alignment: Alignment.centerLeft,
          // A group's name is a heading over the rows under it, so it carries
          // the kicker weight the outline gives its other headings rather than
          // a layer's body.
          child: Text(_group.name,
              style: t.bodyPrimary, overflow: TextOverflow.ellipsis),
        ),
      ),
    ));
  }

  /// The colour tick: the same eight-colour picker a layer's label dot opens,
  /// drawn as a bar rather than a dot so a coloured group and a coloured layer
  /// inside it do not read as the same mark twice.
  Widget _tick(LumitTheme t) {
    return HoverMark(
      snaps: true,
      builder: (context, lit) => GestureDetector(
        key: ValueKey<String>('tl-group-label-${widget.header.id}'),
        behavior: HitTestBehavior.opaque,
        onTapDown: (d) async {
          final picked = await showLabelPicker(context, d.globalPosition,
              keyPrefix: 'tl-group-label');
          if (picked == null) return;
          widget.actions.onLabel(_group, picked);
        },
        child: SizedBox(
          width: 16,
          height: t.density.laneRow,
          child: Center(
            child: Container(
              width: 3 + 2 * lit,
              height: 11 + 2 * lit,
              decoration: BoxDecoration(
                color: t.labelColour(_group.label),
                borderRadius: BorderRadius.circular(ShapeTokens.stadium),
              ),
            ),
          ),
        ),
      ),
    );
  }

  /// The four broadcast switches, in the same cells and the same order a
  /// layer's row draws them. **A face reads on only when every member is on**
  /// (the engine answers that), so one press makes the whole group agree
  /// rather than flipping each member and leaving a mixed group mixed.
  Widget _switches(LumitTheme t, double width) {
    final shown = switchCellsFor(width);
    Widget cell(SwitchCell which) {
      final (on, sw, icon, tip) = switch (which) {
        SwitchCell.visible => (
            _group.visible,
            BridgeGroupSwitch.visible,
            LumitIcons.visible,
            l10n.tipGroupVisible
          ),
        SwitchCell.audible => (
            _group.audible,
            BridgeGroupSwitch.audible,
            LumitIcons.audio,
            l10n.tipGroupAudible
          ),
        SwitchCell.solo => (
            _group.solo,
            BridgeGroupSwitch.solo,
            LumitIcons.solo,
            l10n.tipGroupSolo
          ),
        SwitchCell.locked => (
            _group.locked,
            BridgeGroupSwitch.locked,
            LumitIcons.lock,
            l10n.tipGroupLocked
          ),
        // Shy and the grid mark are per-layer filters, not things a band over
        // rows has an opinion about.
        _ => (false, null, null, null),
      };
      if (sw == null || !shown.contains(which) || _group.members.isEmpty) {
        return SizedBox(width: switchCellWidth, height: t.density.laneRow);
      }
      return LumitTooltip(
        message: tip!,
        child: GestureDetector(
          key: ValueKey<String>('tl-group-${which.name}-${widget.header.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: () => widget.actions.onSwitch(_group, sw, !on),
          child: SwitchFace(
            on: on,
            height: t.density.laneRow,
            loud: which == SwitchCell.visible || which == SwitchCell.audible,
            mark: icon!,
          ),
        ),
      );
    }

    // Only the cells the column has room for, as a layer's row does. A blank
    // for each one put away overflowed a narrowed column.
    return Row(
      children: [
        for (final which in SwitchCell.values)
          if (shown.contains(which)) cell(which),
      ],
    );
  }

  void _menu(BuildContext context, Offset position) => showGroupMenuFrb(
        context,
        position,
        header: widget.header,
        actions: widget.actions,
        onRename: () =>
            setState(() => _rename = TextEditingController(text: _group.name)),
      );
}

/// The group's menu, on its header row and on its bar: its name, the two
/// folds out of it, and its colour. [onRename] starts the inline rename, which
/// only the header row has.
Future<void> showGroupMenuFrb(
  BuildContext context,
  Offset position, {
  required GroupHeader header,
  required GroupActions actions,
  VoidCallback? onRename,
}) async {
  final group = header.group;
  final ui = context.read<LumitUiState>();
  final comp = ui.selectedComp;
  final destinations = comp == null ? const <MenuEntry>[] :
      moveToGroupEntries(context, comp, [group.id], source: group);
  final picked = await showMenuAt<String>(
    context: context,
    position: position,
    width: 200,
    rows: (close) => [
      if (onRename != null)
        MenuRow(
            key: const ValueKey('tl-group-menu-rename'),
            onPressed: () => close('rename'),
            child: MenuLabel(l10n.menuRenameGroup, action: 'layer.rename')),
      MenuRow(
          key: const ValueKey('tl-group-menu-duplicate'),
          onPressed: () => close('duplicate'),
          child: MenuLabel(l10n.menuDuplicate, action: 'layer.duplicate')),
      MenuRow(
          key: const ValueKey('tl-group-menu-select'),
          onPressed: () => close('select'),
          child: MenuLabel(l10n.menuSelectAll)),
      const MenuDivider(),
      if (destinations.isNotEmpty)
        MenuRow(onPressed: () => close('move'), child: MenuLabel(l10n.moveToGroup)),
      if (comp != null && group.parent != null)
        MenuRow(onPressed: () => close('outside'), child: MenuLabel(l10n.moveOutOfGroup)),
      if (comp != null)
        MenuRow(onPressed: () => close('retime'),
            child: MenuLabel(l10n.retime, ticked: group.retime != null)),
      if (comp != null)
        for (final passThrough in [true, false])
          MenuRow(
            enabled: !passThrough || group.canPassThrough,
            onPressed: () => close(passThrough ? 'pass-through' : 'composite'),
            child: MenuLabel(groupModeLabel(passThrough),
                ticked: group.passThrough == passThrough),
          ),
      MenuRow(
          key: const ValueKey('tl-group-menu-ungroup'),
          onPressed: () => close('ungroup'),
          child: MenuLabel(l10n.menuUngroup, action: 'layer.ungroup')),
      MenuRow(
          key: const ValueKey('tl-group-menu-precompose'),
          enabled: group.members.isNotEmpty,
          onPressed: () => close('precompose'),
          child: MenuLabel(l10n.menuPrecomposeGroup,
              action: 'layer.precompose')),
      const MenuDivider(),
      MenuRow(
          key: const ValueKey('tl-group-menu-label'),
          onPressed: () => close('label'),
          child: MenuLabel(l10n.menuLabelColour)),
      const MenuDivider(),
      MenuRow(
          key: const ValueKey('tl-group-menu-delete'),
          onPressed: () => close('delete'),
          child: MenuLabel(l10n.menuDeleteGroup,
              action: 'edit.delete.selection')),
    ],
  );
  if (picked == null || !context.mounted) return;
  switch (picked) {
    case 'rename':
      onRename?.call();
    case 'duplicate':
      duplicateGroupFrb(context.read<LumitState>(), ui, group.id);
    case 'select':
      actions.onSelect(group);
    case 'ungroup':
      actions.onUngroup(group);
    case 'delete':
      deleteGroupFrb(context.read<LumitState>(), ui, group.id);
    case 'precompose':
      actions.onPrecompose(group);
    case 'outside':
      moveTimelineEntries(context, comp!, [group.id], group.id, BridgeGroupDrop.outside);
    case 'retime':
      setGroupRetime(context, comp!, group, group.retime == null);
    case 'pass-through':
    case 'composite':
      setGroupMode(context, comp!, group, picked == 'pass-through');
    case 'move':
      final destination = await showMenuAt<int>(
          context: context, position: position, width: 220,
          rows: (close) => [
            for (final (i, entry) in destinations.indexed)
              MenuRow(onPressed: () => close(i), child: Text(entry.label!)),
          ]);
      if (context.mounted && destination != null) destinations[destination].onPressed?.call();
    case 'label':
      final colour =
          await showLabelPicker(context, position, keyPrefix: 'tl-group-label');
      if (colour != null) actions.onLabel(group, colour);
  }
}

/// The lane half of the header: the **combined bar**, spanning from the
/// earliest member's in point to the latest one's out.
///
/// Dragging it slides every member together, as one undo step
/// ([GroupActions.onShift]). Only a move — a group has no ends of its own to
/// trim, because trimming a band would have to decide which member's edge it
/// meant, and there is no honest answer to that.
class GroupBar extends StatefulWidget {
  final GroupHeader header;
  final GroupActions actions;

  final double Function(num frame) xOfFrame;
  final int Function(double dx) framesOfDx;
  const GroupBar({
    super.key,
    required this.header,
    required this.actions,
    required this.xOfFrame,
    required this.framesOfDx,
  });

  @override
  State<GroupBar> createState() => _GroupBarState();
}

class _GroupBarState extends State<GroupBar> {
  /// The drag's travel in frames while the hand is on it, staged rather than
  /// committed — the rule every other drag in this panel follows, so sixty
  /// pointer moves a second are sixty repaints of one bar rather than sixty
  /// document edits.
  int _delta = 0;
  double _dx = 0;
  final DragEscape _escape = DragEscape();

  @override
  void dispose() {
    _escape.dispose();
    super.dispose();
  }

  void _putBack() => setState(() {
        _delta = 0;
        _dx = 0;
      });

  (num, num) _ends(BuildContext context, BridgeLayerGroup g) {
    final model = Provider.of<LumitUiState>(context, listen: false).model;
    final members = [
      for (final e in model.heldLayers)
        if (g.members.contains(e.layer.internallayerId)) e,
    ];
    if (members.every((e) => clockOf(e.layer) == null)) {
      return (g.inFrame, g.outFrame);
    }
    final ends = [for (final e in members) shownEnds(e, model.heldFps)];
    return (
      ends.map((e) => e.$1).reduce(min),
      ends.map((e) => e.$2).reduce(max)
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final g = widget.header.group;
    if (g.members.isEmpty) return SizedBox(height: t.density.laneRow);
    final (from, to) = _ends(context, g);
    final left = widget.xOfFrame(from + _delta);
    final right = widget.xOfFrame(to + _delta);
    return SizedBox(
      height: t.density.laneRow,
      child: Stack(
        children: [
          Positioned(
            left: left,
            width: (right - left).clamp(1.0, double.infinity),
            top: 3,
            bottom: 3,
            child: GestureDetector(
              supportedDevices: dragDevices,
              key: ValueKey<String>('tl-group-bar-${widget.header.id}'),
              behavior: HitTestBehavior.opaque,
              // The header's menu, on the bar too. Choosing the band first,
              // so what the menu does is what the bar shows chosen.
              onSecondaryTapUp: (d) {
                widget.actions.onSelect(g);
                showGroupMenuFrb(context, d.globalPosition,
                    header: widget.header, actions: widget.actions);
              },
              dragStartBehavior: DragStartBehavior.down,
              onHorizontalDragStart: (_) => _escape.begin(_putBack),
              onHorizontalDragUpdate: (d) {
                if (!_escape.running) return;
                _dx += d.delta.dx;
                setState(() => _delta = widget.framesOfDx(_dx));
              },
              onHorizontalDragEnd: (_) {
                final moved = _delta;
                final commit = _escape.end();
                _putBack();
                if (commit && moved != 0) widget.actions.onShift(g, moved);
              },
              onHorizontalDragCancel: () {
                _escape.end();
                _putBack();
              },
              child: Container(
                decoration: BoxDecoration(
                  // The group's own colour, at the weight a bar carries — the
                  // band and its bar are one object, and giving the bar a
                  // different colour from the tick beside it would say
                  // otherwise.
                  color: t.labelColour(g.label).withValues(alpha: 0.35),
                  border: Border.all(color: t.labelColour(g.label)),
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
