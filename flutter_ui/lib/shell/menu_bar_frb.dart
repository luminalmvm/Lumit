// The menu bar: nine menus in the After Effects arrangement.
//
// **One tree, two renderers.** [lumitMenus] returns the whole bar as data —
// labels, shortcuts, enablement, ticks — and nothing in it knows how a menu is
// drawn. Windows and Linux get the in-app bar at the bottom of this file;
// macOS hands the same tree to the operating system through `PlatformMenuBar`,
// so Lumit's menus live in the Mac menu bar where every other Mac app's do,
// with Settings and About in the application menu as Apple's guidelines ask.
// Neither renderer holds a list of its own, which is the only way the two
// cannot drift apart.
//
// **What a row can say.** Every engine-backed item calls straight through a
// reference handle. An item with no action yet stays in the tree as a
// [MenuEntry.todo] and is left off the menus until it is built, so a menu
// offers only what works and nobody has to guess whether a listed command is
// missing or broken. An item whose command needs something that is not there —
// no project, no composition, no selected layer — greys out rather than failing
// when pressed: an item you can see is disabled tells you the state of the
// document, where one that does nothing when pressed does not.
//
// **Shortcuts are the engine's.** A row shows whatever chord the keymap
// currently binds to its action id, so rebinding in Settings ▸ Keymap changes
// the menus too, and a row whose action has no binding simply shows nothing.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/cache.dart'
    show
        cacheStats,
        clearCache,
        clearVramCache,
        diskCacheStats,
        vramCacheStats;
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart' show BridgeLoudnessTarget;
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/presets.dart'
    show listPresetGroups, movePreset;
import 'package:lumit_flutter/src/rust/api/shell.dart' show revealInFolder;
import 'package:uuid/uuid.dart' show UuidValue;

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../panels/control_rows.dart' show addToControlsRow;
import '../panels/cut_kinds.dart' show transitionMenu;
import '../panels/effect_param_row_frb.dart' show byEffectLabel, effectHeading, effectSchema;
import 'create_captions_dialog_frb.dart'
    show createCaptionsFrb, importCaptionsFrb;
import '../panels/grade_clipboard.dart'
    show canCopyGrade, canPasteGrade, copyGrade, pasteGrade;
import '../panels/layer_source_menu.dart';
import '../panels/noise_actions.dart';
import '../panels/paste_pictures_frb.dart' show pasteSystemPictures;
import '../panels/normalise_commands.dart' show normaliseLayers;
import '../panels/loudness_commands.dart';
import '../panels/preset_save.dart'
    show deletePreset, isOwnPreset, presetMoveToRow, renamePreset;
import '../panels/layer_fold_frb.dart' show RevealFilter, asOneUndoStep;
import '../panels/project_panel_frb.dart' show importDroppedPaths;
import '../panels/template_place.dart' show installTemplateFiles;
import '../panels/timeline_beat_grid.dart' show BeatGridLines;
import '../panels/timeline_extras_frb.dart';
import '../panels/viewer_shape3d.dart' show addShape3d, shape3dTools;
import '../panels/timeline_group_row_frb.dart';
import '../panels/timeline_razor.dart' show splitSelectionAtPlayhead;
import '../panels/timeline_mask_rows_frb.dart'
    show copyPickedMasks, deletePickedMasks, duplicatePickedMasks,
        pasteMasksOnto, pickedMasks;
import '../panels/viewer_camera.dart' show cameraFromView, cameraToView;
import '../panels/viewer_panel_frb.dart'
    show captureViewerPicturePng, viewerHasSnapshot;
import '../state/beats_notice.dart';
import '../state/comp_time.dart' show beatGridOf, frameAtTime, markersOf;
import '../state/clipboard.dart';
import '../state/viewer_views.dart';
import '../state/dock.dart';
import '../state/external_links.dart';
import '../state/file_dialogs.dart';
import '../state/keymap.dart';
import '../state/usage_data.dart' show UsageData;
import '../state/scene_layers.dart' show sceneLayerActions;
import '../state/settings.dart' show ScriptEvent, ToolBarPosition, effectiveUiScale;
import '../state/viewer_view.dart';
import '../state/workspace.dart' show UserWorkspace, Workspace, autosavePath;
import '../theme/style_sheet.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'about_window_frb.dart';
import '../panels/retime_commands.dart'
    show
        askToRamp,
        canFreezeAt,
        holdHere,
        frameUnder,
        retimeClips,
        retimeTargets,
        reverseRow;
import '../panels/viewer_menus.dart' show ViewerMenuHost, saveViewerFrame;
import '../state/drag_payloads.dart' show EffectDragData;
import 'settings_account.dart' show askBefore;
import '../panels/stagger_panel_frb.dart' show showStaggerPanel;
import 'ae_report_frb.dart';
import 'backups_window.dart';
import 'bring_composition_frb.dart';
import 'command_palette_frb.dart';
import 'comp_settings_frb.dart';
import 'set_comps_frb.dart';
import 'dock_widget.dart' show panelGroups;
import 'fx_console_context.dart';
import 'flowchart_frb.dart';
import 'fx_console_frb.dart';
import 'cache_confirm_frb.dart';
import 'history_dialog_frb.dart';
import 'layer_settings_frb.dart' show newSolidFrb;
import '../panels/cut_insert.dart'
    show cutInsertRows, insertSolid, insertTitle, openTypeEdit;
import '../panels/insert_footage.dart' show insertFootage;
import '../state/template_library.dart' show TemplateUpdates;
import 'light_settings_dialog.dart';
import 'menu_animation_frb.dart';
import 'menu_layer_frb.dart';
import 'multicam_dialog_frb.dart' show newMulticamAction;
import 'precompose_dialog_frb.dart';
import 'pro_window.dart';
import 'profile_chip.dart' show ProBadge;
import 'project_history_window.dart';
import 'export_dialog_frb.dart';
import 'lottie_import_frb.dart';
import 'vector_export_frb.dart';
import 'export_queue_frb.dart';
import 'library_window.dart';
import 'recovery_dialog_frb.dart';
import 'portfolio_window.dart' show portfolioOffered, showPortfolio;
import 'review_links_window.dart';
import 'run_script_frb.dart';
import 'project_settings_frb.dart';
import 'settings_window_frb.dart';
import 'share_dialog_frb.dart';
import 'theme_name_dialog.dart';
import 'status_line_frb.dart'
    show LineBubble, LineMark, ProjectMark, lineMarks, lineMarksKept;
import '../state/tools.dart' show ToolsState;
import 'tool_bar_frb.dart'
    show
        LumitTopLineToolsFrb,
        LumitTopLineWorkspacesFrb,
        ToolOptions,
        toolOptionsFor;
import 'tour_frb.dart';
import 'pop_out.dart' show popOutAvailable;
import 'update_dialog_frb.dart';
import 'video_monitor.dart' show videoMonitorMenu;
import 'welcome_frb.dart' show projectDisplayName;
import 'window_frame.dart';
import 'wordmark.dart';
import 'workspace_shortcut_frb.dart';

/// The machinery half of Window ▸ Workspace (docs/07 §1.4): saving the
/// arrangement on screen under a name of the user's own, and renaming,
/// deleting, exporting and importing what they have saved.
///
/// The three that act on a saved workspace act on [of], or on the one in
/// force when none is named, and are disabled when there is neither, as a
/// preset's factory layout is not the user's to rename or delete. Every
/// outcome is said in the status line rather than in a dialogue of its own:
/// these are quiet acts, and the strip shows the result.
///
/// In this order: save as new, rename, delete, export, import. The strip's
/// own menu ([workspaceEntryRows]) picks from them by position.
List<MenuEntry> userWorkspaceRows(
  BuildContext context,
  LumitState app,
  LumitUiState ui, {
  String? of,
}) {
  final workspace = ui.workspace;
  final active = of ?? workspace.activeUserWorkspace;

  Future<void> saveAs() async {
    // The theme's name dialogue, because a name is a name: one small field
    // with a suggestion in it, and blank reads as cancel.
    final asked = await askThemeName(context,
        title: l10n.workspaceSaveAsTitle, suggested: l10n.workspaceNewName);
    if (asked == null) return;
    final wanted = asked.trim();
    final name = workspace.saveWorkspaceAs(wanted);
    app.postNotice(name == wanted
        ? l10n.workspaceSaved(name)
        : l10n.workspaceNameTaken(wanted, name));
  }

  Future<void> rename() async {
    if (active == null) return;
    final asked = await askThemeName(context,
        title: l10n.workspaceRenameTitle,
        suggested: active,
        confirm: l10n.rename);
    if (asked == null) return;
    final now = workspace.renameUserWorkspace(active, asked);
    if (now == null || now == active) return;
    app.postNotice(now == asked.trim()
        ? l10n.workspaceRenamedTo(now)
        : l10n.workspaceNameTaken(asked.trim(), now));
  }

  Future<void> export() async {
    if (active == null) return;
    final saved = workspace.userWorkspaces.firstWhere((w) => w.name == active);
    final path = await pickWorkspaceSaveLocation(
        Workspace.userWorkspaceFile(active).uri.pathSegments.last);
    if (path == null) return;
    try {
      await File(path).writeAsString(saved.encode());
      app.postNotice(l10n.workspaceExported(active), done: true);
    } catch (_) {
      app.postNotice(l10n.workspaceFileUnwritable, error: true);
    }
  }

  Future<void> import() async {
    final path = await pickWorkspaceToOpen();
    if (path == null) return;
    UserWorkspace? read;
    try {
      read =
          UserWorkspace.fromJson(jsonDecode(await File(path).readAsString()));
    } catch (_) {
      read = null;
    }
    if (read == null) {
      app.postNotice(l10n.workspaceFileNotAWorkspace, error: true);
      return;
    }
    final wanted = read.name;
    final name = workspace.importUserWorkspace(read);
    app.postNotice(name == wanted
        ? l10n.workspaceImported(name)
        : l10n.workspaceNameTaken(wanted, name));
  }

  return [
    MenuEntry(l10n.menuSaveWorkspaceAs, saveAs),
    MenuEntry(l10n.menuRenameWorkspace, active == null ? null : rename),
    MenuEntry(
        l10n.menuDeleteWorkspace,
        active == null
            ? null
            : () {
                workspace.deleteUserWorkspace(active);
                app.postNotice(l10n.workspaceDeleted(active));
              }),
    MenuEntry(l10n.menuExportWorkspace, active == null ? null : export),
    MenuEntry(l10n.menuImportWorkspace, import),
  ];
}

/// The right-click menu of one name on the workspace strip, a shipped
/// [preset] or a saved [user] workspace standing in [slot]: the rows of
/// Window ▸ Workspace, aimed at that name rather than the one in force.
List<MenuEntry> workspaceEntryRows(
  BuildContext context,
  LumitState app,
  LumitUiState ui, {
  WorkspacePreset? preset,
  String? user,
  required int slot,
}) {
  final workspace = ui.workspace;
  final rows = userWorkspaceRows(context, app, ui, of: user);
  final name = preset?.title ?? user ?? '';
  return [
    // The workspace itself first, which goes to it and wears its chord, as a
    // tool's menu leads with the tool.
    MenuEntry(
      name,
      () => preset != null
          ? workspace.applyWorkspacePreset(preset)
          : workspace.applyUserWorkspace(name),
      action: _slotAction(slot),
      checked: preset != null
          ? workspace.activePreset == preset
          : workspace.activeUserWorkspace == name,
    ),
    MenuEntry.divider(),
    // A preset goes back to its factory arrangement. A saved workspace is
    // whatever it was last left as, so there is nothing to put back.
    if (preset != null) ...[
      MenuEntry(l10n.menuResetWorkspace,
          () => workspace.applyWorkspacePreset(preset, shipped: true)),
      MenuEntry.divider(),
    ],
    rows[0],
    if (user != null) ...rows.sublist(1, 4),
    MenuEntry.divider(),
    MenuEntry(
        l10n.menuChangeShortcut,
        assignWorkspaceShortcutAction(context, app, ui,
            slot: slot, name: name)),
  ];
}

/// A submenu whose rows are things in the project, layers, compositions or
/// footage, rather than commands. The palette lists those under their own
/// badges, so it leaves these out of its walk.
class PickListEntry extends MenuEntry {
  PickListEntry(super.label, super.children) : super.submenu();
}

List<MenuEntry> workspaceRows(LumitUiState ui) => [
      for (final (i, preset) in WorkspacePreset.values.indexed)
        MenuEntry(preset.title, () => ui.workspace.applyWorkspacePreset(preset),
            action: _slotAction(i + 1),
            checked: ui.workspace.activePreset == preset),
      if (ui.workspace.userWorkspaces.isNotEmpty) MenuEntry.divider(),
      for (final (i, saved) in ui.workspace.userWorkspaces.indexed)
        MenuEntry(saved.name, () => ui.workspace.applyUserWorkspace(saved.name),
            action: _slotAction(WorkspacePreset.values.length + i + 1),
            checked: ui.workspace.activeUserWorkspace == saved.name),
    ];

/// The chord's action for the workspace in strip [slot], past the ninth none.
String? _slotAction(int slot) =>
    slot <= workspaceSlots ? 'workspace.switch.$slot' : null;

Future<void> showMenuEntries(
        BuildContext context, Offset position, List<MenuEntry> rows) =>
    showLumitPopup<void>(
      context: context,
      position: position,
      builder: (close) => _MenuList(items: rows, close: () => close(null)),
    );

/// One row of a menu: a label with an action, a submenu, or a divider.
///
/// [action] is a keymap action id, not a callback — the chord beside the row is
/// looked up from the live keymap when the bar is built. [todo] marks a command
/// that is specified but not built; neither renderer shows it ([shown]).
/// [checked] makes the row a toggle, drawn with a tick column.
class MenuEntry {
  final String? label;
  final VoidCallback? onPressed;
  final List<MenuEntry>? children;
  final bool isDivider;
  final String? action;
  final bool todo;

  /// A row for Lumit Pro, to an account that has not got it: an ordinary
  /// row with the Pro badge where the chord would be. It opens, on the way
  /// to Pro.
  final ProFeature? pro;

  /// The tick a fixed row was built with. Null on a row that is not a toggle,
  /// and null on a [MenuEntry.toggle], which reads its own tick live.
  final bool? _checked;

  /// A toggle's tick, read every time the row is drawn. See [MenuEntry.toggle].
  final bool Function()? _checkedNow;

  /// What this row watches, for the few rows whose wording changes while the
  /// menu is open. Null for every ordinary row — see [MenuEntry.live].
  final Listenable? live;

  final MenuEntry Function()? rebuild;

  /// What hovering the row says, where its label is a shortened name: the
  /// full path of a recent project.
  final String? tip;

  final LumitIcon? icon;

  MenuEntry(
    this.label,
    this.onPressed, {
    this.action,
    this.pro,
    bool? checked,
    this.tip,
    this.icon,
  })  : isDivider = false,
        children = null,
        todo = false,
        _checked = checked,
        _checkedNow = null,
        live = null,
        rebuild = null;

  /// **A checkbox row that leaves the menu open.**
  ///
  /// The panel toggles in Window are used several at a time — turn Scopes on,
  /// turn Node preview off, turn Hierarchy on — and a menu that shut after
  /// each tick meant opening it again for every one of them. So a toggle row
  /// stays put: it runs [onPressed], re-reads [checked] and redraws its own
  /// tick, and the menu closes on Escape, a click away, or any row that is not
  /// a toggle, exactly as it always did.
  ///
  /// Only for genuine on/off rows. A row that *picks* one of several — a
  /// workspace preset, a preview resolution — is an ordinary [MenuEntry] with
  /// `checked:`, and closing after the choice is what a choice should do.
  MenuEntry.toggle(this.label, this.onPressed,
      {this.action, required bool Function() checked})
      : isDivider = false,
        children = null,
        todo = false,
        pro = null,
        _checked = null,
        _checkedNow = checked,
        live = null,
        rebuild = null,
        tip = null,
        icon = null;

  /// **An option row that leaves the menu open**, on the same terms as
  /// [MenuEntry.toggle] and for a narrower reason: the rows that pick one of
  /// several *and* change the picture in front of you — the preview
  /// resolution. Picking one is nearly always comparing it with the last, and
  /// a menu that shut after each choice made comparing two tiers a matter of
  /// reopening the menu between every look.
  ///
  /// These were ordinary rows once, on the ground that "closing is what a
  /// choice should do". That holds for a choice you cannot see the result of
  /// without the menu out of the way — a workspace preset — and not for one
  /// whose whole point is on screen behind the menu.
  MenuEntry.option(this.label, this.onPressed,
      {this.action, required bool Function() checked})
      : isDivider = false,
        children = null,
        todo = false,
        pro = null,
        _checked = null,
        _checkedNow = checked,
        live = null,
        rebuild = null,
        tip = null,
        icon = null;

  MenuEntry.divider()
      : label = null,
        onPressed = null,
        children = null,
        isDivider = true,
        action = null,
        todo = false,
        pro = null,
        _checked = null,
        _checkedNow = null,
        live = null,
        rebuild = null,
        tip = null,
        icon = null;

  MenuEntry.submenu(this.label, this.children)
      : onPressed = null,
        isDivider = false,
        action = null,
        todo = false,
        pro = null,
        _checked = null,
        _checkedNow = null,
        live = null,
        rebuild = null,
        tip = null,
        icon = null;

  MenuEntry.todo(this.label, {this.action})
      : onPressed = null,
        children = null,
        isDivider = false,
        todo = true,
        pro = null,
        _checked = null,
        _checkedNow = null,
        live = null,
        rebuild = null,
        tip = null,
        icon = null;

  /// A row that redraws itself while its menu is open, from [rebuild], every
  /// time [live] fires — and which does *not* close the menu when pressed.
  ///
  /// Only for rows where the press has visible consequences in the row itself:
  /// Check for updates is the one, and it is the whole reason this exists.
  /// Pressing it starts a check, the row greys and says so, and the answer
  /// arrives in the same row a second or two later. A row that closed the menu
  /// would leave the user pressing Help again to find out what happened, and
  /// one that did not redraw would still say "Check for updates" while it was
  /// checking.
  MenuEntry.live(Listenable this.live, MenuEntry Function() this.rebuild)
      : label = null,
        onPressed = null,
        children = null,
        isDivider = false,
        action = null,
        todo = false,
        pro = null,
        _checked = null,
        _checkedNow = null,
        tip = null,
        icon = null;

  /// The tick this row wears now: fixed for an ordinary row, re-read for a
  /// [MenuEntry.toggle] whose menu is still open after it was pressed.
  bool? get checked {
    final now = _checkedNow;
    return now == null ? _checked : now();
  }

  /// Whether pressing this row leaves the menu up — a [MenuEntry.toggle] or a
  /// [MenuEntry.option]. Both read their tick through a closure, which is what
  /// lets it be redrawn after the press.
  bool get keepsMenuOpen => _checkedNow != null;

  MenuEntry get current => rebuild == null ? this : rebuild!();

  String get text => todo ? l10n.notImplemented(label ?? '') : (label ?? '');

  /// The rows of [items] a menu draws: all but the commands not built yet.
  /// Both renderers ask here, so an unbuilt row is hidden in one place.
  static List<MenuEntry> shown(List<MenuEntry> items) =>
      items.where((item) => !item.todo).toList();

  /// Whether pressing this row does anything. A submenu is never "pressed" but
  /// is still live, so it counts as enabled when it has children.
  bool get enabled => onPressed != null || (children?.isNotEmpty ?? false);

  /// Press this row from the keyboard, the way its menu would. False when it
  /// is greyed out, so the key is left for whatever else wants it.
  bool press() {
    final run = current.onPressed;
    if (run == null) return false;
    run();
    return true;
  }

  static bool pressAction(List<MenuEntry> rows, String action) {
    for (final row in rows) {
      if (row.action == action) return row.press();
      final children = row.children;
      if (children != null && pressAction(children, action)) return true;
    }
    return false;
  }
}

/// One top-level menu: its heading, and its rows **built when it opens**.
///
/// The rows are a closure rather than a list because the bar is rebuilt by
/// things that have nothing to do with what is on screen in it — every layer
/// click, for one, since a row's enabled state reads the selection. Building
/// them eagerly there cost **12.9–15.5 ms of the click**, most of it the Effect
/// menu's entry per effect in the catalogue, for rows nobody was looking at
/// (docs/impl/ui-performance.md §4.4, WP-2). A closed menu now costs the record
/// that holds it; an open one costs what it always did, on a deliberate press.
typedef MenuSection = ({String title, List<MenuEntry> Function() items});

/// The search well at the right of the top line: a hint and the chord, and
/// pressing it opens the same palette Ctrl+Shift+P does. A pill on the room
/// under Lantern, a well elsewhere.
class _CommandBox extends StatelessWidget {
  /// The chord that opens the palette, from the live keymap. Null when the
  /// action is unbound, and then no chord is drawn.
  final String? chord;
  final double width;
  final VoidCallback onPressed;
  const _CommandBox(
      {required this.chord, required this.width, required this.onPressed});

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final m = t.m;
    final pill = t.tokens.roomed;
    return LumitTooltip(
      message: l10n.menuCommandPalette,
      child: GestureDetector(
        key: const ValueKey('command-box'),
        behavior: HitTestBehavior.opaque,
        onTap: onPressed,
        // It is a button drawn as a field, so under the pointer its edge and
        // its glass light the way a button's would.
        child: HoverMark(
          builder: (context, lit) => Container(
          width: width,
          height: pill ? 28 : 20,
          padding: EdgeInsets.symmetric(
              horizontal: width < 60
                  ? 0
                  : pill
                      ? ShapeTokens.capsuleEnd
                      : 9),
          decoration: pill
              ? BoxDecoration(
                  color: Color.lerp(m.panel, m.raised, lit),
                  borderRadius: BorderRadius.circular(m.rAction),
                  boxShadow: m.cardShadow,
                )
              : m.wellBox(context, const {}),
          foregroundDecoration: pill
              ? null
              : m.wellEdge({if (lit > 0.5) WidgetState.hovered}),
          child: Row(
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              glyph.LumitIcon(
                LumitIcons.search,
                size: 12,
                colour: Color.lerp(t.textMuted, t.textPrimary, lit),
              ),
              if (width >= 60) ...[
              const SizedBox(width: 6),
              Expanded(
                child: Text(
                  l10n.commandBoxHint,
                  style: t.body.copyWith(color: t.textMuted),
                  maxLines: 1,
                  overflow: TextOverflow.clip,
                ),
              ),
              if (chord case final chord? when width >= 200)
                Text(chord,
                    textDirection: TextDirection.ltr,
                    style: t.kicker.copyWith(color: t.textDisabled)),
              ],
            ],
          ),
          ),
        ),
      ),
    );
  }
}

enum _TopLine { drag, lead, centre, strip, fold }

class _TopLineLayout extends MultiChildLayoutDelegate {
  final bool rtl;
  final bool fill;
  final double end;
  final (double, double)? clear;
  final double grab;
  final ToolsState tools;
  _TopLineLayout(
      {required this.rtl,
      required this.fill,
      required this.end,
      required this.grab,
      required this.tools,
      this.clear})
      : super(relayout: tools);

  @override
  void performLayout(Size size) {
    void place(Object id, Size child, double x) => positionChild(
        id,
        Offset(rtl ? size.width - x - child.width : x,
            (size.height - child.height) / 2));
    final high = size.height;
    final w = size.width;
    final span = switch (clear) {
      null => null,
      (final a, final b) => rtl ? (w - b, w - a) : (a, b),
    };
    bool meets(double from, double to) =>
        span != null && span.$1 < to && span.$2 > from;
    final sizes = {
      for (final mark in lineMarksKept.where(hasChild))
        mark: layoutChild(mark, BoxConstraints(maxHeight: high)),
    };
    Map<LineMark, Size> pick(double lead, double held) {
      var room = w - lead - grab - end - held;
      if (span != null) room = math.min(room, w - span.$2 - 4 - end - held);
      final shown = <LineMark, Size>{};
      for (final MapEntry(key: mark, value: child) in sizes.entries) {
        final alone = mark == LineMark.profile ? shown[LineMark.update] : null;
        final need = child.width - (alone?.width ?? 0);
        if (need > room) continue;
        room -= need;
        shown[mark] = child;
        if (alone != null) shown.remove(LineMark.update);
      }
      return shown;
    }

    (double, double) band(double lead, [double held = 0]) {
      final start =
          pick(lead, held).values.fold(w - end, (x, s) => x - s.width);
      var from = math.min(start, lead + grab);
      var to = start;
      if (span != null && meets(from, to)) {
        (from, to) = span.$1 - from >= to - span.$2
            ? (from, math.max(from, span.$1))
            : (math.min(to, span.$2), to);
      }
      return (from, to);
    }

    Size? natural(_TopLine id) =>
        fill ? layoutChild(id, BoxConstraints(maxHeight: high)) : null;
    final strip = natural(_TopLine.strip);
    final fold = natural(_TopLine.fold);
    double across(double lead) {
      final (from, to) = band(lead);
      return to - from;
    }

    final cap = span == null ? w : math.max(0.0, span.$1 - 4);
    final half =
        math.min(fill ? (w - end) / 2 : math.max(0.0, w - end - grab), cap);
    var leadRoom = half;
    if (strip != null && strip.width + 16 > across(half)) {
      final options = toolOptionsFor(tools.tool) == ToolOptions.none ? 16 : 96;
      final spare = across(half) - fold!.width - options;
      leadRoom = math.min(math.min(cap, half + math.max(0.0, spare)),
          math.max(0.0, w - end - grab - fold.width));
    }
    final lead = layoutChild(
        _TopLine.lead, BoxConstraints.loose(Size(leadRoom, high)));
    final folded = strip != null && strip.width + 16 > across(lead.width);
    final held = folded ? fold!.width : 0.0;
    final shown = pick(lead.width, held);
    var start = w - end;
    for (final mark in LineMark.values.reversed) {
      if (shown[mark] case final child?) {
        place(mark, child, start -= child.width);
      } else if (sizes[mark] case final child?) {
        place(mark, child, -child.width - w);
      }
    }
    final gap = math.max(0.0, start - lead.width);
    place(_TopLine.lead, lead, 0);
    place(
        _TopLine.drag,
        layoutChild(_TopLine.drag, BoxConstraints.tight(Size(gap, high))),
        lead.width);
    if (strip != null && fold != null) {
      final (from, to) = band(lead.width, held);
      final (ws, off) = folded ? (fold, strip) : (strip, fold);
      place(folded ? _TopLine.strip : _TopLine.fold, off, -off.width - w);
      place(folded ? _TopLine.fold : _TopLine.strip, ws, to - ws.width);
      final rest = to - ws.width - from;
      final centre = layoutChild(_TopLine.centre,
          BoxConstraints.tight(Size(math.max(48.0, rest), high)));
      place(_TopLine.centre, centre, rest < 48 ? -centre.width - w : from);
      return;
    }
    final from = lead.width + grab;
    final centre = layoutChild(_TopLine.centre,
        BoxConstraints.loose(Size(math.max(80, start - from - 16), high)));
    var x = ((w - centre.width) / 2)
        .clamp(lead.width + 8,
            math.max(lead.width + 8, start - 8 - centre.width))
        .toDouble();
    if (x - lead.width < grab && start - x - centre.width < grab) x = from + 8;
    place(
        _TopLine.centre,
        centre,
        start - from < 96 || meets(x, x + centre.width)
            ? -centre.width - w
            : x);
  }

  @override
  bool shouldRelayout(_TopLineLayout old) =>
      old.rtl != rtl ||
      old.fill != fill ||
      old.end != end ||
      old.grab != grab ||
      old.tools != tools ||
      old.clear != clear;
}

class LumitMenuBarFrb extends StatelessWidget {
  final LumitState app;

  /// File-picker seams. Defaulted to the real dialogues; a test injects its own,
  /// because a plugin channel cannot open in a widget test.
  final Future<String?> Function()? openPicker;
  final Future<String?> Function()? savePicker;
  final Future<List<String>> Function()? footagePicker;

  final Future<String?> Function()? aeProjectPicker;

  const LumitMenuBarFrb({
    super.key,
    required this.app,
    this.openPicker,
    this.savePicker,
    this.footagePicker,
    this.aeProjectPicker,
  });

  @override
  Widget build(BuildContext context) {
    // macOS puts menus in the system bar, not in the window, and they are
    // read on other terms there: see [_SystemMenuBar].
    // Half this bar's enablement is about the *selection* — the Effect menu,
    // Delete, Duplicate, Pre-compose, Retime — and the selection lives in a
    // ValueNotifier that does not notify the shell state. Without this the bar
    // would keep whatever selection it was last built with, and every one of
    // those rows would be greyed out with a layer plainly selected.
    // The updater is not watched here: the Help menu's live row listens for
    // itself (see [_MenuList]), so download progress never rebuilds the whole
    // bar.
    final ui = context.read<LumitUiState>();
    final line = ValueListenableBuilder<List<LayerReference>>(
      valueListenable: ui.selectedLayers,
      builder: (context, _, __) => ValueListenableBuilder<MacChrome?>(
        valueListenable: macChrome,
        builder: (context, _, __) => _bar(context),
      ),
    );
    if (defaultTargetPlatform == TargetPlatform.macOS) {
      return _SystemMenuBar(bar: this, child: line);
    }
    return line;
  }

  List<MenuSection> _menus(BuildContext context) => lumitMenus(
        context,
        app,
        openPicker: openPicker,
        savePicker: savePicker,
        footagePicker: footagePicker,
        aeProjectPicker: aeProjectPicker,
        palette: () => _palette(context),
      );

  Widget _bar(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final mac = macTopLine;
    final menus = mac != null ? const <MenuSection>[] : _menus(context);
    final ui = context.read<LumitUiState>();
    // Nine menu names do not fit a narrow window, and a menu you cannot
    // reach is worse than one you have to scroll to, so the bar scrolls
    // sideways rather than clipping its last headings away.
    final hotkeys = [
          // Nothing to look at: it is here so `Ctrl+Shift+P` opens the same
          // palette this bar builds, rather than the shell building a second
          // one from a list that would drift out of step with these menus.
          _RequestHotkey(
            requests: ui.paletteRequest,
            onRequested: () => _palette(context),
          ),
          // The same, for Ctrl+Space: the console's effects and comps come
          // from this file for the same reason the palette's commands do.
          _RequestHotkey(
            requests: ui.consoleRequest,
            onRequested: () => _console(context),
          ),
    ];
    final headings = SingleChildScrollView(
      scrollDirection: Axis.horizontal,
      child: Row(
        children: [
          const SizedBox(width: 4),
          for (final menu in menus)
            _MenuButton(title: menu.title, items: menu.items),
          ...hotkeys,
        ],
      ),
    );
    // Lantern's band stands in the room with no hairline; Studio keeps its
    // band of chrome.
    final roomed = t.tokens.roomed;
    final onRail =
        ui.workspace.interface.toolBarPosition == ToolBarPosition.left;
    final scale = effectiveUiScale(ui.workspace.interface.uiScale);
    final top = (mac?.top ?? 0) / scale;
    final left = mac == null ? 0.0 : math.max(8.0, mac.left / scale);
    final right = mac == null ? 0.0 : mac.right / scale + 4;
    if (mac != null) tellMacLine(t.density.menuBar * scale);
    // Named, so a style can dress the menu bar's buttons apart from others.
    return StylePart(name: 'menubar', child: Container(
      height: t.density.menuBar + top,
      padding: EdgeInsets.only(top: top, left: left, right: right),
      // **Load-bearing.** The scroll view above shrink-wraps to the width of
      // its Row, so without this the bar is only as wide as its nine headings
      // — and the Column above it, centring by default, puts that stub in the
      // middle of the window with the backdrop showing either side. The bar is
      // chrome: it spans the window, one colour, headings from the left edge.
      width: double.infinity,
      // The same hairline the toolbar draws under itself, so the two bars read
      // as two bands of chrome rather than one 52px slab of surface2.
      decoration: BoxDecoration(
        color: roomed ? t.m.ground : t.m.panel,
        border: roomed ? null : Border(bottom: BorderSide(color: t.m.line)),
      ),
      // With the tools on the rail this line also carries the tool options
      // and the workspace strip. The headings take up to half the line, the
      // workspaces end at the edge and the options take what is left between.
      // Where the strip does not fit whole it folds into one name, and the
      // headings take the room it gave up, so they scroll only once even
      // that is too little.
      //
      // Where the window has no title bar this line is also that: the mark
      // stands where a title bar's icon would, it and the empty stretch
      // after the headings move the window, and the end is left clear for
      // the window's buttons (window_frame.dart).
      child: LayoutBuilder(
        builder: (context, c) {
          final room = c.maxWidth - (onRail ? 600 : 0);
          final rtl = Directionality.of(context) == TextDirection.rtl;
          final notch = switch (mac?.notch) {
            null => null,
            (final a, final b) => (a / scale - left, b / scale - left),
          };
          final side = switch (notch) {
            null => c.maxWidth * (onRail ? 0.35 : 0.6),
            (final a, final b) => rtl ? c.maxWidth - b : a,
          };
          final far = switch (notch) {
            null => c.maxWidth * 0.4,
            (final a, final b) => rtl ? a : c.maxWidth - b,
          };
          final boxWidth = !ui.workspace.interface.commandBox
              ? 0.0
              : mac == null
                  ? room < (onRail ? 400 : 1000)
                      ? 0.0
                      : room >= (onRail ? 1500 : 1400)
                          ? 220.0
                          : onRail
                              ? 28.0
                              : 140.0
                  : onRail
                      ? side >= 420
                          ? 28.0
                          : 0.0
                      : side >= 600
                          ? 220.0
                          : side >= 460
                              ? 140.0
                              : side >= 360
                                  ? 28.0
                                  : 0.0;
          final box = [
            const SizedBox(width: 6),
            // Watching the keymap, so a rebind shows here as it lands.
            ListenableBuilder(
              listenable: ui.keymap,
              builder: (context, _) => _CommandBox(
                chord: ui.keymap.chordFor('palette.open'),
                width: boxWidth,
                onPressed: () => _palette(context),
              ),
            ),
          ];
          return CustomMultiChildLayout(
            delegate: _TopLineLayout(
                rtl: rtl,
                fill: onRail,
                end: windowButtonsWidth,
                grab: windowFrameDrawn || mac != null ? 48 : 0,
                tools: ui.tools,
                clear: notch),
            children: [
              LayoutId(id: _TopLine.drag, child: const WindowDragArea()),
              LayoutId(
                id: _TopLine.lead,
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: mac != null
                      ? [
                          ...hotkeys,
                          if (boxWidth > 0) ...box,
                          if (side >= (onRail ? 640 : 460)) ...[
                            const SizedBox(width: 8),
                            const Flexible(
                                child: ProjectMark(
                                    maxWidth: 200, wrap: LineBubble.new)),
                          ],
                        ]
                      : [
                    if (windowFrameDrawn)
                      const WindowDragArea(
                        child: Padding(
                          padding:
                              EdgeInsetsDirectional.only(start: 10, end: 4),
                          child: Center(
                              widthFactor: 1, child: LumitMark(size: 16)),
                        ),
                      ),
                    Flexible(child: headings),
                    // The command box after the menus, unless the person has
                    // switched it off or the window is too narrow to hold
                    // the menus and the box at once (the chord still opens
                    // the palette).
                    if (boxWidth > 0) ...box,
                    if (onRail && room >= 1600) ...[
                      const SizedBox(width: 8),
                      const Flexible(
                          child: ProjectMark(
                              maxWidth: 140, wrap: LineBubble.new)),
                    ],
                  ],
                ),
              ),
              LayoutId(
                id: _TopLine.centre,
                child: onRail
                    ? const LumitTopLineToolsFrb()
                    : mac != null
                        ? const SizedBox.shrink()
                        : const ProjectMark(
                            maxWidth: 360, wrap: LineBubble.new),
              ),
              if (onRail) ...[
                LayoutId(
                    id: _TopLine.strip,
                    child: const LumitTopLineWorkspacesFrb()),
                LayoutId(
                    id: _TopLine.fold,
                    child: const LumitTopLineWorkspacesFrb(folded: true)),
              ],
              ...lineMarks(context,
                  account: c.maxWidth >= (mac != null ? 600 : 700),
                  cache: mac != null
                      ? far >= 300
                          ? 2
                          : onRail && far < 260
                              ? 0
                              : 1
                      : room >= (onRail ? 800 : 1220)
                          ? 2
                          : onRail && room < 400
                              ? 0
                              : 1),
            ],
          );
        },
      ),
    ));
  }

  /// The palette finds everything from one box: every menu command, and the
  /// compositions, layers, effects, panels and settings, each under its own
  /// badge.
  ///
  /// The commands are not a list of their own. They are the menu bar's tree,
  /// walked, so a command the menus gain is in the palette the same day and
  /// runs the same closure its menu row runs. A row teaches whatever chord the
  /// keymap gives its action, the same lookup the menus do. A row the menus
  /// show disabled is listed greyed, after the rest, so a search for it says
  /// it is there.
  Future<void> _palette(BuildContext context) async {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final keymap = ui.keymap;
    final workspace = ui.workspace;
    final commands = <PaletteCommand>[];

    void walk(String path, List<MenuEntry> rows) {
      for (final raw in rows) {
        final row = raw.current;
        // The palette's own row, never offered from inside it.
        if (row.isDivider ||
            row.todo ||
            row.action == 'palette.open' ||
            row is PickListEntry) {
          continue;
        }
        final label = '$path$palettePathSeparator${row.text}';
        if (row.children case final children?) {
          if (row.enabled) walk(label, children);
          continue;
        }
        final chord = row.action == null ? null : keymap.chordFor(row.action!);
        commands.add(PaletteCommand(
          label: label,
          category: l10n.paletteCommand,
          shortcut: chord,
          ticked: row.checked ?? false,
          disabled: row.enabled ? null : (chord ?? ''),
          pro: row.pro,
          run: () {
            if (row.action case final action? when row.onPressed != null) {
              ui.usage.count('command', action);
            }
            row.onPressed?.call();
          },
        ));
      }
    }

    // Built without the palette's own opener, so the row that opens the
    // palette is disabled here and is not offered from inside it.
    final menus = lumitMenus(
      context,
      app,
      openPicker: openPicker,
      savePicker: savePicker,
      footagePicker: footagePicker,
      aeProjectPicker: aeProjectPicker,
    );
    for (final menu in menus) {
      // The Effect menu is the effect rows further down, which are kept when
      // no layer is selected so they can say why they are greyed.
      if (menu.title != l10n.menuEffect) {
        walk(menu.title, menu.items());
      } else {
        walk(menu.title, [
          for (final row in menu.items())
            if (row.children == null) row,
        ]);
      }
    }

    // Each kind of thing wears its mark, so a comp is told from an effect
    // before the badge is read.
    final t = ThemeScope.of(context).theme;
    Widget mark(LumitIcon icon) =>
        lumitIcon(icon, size: iconSize, color: t.textMuted);
    Widget glyphMark(String icon) =>
        glyph.LumitIcon(icon, size: iconSize, colour: t.textMuted);
    for (final (comp, name) in app.comps()) {
      commands.add(PaletteCommand(
        label: name,
        category: l10n.paletteComps,
        icon: mark(LumitIcon.comp),
        run: () => ui.setSelectedComp(comp),
      ));
    }
    for (final entry in ui.model.layers) {
      commands.add(PaletteCommand(
        label: entry.info.name,
        category: l10n.paletteLayer,
        icon: mark(iconForKind(entry.info.kind)),
        run: () => ui.setSelection([entry.layer]),
      ));
    }
    // Every effect: Enter applies it to the selected layers, as the Effect
    // menu does. With no layer selected the rows stay, greyed, and say what
    // they are waiting for.
    final layers = ui.selectedLayers.value;
    for (final effect in listEffects()) {
      commands.add(PaletteCommand(
        label: engineLabel(effect.label),
        category: l10n.menuEffect,
        icon: mark(LumitIcon.fx),
        disabled: layers.isEmpty ? l10n.paletteNeedsLayer : null,
        otherNames: effect.otherNames,
        run: () => addEffectToLayers(app, ui, layers, effect.name),
      ));
    }
    // Every panel: Enter shows it if it was closed, fronts it in its group
    // and points the keyboard at it, which is what cycling to it does.
    for (final extension in ui.extensions.panels) {
      commands.add(PaletteCommand(
        label: extension.name,
        category: l10n.palettePanels,
        icon: glyphMark(LumitIcons.grid),
        run: () {
          if (!ui.extensionShown(extension.id)) {
            ui.toggleExtension(extension.id);
            return;
          }
          final pane = ui.extensions.pane(extension.id);
          activatePanelTab(ui.split, pane.panel, pane: pane);
          ui.activePane.value = pane;
          ui.panelsChanged();
        },
      ));
    }
    for (final panel in Panel.values) {
      if (panel == Panel.extension ||
          (panel == Panel.debug && !panelVisible(ui.split, panel))) {
        continue;
      }
      commands.add(PaletteCommand(
        label: panel.title,
        category: l10n.palettePanels,
        icon: glyphMark(LumitIcons.grid),
        run: () {
          setPanelVisible(ui.split, panel, true);
          activatePanelTab(ui.split, panel);
          ui.activePane.value = panel.pane();
          ui.panelsChanged();
        },
      ));
    }
    for (final page in SettingsPage.shown) {
      final path = '${l10n.settingsTitle}$palettePathSeparator${page.label}';
      commands.add(PaletteCommand(
        label: path,
        category: l10n.paletteSetting,
        icon: glyphMark(LumitIcons.settings),
        run: () => showSettingsWindowFrb(context, initialPage: page),
      ));
      for (final row in settingsRowNames(page, ui)) {
        commands.add(PaletteCommand(
          label: '$path$palettePathSeparator$row',
          category: l10n.paletteSetting,
          icon: glyphMark(LumitIcons.settings),
          run: () =>
              showSettingsWindowFrb(context, initialPage: page, row: row),
        ));
      }
    }

    await showCommandPaletteFrb(
      context: context,
      recent: workspace.paletteRecents,
      onRun: workspace.noteCommandRun,
      commands: commands,
    );
  }

  /// The Ctrl+Space console. Its two halves are built here beside the menus
  /// for the same reason the palette's list is: the effects it applies and the
  /// comps it fronts must be the ones the menus mean.
  Future<void> _console(BuildContext context) async {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // With the graph focused, the console is the graph's own add surface: the
    // panel opens the same popover wearing the canvas's list, where a chosen
    // box lands on the graph, and this one, which applies to the selected
    // layer, stands down.
    if (ui.consoleClaim?.call() ?? false) return;
    final comp = ui.selectedComp;

    void applyEffect(String name) {
      // The primary layer only: the ring is aimed at one layer.
      final layer = ui.selectedLayer.value;
      if (layer == null) return;
      ui.addEffect(layer, name, onPickedClip: true);
      app.notifyDocumentChanged();
    }

    Future<void> applyPreset(BridgePresetInfo preset) async {
      final layer = ui.selectedLayer.value;
      if (layer == null) return;
      final pick = ui.cutClip.value;
      await EffectDragData.preset(preset.path, preset.name).landOn(layer,
          clip: pick?.layer.internallayerId == layer.internallayerId
              ? pick?.clip
              : null,
          atFrame: ui.playheadFrame.value);
      app.notifyDocumentChanged();
    }

    // A node graph applies to a layer as the Node graph effect
    // (docs/impl/node-graph-comp.md §4.4), so every one in the project is a row
    // here. Which comps are graphs is asked once as the console opens, off the
    // cached comp list, because opening it is a gesture.
    final graphIds = <UuidValue>{};
    final graphs = <(CompositionReference, String)>[];
    for (final (each, name) in app.comps()) {
      try {
        if (!each.isNodeGraph()) continue;
      } catch (_) {
        // The comp has gone since the list was cached; it simply is not
        // offered.
        continue;
      }
      graphIds.add(each.internalid);
      // Never the fronted comp: the selected layers live in it, and a comp
      // applied to a layer of its own is the loop the engine refuses.
      if (comp != null && each.internalid == comp.internalid) continue;
      graphs.add((each, name));
    }

    void applyGraph(CompositionReference graph) {
      final layer = ui.selectedLayer.value;
      if (layer == null) return;
      try {
        layer.addNodeGraphEffect(graph: graph);
      } catch (_) {
        // Refused for this layer, whose own comp is the graph.
      }
      app.notifyDocumentChanged();
    }

    await showFxConsoleFrb(
      context: context,
      // The popover opens on the mouse: the shell records where the pointer
      // last was, because the key event itself has no position.
      anchor: lastKnownPointerPosition,
      model: FxConsoleModel(
        keyHint: ui.keymap.chordFor('console.open'),
        onSnapshot: comp == null ? null : () => saveSnapshotFrb(app, ui),
        entries: [
          // The saved presets lead, so their kicker sits first in the strip
          // however many plugin categories follow.
          for (final preset in listPresets())
            FxConsoleEntry(
              label: preset.name,
              kind: FxConsoleKind.effect,
              group: l10n.fxConsolePresets,
              run: () => applyPreset(preset),
              favourite:
                  ui.workspace.isFavouriteEffect('preset:${preset.name}'),
              onFavourite: () =>
                  ui.workspace.toggleFavouriteEffect('preset:${preset.name}'),
              onRename: isOwnPreset(preset)
                  ? () => renamePreset(context, ui, preset)
                  : null,
              onReveal: () => revealInFolder(path: preset.path),
              onDelete: isOwnPreset(preset)
                  ? () => deletePreset(context, ui, preset)
                  : null,
              moveTo: isOwnPreset(preset)
                  ? (closeMenu) => presetMoveToRow(
                        preset: preset,
                        groups: listPresetGroups(),
                        closeParent: closeMenu,
                        onMove: (group) {
                          try {
                            movePreset(path: preset.path, group: group);
                          } catch (_) {
                            app.postNotice(l10n.libraryNotMoved(preset.name),
                                error: true);
                          }
                          ui.presetsChanged.value++;
                        },
                      )
                  : null,
            ),
          for (final effect in listEffects())
            FxConsoleEntry(
              label: engineLabel(effect.label),
              kind: FxConsoleKind.effect,
              group: effectHeading(effect),
              run: () => applyEffect(effect.name),
              favourite: ui.workspace.isFavouriteEffect(effect.name),
              onFavourite: () =>
                  ui.workspace.toggleFavouriteEffect(effect.name),
              manual: effectManualUrl(
                name: effect.name,
                category: effect.category,
                label: effect.label,
                namespace: effect.namespace,
              ),
            ),
          for (final (each, name) in graphs)
            FxConsoleEntry(
              label: name,
              kind: FxConsoleKind.effect,
              group: l10n.fxConsoleNodeGraphs,
              run: () => applyGraph(each),
            ),
          // Then the comps. A node graph is offered above instead, applied
          // rather than fronted, for the reason the canvas's console offers
          // one as a nested box rather than a Read: one word, one answer.
          for (final (each, name) in app.comps())
            if (!graphIds.contains(each.internalid))
              FxConsoleEntry(
                label: name,
                kind: FxConsoleKind.composition,
                run: () => ui.setSelectedComp(each),
              ),
        ],
      ),
    );
  }
}

/// Every menu, in bar order. Pure construction: it reads the document and the
/// shell state and hands back rows, so the two renderers below (and a test)
/// all see exactly the same bar.
List<MenuSection> lumitMenus(
  BuildContext context,
  LumitState app, {
  Future<String?> Function()? openPicker,
  Future<String?> Function()? savePicker,
  Future<List<String>> Function()? footagePicker,
  Future<String?> Function()? aeProjectPicker,
  VoidCallback? palette,
}) {
  final ui = context.read<LumitUiState>();
  final project = app.project;
  // Null while no project is loaded, so every document item is disabled rather
  // than throwing when pressed. A *dead* reference gets the same answer:
  // openProject clears the engine's registry before _adopt lands the new
  // reference, so a rebuild inside that window holds a project every call
  // refuses. One build with the rows disabled; the adopt notification
  // rebuilds with the live one.
  BridgeHistory? history;
  String? projectPath;
  try {
    history = project?.history();
    projectPath = project?.path();
  } catch (_) {}
  final comp = ui.selectedComp;
  final layer = ui.selectedLayer.value;
  final layers = ui.selectedLayers.value;

  /// Wrap a composition action: null (so the item greys out) when no
  /// composition is fronted, else the action followed by a redraw.
  VoidCallback? onComp(void Function(CompositionReference) run) {
    if (comp == null) return null;
    return () {
      run(comp);
      app.notifyDocumentChanged();
    };
  }

  /// Where a new layer goes, read at the moment the row is pressed so it
  /// follows the selection rather than whatever it was when the menu opened.
  int? row(CompositionReference c) => newLayerRow(ui, c);

  MenuEntry newRow(String label, String action) => MenuEntry(
      label, onComp((c) => newLayerFrb(context, ui, c, action)),
      action: action);

  /// The same, for a command that acts on the selected *layer* — greyed out
  /// with nothing selected rather than offered and inert.
  VoidCallback? onLayer(void Function(LayerReference) run) {
    if (layer == null) return null;
    return () => run(layer);
  }

  /// Whether a row for Lumit Pro wears its badge: to an account that has
  /// not got it. Read as the menu opens.
  ProFeature? badge(ProFeature feature) => ui.account.pro ? null : feature;
  VoidCallback? gated(ProFeature feature, VoidCallback? run) =>
      proGated(ui, feature)
          ? () => unawaited(showProWindow(context, focus: feature))
          : run;

  return [
    (
      title: l10n.menuFile,
      items: () => [
            MenuEntry(l10n.menuNew, app.newProject, action: 'file.new'),
            MenuEntry(l10n.menuOpenProject,
                () => openProjectFrb(app, picker: openPicker),
                action: 'file.open'),
            MenuEntry.submenu(l10n.menuOpenRecent, [
              if (ui.workspace.recentProjects.isEmpty)
                MenuEntry(l10n.menuNothingYet, null)
              else ...[
                for (final path in ui.workspace.recentProjects)
                  MenuEntry(projectDisplayName(path),
                      () => app.openOrStay(path),
                      tip: kIsWeb ? null : path),
                MenuEntry.divider(),
                MenuEntry(l10n.menuClearRecentProjects,
                    ui.workspace.clearRecentProjects),
              ],
            ]),
            if (!kIsWeb)
              MenuEntry(l10n.backupMenuOpen, () => showBackups(context),
                  pro: badge(ProFeature.backup)),
            MenuEntry.divider(),
            // Closing a project puts an empty one in its place, because the shell
            // always has a document: the engine's `close` is what `newProject`
            // already does to the one it replaces, so this is the same road the
            // application takes at launch, walked deliberately.
            MenuEntry(
                l10n.menuCloseProject,
                project == null ? null : () => app.newProject(blank: true)),
            // Save is only meaningful once there is a project; without a path it
            // behaves as Save as, which is what the engine's empty-path refusal
            // makes us handle explicitly.
            MenuEntry(
                l10n.menuSave,
                project == null
                    ? null
                    : () => saveProjectFrb(app, ui, picker: savePicker),
                action: 'file.save'),
            MenuEntry(
                l10n.menuSaveAs,
                project == null
                    ? null
                    : () => saveProjectFrb(app, ui,
                        forcePicker: true, picker: savePicker),
                action: 'file.save.as'),
            MenuEntry(
                l10n.menuRevertToSaved,
                projectPath == null || !_dirty(project)
                    ? null
                    : () => revertToSavedFrb(context, app, projectPath!)),
            // Save, and name the version the save makes. Greyed for a
            // project whose saves are not sent, which has no version to name.
            if (!kIsWeb)
              MenuEntry(
                  l10n.backupMenuSaveVersion,
                  gated(
                      ProFeature.backup,
                      project == null || (ui.account.pro && !ui.backup.sends)
                          ? null
                          : () => saveVersionFrb(context, app, ui,
                              picker: savePicker)),
                  action: 'file.save.version',
                  pro: badge(ProFeature.backup)),
            // The footage inside the `.lum`, so the one file can be handed to
            // somebody else. Read as the menu opens: a pack is a save, and
            // nothing else tells the bar that one has happened.
            MenuEntry.submenu(l10n.menuPackedProject, [
              MenuEntry.toggle(
                  l10n.menuPackAutomatically,
                  project == null
                      ? null
                      : () {
                          final on = _packState(project)?.autoPack ?? false;
                          project.setAutoPack(autoPack: !on);
                          app.notifyDocumentChanged();
                        },
                  checked: () => _packState(project)?.autoPack ?? false),
              MenuEntry(
                  l10n.menuPackProject,
                  (_packState(project)?.footage ?? 0) == 0
                      ? null
                      : () => saveProjectFrb(app, ui,
                          picker: savePicker, pack: true)),
              MenuEntry(
                  l10n.menuUnpackProject,
                  (_packState(project)?.packed ?? 0) == 0
                      ? null
                      : () => unpackProjectFrb(app, ui)),
            ]),
            MenuEntry.divider(),
            // Import footage stands in the menu proper (owner, 2026-08-25,
            // superseding the one-Import-home grouping of 2026-08-21): it is the
            // everyday act, and a submenu hop for it earned its promotion.
            MenuEntry(
                l10n.menuImportFootage,
                project == null
                    ? null
                    : () =>
                        importFootageFrb(context, app, picker: footagePicker),
                action: 'file.import'),
            MenuEntry.submenu(l10n.menuImportMenu, [
              MenuEntry(
                  l10n.menuImportFromFolder,
                  project == null
                      ? null
                      : () async {
                          final folder = await pickFolder();
                          if (folder != null) {
                            await importDroppedPaths(app, [folder]);
                          }
                        }),
              MenuEntry(
                  l10n.menuImportCaptions,
                  comp == null
                      ? null
                      : () => unawaited(importCaptionsFrb(context))),
              // The After Effects route. The Bridge-bundle entry is gone
              // (owner, repeatedly): the bundle format itself remains
              // supported for anything that already produced one, just not
              // offered here. Not gated on a project: an import *replaces*
              // whatever is loaded, the way opening a `.lum` does, so it is
              // offered with none.
              MenuEntry(
                  l10n.menuImportAe,
                  () => importAeBundleFrb(context, app,
                      picker: aeProjectPicker ?? pickAeProject)),
            ]),
            MenuEntry(
                l10n.menuImportBlender,
                project == null
                    ? null
                    : () => unawaited(importBlenderFrb(context, app))),
            MenuEntry(
                l10n.menuExport, comp == null ? null : () => exportFrb(context),
                action: 'file.export'),
            MenuEntry.submenu(l10n.menuExportAs, [
              MenuEntry(l10n.menuExportVector,
                  comp == null ? null : () => showVectorExportFrb(context),
                  action: 'file.export.vector'),
              if (!kIsWeb)
                MenuEntry(
                    l10n.menuExportRemote,
                    gated(ProFeature.remoteExport,
                        comp == null ? null : () => exportRemoteFrb(context)),
                    action: 'export.remote',
                    pro: badge(ProFeature.remoteExport)),
            ]),
            MenuEntry.submenu(l10n.menuScripts, scriptRows(context, app, ui)),
            // Sharing this project and joining somebody else's, and exports
            // sent out for comments. A page sends nothing.
            if (!kIsWeb) ...[
              MenuEntry.divider(),
              MenuEntry(
                  l10n.menuSharedProject, () => showShareFrb(context, app)),
              MenuEntry(l10n.menuReviewLinks, () => showReviewLinks(context),
                  pro: badge(ProFeature.previews)),
              if (portfolioOffered(ui.account))
                MenuEntry(l10n.menuPortfolio, () => showPortfolio(context),
                    action: 'portfolio.open',
                    pro: badge(ProFeature.portfolio)),
            ],
            MenuEntry.divider(),
            // The project's own settings, kept apart from Settings because Settings
            // is this machine's and these travel in the `.lum`.
            MenuEntry(
                l10n.menuProjectSettings,
                project == null
                    ? null
                    : () => showProjectSettingsFrb(context, project),
                action: 'project.settings'),
            MenuEntry.divider(),
            // Not in the specified list, and kept: recovering work beside a project
            // is the one command whose absence costs a day's work.
            MenuEntry(l10n.menuRecover,
                projectPath == null ? null : () => _recover(context, app)),
            if (!kIsWeb)
              MenuEntry(
                  l10n.backupMenuHistory,
                  gated(ProFeature.backup,
                      project == null ? null : () => showProjectHistory(context)),
                  pro: badge(ProFeature.backup)),
          ]
    ),
    (
      title: l10n.menuEdit,
      items: () {
        // Undo and Redo name the step they would take. Read as the menu
        // opens, like the pack state above, so the bar's own rebuilds cost
        // nothing for it.
        final steps = _historySteps(project);
        final memory =
            cacheStats().usedBytes > 0 || vramCacheStats().usedBytes > 0;
        final disk = diskCacheStats().usedBytes > 0;
        return [
            MenuEntry(
                steps.undo == null
                    ? l10n.menuUndo
                    : l10n.menuUndoStep(steps.undo!),
                (history?.canUndo ?? false) ? app.undo : null,
                action: 'edit.undo'),
            MenuEntry(
                steps.redo == null
                    ? l10n.menuRedo
                    : l10n.menuRedoStep(steps.redo!),
                (history?.canRedo ?? false) ? app.redo : null,
                action: 'edit.redo'),
            MenuEntry(l10n.menuHistory,
                project == null ? null : () => showHistoryFrb(context, app)),
            // What the cache meter's and the History window's right-clicks
            // clear, where the palette finds them too. The disk and the undo
            // history ask first.
            MenuEntry.submenu(l10n.menuClear, [
              MenuEntry(
                  l10n.menuClearMemoryCache,
                  memory
                      ? () {
                          clearCache();
                          clearVramCache();
                        }
                      : null),
              MenuEntry(l10n.menuClearDiskCache,
                  disk ? () => confirmClearDiskCache(context) : null),
              MenuEntry(
                  l10n.menuClearAllCaches,
                  memory || disk
                      ? () {
                          clearCache();
                          clearVramCache();
                          if (disk) confirmClearDiskCache(context);
                        }
                      : null),
              MenuEntry.divider(),
              MenuEntry(
                  l10n.menuClearUndoHistory,
                  (history?.canUndo ?? false) || (history?.canRedo ?? false)
                      ? () => clearHistoryAsking(context, app)
                      : null),
            ]),
            MenuEntry.divider(),
            // Copy takes the finest thing that is selected: the keyframes a panel
            // has claimed, else the picked effects, else the selected layer whole
            // — transform, keyframes, masks, paint, effects and switches — as the
            // document text the engine hands back. Cut is that plus the delete, so
            // the two can never disagree about what "the selection" was.
            MenuEntry(l10n.menuCut,
                _somethingSelected(ui) ? () => cutSelectionFrb(app, ui) : null,
                action: 'edit.cut'),
            MenuEntry(l10n.menuCopy,
                _somethingSelected(ui) ? () => copySelectionFrb(ui) : null,
                action: 'edit.copy'),
            // Paste puts a layer at the playhead — or at the time it was copied
            // from, for the person rebuilding a moment in a second comp (Settings →
            // Interface). An effect always lands with its first keyframe at the
            // playhead, whichever way that setting is: what is being placed is an
            // animation rather than a position.
            MenuEntry(
                l10n.menuPaste,
                _pasteAction(app, ui, comp, layer) == null
                    ? null
                    : () => pasteSelectionFrb(app, ui, comp, layer),
                action: 'edit.paste'),
            MenuEntry(
                l10n.delete,
                _somethingSelected(ui) || ui.selectedGroupHeader.value != null
                    ? () {
                        if (ui.deleteClaim?.call() ?? false) return;
                        if (_inLayerGraph(ui)) return;
                        deleteLayersFrb(app, ui, layers);
                      }
                    : null,
                action: 'edit.delete.selection'),
            MenuEntry.divider(),
            // The Grade panel's clipboard, so its chords are taught here too.
            MenuEntry(l10n.gradeCopy,
                canCopyGrade(ui) ? () => copyGrade(ui) : null,
                action: 'grade.copy'),
            MenuEntry(l10n.gradePaste,
                canPasteGrade(ui) ? () => pasteGrade(app, ui) : null,
                action: 'grade.paste'),
            MenuEntry.divider(),
            MenuEntry(
                l10n.menuDuplicate,
                layers.isEmpty && ui.selectedEffects.value.isEmpty && ui.selectedGroupHeader.value == null
                    ? null
                    : () => duplicateSelectionFrb(app, ui),
                action: 'layer.duplicate'),
            MenuEntry(l10n.menuSplitLayer,
                onComp((c) => splitSelectionAtPlayhead(ui, app.project)),
                action: 'layer.split'),
            MenuEntry(l10n.menuSelectAll,
                () {
                  if (!ui.requestSelectAll() && comp != null) {
                    ui.setSelection(comp.getLayers());
                  }
                },
                action: 'edit.select.all'),
            MenuEntry(l10n.menuDeselectAll, ui.clearSelection,
                action: 'edit.deselect.all'),
            MenuEntry.divider(),
            // Windows and Linux keep Preferences under Edit, which is where every
            // application those users know puts it. macOS moves this same row into
            // the application menu (see [platformMenusFor]), which is where every
            // application *those* users know puts it.
            MenuEntry(l10n.menuSettings, () => showSettingsWindowFrb(context),
                action: 'app.settings'),
          ];
      }
    ),
    (
      title: l10n.menuComposition,
      items: () => [
            MenuEntry(l10n.menuNewComposition,
                project == null ? null : () => newCompositionFrb(context, app),
                action: 'comp.new'),
            // Beside it, because the two make the same kind of thing by the
            // same dialogue and differ only in what is inside
            // (docs/impl/node-graph-comp.md §4.4). No chord: the keymap has
            // none to teach.
            MenuEntry(l10n.menuNewNodeGraph,
                project == null ? null : () => app.newNodeGraph(context)),
            MenuEntry(l10n.multicamNew, newMulticamAction(context, ui)),
            MenuEntry.divider(),
            MenuEntry(l10n.compositionSettingsEllipsis,
                comp == null ? null : () => compSettingsFrb(context, app),
                action: 'comp.settings'),
            MenuEntry(
                l10n.setCompsEllipsis,
                comp == null
                    ? null
                    : () async {
                        if (await showSetCompsFrb(
                            context: context, comps: [comp])) {
                          app.notifyDocumentChanged();
                        }
                      }),
            MenuEntry(
                l10n.menuDuplicateComposition,
                comp == null
                    ? null
                    : () async {
                        if (await duplicateCompositionFrb(context, comp) !=
                            null) {
                          app.notifyDocumentChanged();
                        }
                      }),
            MenuEntry(l10n.menuFlowchart,
                comp == null ? null : () => openFlowchartFrb(context, ui),
                action: 'comp.flowchart'),
            // Make the comp be the stretch you marked, and the frame be the
            // rectangle you swept. Each is greyed until there is one: a comp with
            // no work area is already its own work area, and with no region there
            // is no rectangle to crop to.
            MenuEntry(l10n.menuTrimCompToWorkArea, trimCompAction(app, ui, comp),
                action: 'comp.trim.workarea'),
            MenuEntry(
                l10n.menuCropCompToRegion,
                comp == null || ui.regionOfInterest == null
                    ? null
                    : () {
                        comp.cropToRegion(region: ui.regionOfInterest!);
                        // The comp *is* the region now, so the region has nothing
                        // left to say; leaving it set would window the new frame
                        // down to a corner of what was just cropped.
                        ui.setRegionOfInterest(null);
                        app.notifyDocumentChanged();
                      }),
            MenuEntry.divider(),
            addToControlsRow(ui),
            MenuEntry.divider(),
            // "Export", never "render", for anything the user sees (glossary §9).
            // Adding to the queue is what the export dialog does, so this opens
            // it rather than queueing something nobody has said where to write.
            MenuEntry(l10n.menuAddToExportQueue,
                comp == null ? null : () => exportFrb(context),
                action: 'export.queue.add'),
            if (!kIsWeb) ...[
              MenuEntry(
                  l10n.menuSendForReview,
                  comp == null
                      ? null
                      : () => showReviewLinks(context, send: comp)),
              MenuEntry(
                  l10n.viewerMenuSaveFrame,
                  comp == null
                      ? null
                      : () => saveCompFrameFrb(context, ui, comp),
                  action: 'comp.frame.save'),
            ],
            MenuEntry.divider(),
            MenuEntry(l10n.menuAddMarkerAtPlayhead,
                onComp((c) => _markerAtPlayhead(ui, c)),
                action: 'marker.add'),
            MenuEntry(l10n.menuPreviousMarker,
                onComp((c) => stepToMarkerFrb(ui, c, back: true)),
                action: 'marker.prev'),
            MenuEntry(l10n.menuNextMarker,
                onComp((c) => stepToMarkerFrb(ui, c, back: false)),
                action: 'marker.next'),
            // Beat detection reads the whole comp's audio and can take seconds, so
            // it runs off-thread behind the same card the Audio panel and the
            // Timeline put up; a comp with nothing sounding in it refuses, and
            // says so on the status line rather than by leaving the Timeline
            // exactly as it was.
            MenuEntry(l10n.menuDetectBeats,
                onComp((c) => detectCompBeats(app, c))),
            MenuEntry(
                l10n.menuClearBeatMarkers, onComp((c) => c.clearBeatMarkers())),
            // The loudness the mix is made for, and the master set to meet it,
            // as the Master strip's menu has them.
            MenuEntry.submenu(l10n.menuAudio, [
              MenuEntry.submenu(l10n.mixerLoudnessTarget, () {
                BridgeLoudnessTarget? target;
                try {
                  target = comp?.loudnessTarget();
                } catch (_) {}
                void set(BridgeLoudnessTarget? to) =>
                    setCompLoudnessTarget(comp!, to, () {});
                return [
                  MenuEntry(l10n.mixerLoudnessTargetOff,
                      onComp((_) => set(null)),
                      checked: target == null),
                  for (final lufs in loudnessPresets)
                    MenuEntry(loudnessTargetLabel(lufs),
                        onComp((_) => set(presetTarget(lufs))),
                        checked: isPreset(target, lufs)),
                  MenuEntry(
                      l10n.mixerLoudnessTargetCustom,
                      onComp((c) => customLoudnessTarget(
                          context, c, app.notifyDocumentChanged))),
                ];
              }()),
              MenuEntry(
                  l10n.mixerNormaliseMix,
                  onComp((c) => normaliseMixCommand(
                      context, app, c, app.notifyDocumentChanged))),
            ]),
          ]
    ),
    (
      title: l10n.menuLayer,
      items: () => [
            // A new layer lands directly above the selected one, and at the
            // top of the stack when nothing is selected ([newLayerFrb]).
            MenuEntry.submenu(l10n.menuNew, [
              newRow(l10n.menuSolidEllipsis, 'layer.new.solid'),
              newRow(l10n.menuText, 'layer.new.text'),
              newRow(l10n.menuCamera, 'layer.new.camera'),
              // One row and the settings window: the kind is chosen there,
              // with everything else about the light.
              newRow(l10n.menuLight, 'layer.new.light.point'),
              MenuEntry.submenu(l10n.menuShape3d, [
                for (final tool in shape3dTools)
                  MenuEntry(tool.label,
                      onComp((c) => addShape3d(ui, c, tool, row: row(c)))),
              ]),
              newRow(l10n.menuParticles, 'layer.new.particles'),
              newRow(l10n.menuSmoke, 'layer.new.smoke'),
              newRow(l10n.menuCloud, 'layer.new.cloud'),
              newRow(l10n.menuAdjustment, 'layer.new.adjustment'),
              newRow(l10n.menuNull, 'layer.new.null'),
              MenuEntry(l10n.groupDefaultName, ui.model.heldIsNodeGraph
                  ? null : onComp((c) => newLayerFrb(context, ui, c, 'layer.new.group'))),
              newRow(l10n.menuCard, 'layer.new.card'),
              newRow(l10n.menuSequence, 'layer.new.sequence'),
              newRow(l10n.menuAudio, 'layer.new.audio'),
              newRow(l10n.menuBus, 'layer.new.bus'),
              MenuEntry(
                  l10n.insertFootage,
                  comp == null
                      ? null
                      : () => insertFootage(context, ui, comp,
                          frame: ui.playheadFrame.value,
                          cut: TemplateUpdates.of(app, ui).lastTimeline ==
                              Panel.cutTimeline,
                          row: row(comp))),
              // The Cut ground's two: five seconds from the playhead. Only
              // where the comp has clips, as beside Text and Solid they read
              // as the same thing twice. Without their chord, which only the
              // Cut timeline hears.
              if (ui.model.layers.any((e) => e.info.clips.isNotEmpty)) ...[
                MenuEntry.divider(),
                MenuEntry(
                    l10n.insertTitle,
                    comp == null
                        ? null
                        : () => insertTitle(context, ui, comp,
                            ui.playheadFrame.value, row(comp))),
                MenuEntry(
                    l10n.insertSolid,
                    comp == null
                        ? null
                        : () => insertSolid(
                            context, comp, ui.playheadFrame.value, row(comp),
                            onDone: app.notifyDocumentChanged)),
              ],
            ]),
            MenuEntry(l10n.menuLayerSettings,
                onLayer((l) => layerSettingsOf(context, app, ui, l)),
                action: 'layer.settings'),
            MenuEntry.divider(),
            MenuEntry.submenu(l10n.menuMask, maskRows(context, app, ui)),
            MenuEntry.submenu(
                l10n.menuMaskAndShapePath, maskAndShapePathRows(app, ui)),
            MenuEntry.submenu(
                l10n.shapeExpandAllCopies, expandAllCopiesRows(app, ui)),
            MenuEntry.submenu(l10n.menuTransform, transformRows(app, ui)),
            ReplaceSourceEntry(() => replaceSourceRows(context, app, ui)),
            // Audio ▸ — what to do with the *sound* of a layer that has some.
            // Detach puts it on a row of its own, muting the picture's row, so it
            // can be cut and ridden in the audio surfaces without the picture
            // coming along. Greyed on a layer that is already nothing but sound; a
            // layer that turns out to make none refuses when pressed and says so
            // in the status line, because the answer costs a probe of the media
            // and a menu cannot wait for one.
            MenuEntry.submenu(l10n.menuAudio, [
              MenuEntry(
                l10n.menuDetachAudio,
                _detachable(layer)
                    ? onLayer((l) async {
                        try {
                          await l.detachAudio();
                          app.notifyDocumentChanged();
                        } catch (_) {
                          app.postNotice(l10n.detachAudioNoSound);
                        }
                      })
                    : null,
              ),
              // A file with several audio streams: each onto a row of its
              // own, and back onto one. Offered on any layer and answered in
              // the status line where there is nothing to do, as Detach is.
              // Which streams a layer plays is chosen on its own right-click
              // menu, which can read the file's streams when it is opened.
              MenuEntry(
                l10n.menuSplitAudioStreams,
                onLayer((l) {
                  var split = false;
                  try {
                    split = l.splitAudioStreams();
                  } catch (_) {}
                  if (split) {
                    app.notifyDocumentChanged();
                  } else {
                    app.postNotice(l10n.audioStreamsNothingToSplit);
                  }
                }),
              ),
              MenuEntry(
                l10n.menuMergeAudioStreams,
                onLayer((l) {
                  var merged = false;
                  try {
                    merged = l.mergeAudioStreams();
                  } catch (_) {}
                  if (merged) {
                    app.notifyDocumentChanged();
                  } else {
                    app.postNotice(l10n.audioStreamsNothingToMerge);
                  }
                }),
              ),
              MenuEntry.divider(),
              // Every selected layer to the level Settings asks for, as the
              // Audio timeline's row does. One that makes no sound is left as
              // it is.
              MenuEntry(
                l10n.audioNormalise,
                comp == null || layers.isEmpty
                    ? null
                    : () => normaliseLayers(
                          app,
                          comp,
                          ui.workspace.normaliseTargetDb,
                          [
                            for (final e in selectedEntries(ui))
                              if (e.info.kind != BridgeLayerKind.bus) e,
                          ],
                          then: app.notifyDocumentChanged,
                        ),
              ),
              // A caption layer from what the layer says. A layer that turns
              // out to make no sound says so in the status line, as Detach does.
              MenuEntry.divider(),
              MenuEntry(l10n.menuCreateCaptions,
                  onLayer((l) => unawaited(createCaptionsFrb(context, l)))),
            ]),
            // The selected layer's Retime. In the menu as well as on the keyboard
            // (a command whose only route is a chord has no route the day
            // something intercepts the chord). The command names what it will do,
            // so a layer that already has one offers to take it away. Greyed out
            // on a Sequence layer: its clips carry the retiming and are ramped in
            // the sequence view, so there is nothing here for the command to
            // switch on. Said with a disabled row rather than an error after the
            // click. One submenu, as on a layer's right-click, so the menu fits
            // a 720 window.
            MenuEntry.submenu(l10n.retime, [
              MenuEntry(
                  _retimeLabel(layer),
                  _retimeable(layer)
                      ? onLayer((l) => app.toggleRetime(l))
                      : null,
                  action: 'layer.retime.enable'),
              MenuEntry(l10n.easingReverse, reverseRow(context, ui)),
              // The frame at the playhead held, on the picked clips or else the
              // selected layers: the chord's own command.
              MenuEntry(l10n.retimeFreeze, freezeRow(context, ui),
                  action: 'layer.retime.hold'),
              MenuEntry(l10n.retimeRamp, rampRow(context, ui),
                  action: 'layer.retime.ramp'),
            ]),
            // In and out of the clip-editing surface, for anyone — the Vegas
            // preference decides what an *import* becomes, never what a layer is
            // allowed to be. Offered here and on a layer's right-click. Coming
            // back out is offered whenever going in is, because a user who tries
            // it has to be able to change their mind.
            MenuEntry(
                _sequenced(layer)
                    ? l10n.menuConvertToFootageLayer
                    : l10n.menuConvertToSequenceLayer,
                _convertible(layer)
                    ? onLayer((l) {
                        try {
                          if (_sequenced(layer)) {
                            l.convertFromSequenced();
                          } else {
                            l.convertToSequenced();
                          }
                          app.notifyDocumentChanged();
                        } catch (_) {
                          // A row of several clips refuses, and says so through the
                          // status line rather than taking the interface down.
                        }
                      })
                    : null),
            flowRow(app, ui),
            threeDRow(app, ui),
            lockRow(app, ui),
            unlockAllRow(app, ui),
            MenuEntry.submenu(l10n.menuArrange, arrangeRows(app, ui)),
            MenuEntry(
                l10n.menuStaggerLayers,
                comp == null ? null : () => showStaggerPanel(ui)),
            transitionMenu(app, comp, selectedEntries(ui)),
            MenuEntry.submenu(l10n.menuMarkers, markerRows(app, ui)),
            MenuEntry.divider(),
            MenuEntry.todo(l10n.menuPreserveTransparency),
            // The two steps sit under the modes they step through, so the
            // menu fits a short window.
            MenuEntry.submenu(l10n.menuBlendingMode, [
              ...blendRows(app, ui),
              MenuEntry.divider(),
              blendStepRow(app, ui, by: 1),
              blendStepRow(app, ui, by: -1),
            ]),
            MenuEntry.submenu(l10n.menuTrackMatte, matteRows(app, ui)),
            MenuEntry.submenu(l10n.menuLayerStyles, styleRows(app, ui)),
            MenuEntry.submenu(l10n.menuGrade, gradeRows(context, app, ui)),
            MenuEntry.divider(),
            MenuEntry.submenu(l10n.menuReveal, revealRows(ui)),
            // Create ▸ — what a layer can be turned *into*, keeping the layer it
            // was. Each row greys out on a layer it has nothing to make of; the
            // new layer lands directly above the original, where a duplicate
            // goes.
            MenuEntry.submenu(l10n.menuCreate, [
              MenuEntry(l10n.menuCreateShapesFromText,
                  _typed(layer) ? onLayer(_createShapes(app, ui)) : null),
              MenuEntry(l10n.menuCreateShapesFromVector,
                  _vector(layer) ? onLayer(_createShapes(app, ui)) : null),
              MenuEntry(
                  l10n.menuSplitIntoShapeLayers,
                  _typed(layer) || _vector(layer) || _shaped(layer)
                      ? onLayer(_createShapes(app, ui, apart: true))
                      : null),
              MenuEntry(
                  l10n.menuCreatePointsFromText,
                  _typed(layer)
                      ? onLayer((l) {
                          try {
                            l.createPointsFromText();
                            app.notifyDocumentChanged();
                          } catch (_) {}
                        })
                      : null),
            ]),
            // 3D ▸: the camera, light and model rows, under one name so the
            // menu fits a short window.
            MenuEntry.submenu(l10n.menu3d, [
              cameraSettingsRow(context, app, ui),
              lightSettingsRow(context, app, ui),
              modelSettingsRow(context, ui),
              MenuEntry.divider(),
              projectFromCameraRow(app, ui),
              editInBlenderRow(ui),
              modelLayersRow(app, ui),
            ]),
            MenuEntry.todo(l10n.menuAutoOutline),
            MenuEntry.divider(),
            // Pre-compose… is live only with a comp open and something selected in
            // it — the menu says so by greying out rather than by failing.
            MenuEntry(
                l10n.menuPreCompose,
                comp == null || layers.isEmpty
                    ? null
                    : () => showPrecomposeDialogFrb(
                          context: context,
                          comp: comp,
                          selectedLayers: layers,
                          ui: ui,
                          workspace: ui.workspace,
                        ),
                action: 'layer.precompose'),
            // The clips picked in the Cut timeline, folded into a composition
            // of their own. Only where the comp has clips to pick.
            if (ui.model.layers.any((e) => e.info.clips.isNotEmpty))
              MenuEntry(
                  l10n.cutNewCompositionFromSelection,
                  ui.cutClips.value.isEmpty
                      ? null
                      : () => foldCutClips(app, ui)),
            // The light fold beside the heavy one. Group is live with something
            // selected; Ungroup only while the selection is actually in a group,
            // so the row greys out rather than doing nothing when pressed. Both go
            // through the shell's own command, which is the one implementation the
            // keyboard reaches too.
            MenuEntry.divider(),
            MenuEntry(
                l10n.menuGroupLayers,
                comp == null || layers.isEmpty
                    ? null
                    : () {
                        groupSelectedLayers(
                          comp: comp,
                          layerIds: [for (final l in layers) l.internallayerId],
                          name: l10n.groupDefaultName,
                        );
                        app.notifyDocumentChanged();
                      },
                action: 'layer.group'),
            MenuEntry(
                l10n.menuUngroup,
                comp == null ||
                        !ui.model.groups.any(
                            (g) => g.members.any(ui.selectedLayerIds.contains))
                    ? null
                    : () {
                        ungroupSelection(
                          comp: comp,
                          layerIds: ui.selectedLayerIds,
                        );
                        app.notifyDocumentChanged();
                      },
                action: 'layer.ungroup'),
          ]
    ),
    (title: l10n.menuEffect, items: () => _effectMenu(app, ui, layers)),
    (
      title: l10n.menuAnimation,
      items: () => [
            saveAnimationPresetRow(context, ui),
            applyAnimationPresetRow(app, ui),
            MenuEntry.divider(),
            // The four keyframe commands act on the property rows the Timeline has
            // picked, and on the keys those rows carry **under the playhead**: the
            // key selection itself is the panel's and is never published, so a
            // menu claiming to act on it would be guessing.
            setKeyframeRow(app, ui),
            toggleHoldRow(app, ui),
            keyframeInterpolationRow(context, app, ui),
            keyframeSpeedRow(context, app, ui),
            MenuEntry.divider(),
            animateTextRow(app, ui),
            MenuEntry.divider(),
            addExpressionRow(context, app, ui),
            MenuEntry.submenu(
                l10n.menuSeparateDimensions, axisModeRows(app, ui)),
            trackCameraRow(app, ui),
            stabiliseRow(app, ui),
            MenuEntry.todo(l10n.menuTrackMotion),
            MenuEntry.divider(),
            // The Reveal family: `U`'s own machinery under the menu's words, each
            // row a wider rule than the one above it. They act on the selection,
            // or on the whole composition when nothing is selected — which is why
            // they are live whenever a comp is open, and greyed rather than absent
            // when none is.
            for (final reveal in const [
              (RevealFilter.keyframed, 'reveal.animated'),
              (RevealFilter.animated, null),
              (RevealFilter.modified, 'reveal.changed'),
              (RevealFilter.picked, null),
            ])
              MenuEntry(
                switch (reveal.$1) {
                  RevealFilter.keyframed =>
                    l10n.menuRevealPropertiesWithKeyframes,
                  RevealFilter.animated =>
                    l10n.menuRevealPropertiesWithAnimation,
                  RevealFilter.modified => l10n.menuRevealAllModifiedProperties,
                  RevealFilter.picked ||
                  RevealFilter.waveform =>
                    l10n.menuRevealSelectedProperties,
                },
                comp == null ||
                        (reveal.$1 == RevealFilter.picked &&
                            ui.selectedProperties.value.isEmpty)
                    ? null
                    : () => ui.requestRevealFilter(reveal.$1),
                action: reveal.$2,
              ),
          ]
    ),
    (
      title: l10n.menuView,
      items: () => [
            // Magnification: the same three jumps the Viewer's own keyboard makes
            // (docs/07 §2.2). Greyed with no composition fronted, because there is
            // no picture in the panel to magnify.
            for (final zoom in ViewerZoomCommand.values)
              MenuEntry(
                zoom.title,
                comp == null ? null : () => ui.requestViewerZoom(zoom),
                action: zoom.action,
              ),
            MenuEntry.divider(),
            MenuEntry.submenu(l10n.menuResolution, [
              for (final resolution in PreviewResolution.values)
                MenuEntry.option(
                  resolution.title,
                  () => ui.setPreviewResolution(resolution),
                  // Only three of the five have a chord of their own (§15);
                  // Auto and Third are menu and bar only.
                  action: resolution.action,
                  checked: () => ui.previewResolution == resolution,
                ),
            ]),
            MenuEntry.divider(),
            // The marks over the picture (docs/07 §2.2 items 5–6). All three are
            // the Viewer's own view menu under other names, so they are toggles:
            // turning the rulers on to drag a guide out and ticking Snap to grid
            // is two ticks, not two trips to the View menu.
            //
            // Show grid carries no chord: `Ctrl+'` belongs to the *transparency*
            // grid (§15's table), which is a different grid and a different
            // question, and a row advertising a key that does something else is
            // worse than a row with no key at all.
            MenuEntry.toggle(
              l10n.menuShowGrid,
              () => ui.setViewerOverlays(grid: !ui.viewerOverlays.grid),
              checked: () => ui.viewerOverlays.grid,
            ),
            MenuEntry.toggle(
              l10n.menuShowRuler,
              () => ui.setViewerOverlays(rulers: !ui.viewerOverlays.rulers),
              action: 'viewer.rulers.toggle',
              checked: () => ui.viewerOverlays.rulers,
            ),
            MenuEntry.toggle(
              l10n.menuShowWireframe,
              () => ui.setViewerLayerControls(!ui.viewerLayerControls),
              action: 'viewer.controls.toggle',
              checked: () => ui.viewerLayerControls,
            ),
            // Whether the grid's own lines are things a dragged layer lands on,
            // over and above the guides. The magnet on the toolbar is what decides
            // whether *any* of it engages; this says what is in the list.
            MenuEntry.toggle(
              l10n.menuSnapToGrid,
              () => ui.tools.snapToGrid = !ui.tools.snapToGrid,
              action: 'viewer.snap.grid.toggle',
              checked: () => ui.tools.snapToGrid,
            ),
            MenuEntry.toggle(
              l10n.menuSnapToLayers,
              () => ui.tools.snapToLayers = !ui.tools.snapToLayers,
              checked: () => ui.tools.snapToLayers,
            ),
            MenuEntry.divider(),
            MenuEntry.toggle(
              l10n.menuMeasureRenderTimes,
              () => ui.renderTimings
                  .setMeasuring(!ui.renderTimings.measuring),
              checked: () => ui.renderTimings.measuring,
            ),
            MenuEntry.divider(),
            // The 3D view of the view in front, After Effects' rows: a view
            // on one of the F10 to F12 shortcuts shows its key.
            MenuEntry.submenu(l10n.menuSwitch3dView, [
              for (final look in ui.viewsOffered(ui.activeViewId))
                MenuEntry.option(
                  look.title,
                  () {
                    final view = ui.views.active;
                    if (view != null) {
                      ui.setViewerView(look, viewId: view.engineId);
                    }
                  },
                  action: look.action ??
                      switch ([
                        for (var slot = 0; slot < 3; slot++) ui.viewSlotOf(slot)
                      ].indexOf(look)) {
                        -1 => null,
                        final slot => 'viewer.3d.slot.${slot + 1}',
                      },
                  checked: () =>
                      ui.views.active != null &&
                      ui.viewOf(ui.views.active!.engineId) == look,
                ),
              MenuEntry.divider(),
              MenuEntry.submenu(
                  l10n.menuAssignViewShortcut(ui.views.active == null
                      ? ViewerView.activeCamera.title
                      : ui.viewOf(ui.views.active!.engineId).title),
                  [
                    for (var slot = 0; slot < 3; slot++)
                      MenuEntry(
                        l10n.menuViewShortcutSlot(
                            '${slot + 1}', ui.viewSlotOf(slot).title),
                        comp == null ? null : () => ui.assignViewSlot(slot),
                        action: 'viewer.3d.assign.${slot + 1}',
                      ),
                  ]),
            ]),
            // Escape is the Viewer's own lowest rung, not a chord to teach.
            MenuEntry(l10n.menuSwitchToLast3dView,
                comp == null ? null : ui.switchToLastView,
                action: ui.keymap.rawChordFor('viewer.3d.last') == 'Escape'
                    ? null
                    : 'viewer.3d.last'),
            MenuEntry(l10n.menuBackToActiveCamera,
                comp == null ? null : ui.backToActiveCamera,
                action: 'viewer.3d.camera'),
            for (final command in ViewerCameraCommand.values)
              MenuEntry(
                command.title,
                comp == null ? null : () => ui.requestViewerCamera(command),
                action: command.action,
              ),
            MenuEntry(
                l10n.menuCameraFromView,
                comp == null ||
                        ui.views.active == null ||
                        !ui.viewOf(ui.views.active!.engineId).orbits
                    ? null
                    : () => cameraFromView(app, ui),
                action: 'viewer.3d.camera.new'),
            MenuEntry(
                l10n.menuMoveCameraToView,
                comp == null ||
                        ui.views.active == null ||
                        ui.viewPoseOf(ui.views.active!.engineId) == null
                    ? null
                    : () => cameraToView(app, ui),
                action: 'viewer.3d.camera.move'),
            MenuEntry.divider(),
            // Several views in one Viewer panel (docs/07 §2, and After Effects'
            // own view-layout menu). Option rows: picking one runs it and leaves
            // the menu open, so two layouts can be compared without reopening it.
            MenuEntry.submenu(l10n.menuViewLayout, [
              MenuEntry.option(
                l10n.menuOneView,
                () => ui.setViewerLayout(ViewLayout.one),
                action: 'viewer.layout.one',
                checked: () => ui.currentViewerLayout == ViewLayout.one,
              ),
              MenuEntry.option(
                l10n.menuTwoViewsAcross,
                () => ui.setViewerLayout(ViewLayout.twoAcross),
                action: 'viewer.layout.two',
                checked: () => ui.currentViewerLayout == ViewLayout.twoAcross,
              ),
              MenuEntry.option(
                l10n.menuTwoViewsDown,
                () => ui.setViewerLayout(ViewLayout.twoDown),
                checked: () => ui.currentViewerLayout == ViewLayout.twoDown,
              ),
              MenuEntry.option(
                l10n.menuFourViews,
                () => ui.setViewerLayout(ViewLayout.four),
                action: 'viewer.layout.four',
                checked: () => ui.currentViewerLayout == ViewLayout.four,
              ),
            ]),
            MenuEntry.submenu(l10n.menuCompare, [
              MenuEntry.option(
                l10n.menuCompareOff,
                () => ui.setCompareMode(CompareMode.none),
                checked: () => ui.currentCompare == CompareMode.none,
              ),
              MenuEntry.option(
                l10n.menuCompareWipe,
                () => ui.setCompareMode(CompareMode.wipe),
                action: 'viewer.compare',
                checked: () => ui.currentCompare == CompareMode.wipe,
              ),
              MenuEntry.option(
                l10n.menuCompareSplit,
                () => ui.setCompareMode(CompareMode.split),
                checked: () => ui.currentCompare == CompareMode.split,
              ),
              MenuEntry.divider(),
              MenuEntry.option(
                l10n.viewerMenuSnapshot,
                viewerHasSnapshot(ui.activeViewId)
                    ? () => ui.setCompareMode(CompareMode.snapshot)
                    : null,
                checked: () => ui.currentCompare == CompareMode.snapshot,
              ),
              if (ui.compareChoices case final comps when comps.isNotEmpty)
                PickListEntry(l10n.menuComposition, [
                  for (final (comp, name) in comps)
                    MenuEntry.option(name, () => ui.compareWith(comp),
                        checked: () => '${comp.internalid}' == ui.compareSideB),
                ]),
              if (ui.currentCompare.pairsViews) ...[
                MenuEntry.divider(),
                MenuEntry(l10n.viewerMenuSwapSides, ui.swapCompare),
              ],
            ]),
            MenuEntry.toggle(
              l10n.menuShareViewOptions,
              () => ui.setShareViewOptions(!ui.views.shareViewOptions),
              checked: () => ui.views.shareViewOptions,
            ),
            MenuEntry.divider(),
            MenuEntry.toggle(
              l10n.menuLockView,
              () {
                final view = ui.views.active;
                if (view != null) ui.setViewLocked(view.id, !view.locked);
              },
              action: 'viewer.lock.toggle',
              checked: () => ui.views.active?.locked ?? false,
            ),
            MenuEntry.toggle(
              l10n.menuAlwaysPreviewThisView,
              ui.toggleAlwaysPreview,
              action: 'viewer.preview.always',
              checked: () =>
                  ui.views.alwaysPreviewId != null &&
                  ui.views.alwaysPreviewId == ui.views.activeId,
            ),
            MenuEntry.toggle(
              l10n.menuCinema,
              ui.toggleCinema,
              action: 'viewer.cinema',
              checked: () => ui.maximisedPane.value != null,
            ),
          ]
    ),
    (
      title: l10n.menuWindow,
      items: () => [
            MenuEntry.submenu(l10n.menuWorkspace, [
              ...workspaceRows(ui),
              MenuEntry.divider(),
              ...userWorkspaceRows(context, app, ui),
              MenuEntry.divider(),
              MenuEntry(l10n.menuResetWorkspace, ui.resetLayout),
              // A chord for the arrangement on screen: the engine's nine
              // `workspace.switch.N` actions count *slots* on the strip, so
              // what is bound is the position rather than the name, which is
              // what the dialogue says, and what makes the key reach the same
              // place next launch.
              MenuEntry(l10n.menuChangeShortcut,
                  assignWorkspaceShortcutAction(context, app, ui)),
            ]),
            MenuEntry.divider(),
            // Every panel, ticked when it is in the arrangement. Toggling one adds
            // or drops its pane and persists the layout, so a panel you closed stays
            // closed across a restart — and the menu stays open while you do it,
            // because turning three panels on is three ticks, not three trips to
            // the Window menu. Under one row, so the menu fits a short window,
            // in the groups the workspaces fall into.
            MenuEntry.submenu(l10n.menuPanels, [
              for (final (i, group) in panelGroups(ui.split).indexed) ...[
                if (i > 0) MenuEntry.divider(),
                for (final panel in group)
                  MenuEntry.toggle(
                    panel.title,
                    () => togglePanel(ui, panel),
                    action: panelToggleAction(panel),
                    checked: () => panelVisible(ui.split, panel),
                  ),
              ],
            ]),
            if (!kIsWeb)
              MenuEntry.submenu(l10n.menuExtensions, [
                for (final extension in ui.extensions.panels)
                  MenuEntry.toggle(
                    extension.name,
                    () => ui.toggleExtension(extension.id),
                    checked: () => ui.extensionShown(extension.id),
                  ),
                if (ui.extensions.panels.isNotEmpty) MenuEntry.divider(),
                MenuEntry(
                    l10n.menuManageExtensions,
                    () => showSettingsWindowFrb(context,
                        initialPage: SettingsPage.addons)),
              ]),
            MenuEntry(
                l10n.windowPanelsToMain,
                ui.split.windows.isEmpty
                    ? null
                    : () {
                        dockAllWindows(ui.split);
                        ui.panelsChanged();
                      }),
            if (popOutAvailable && !kIsWeb)
              MenuEntry.submenu(l10n.menuVideoMonitor, videoMonitorMenu(ui)),
            MenuEntry.divider(),
            // Another Viewer panel, beside the one being worked in. The Viewer is
            // the one panel that can be in the arrangement more than once
            // (docs/impl/multi-viewer.md §3.1); everything else is a tick above.
            MenuEntry(l10n.menuNewViewer, ui.addViewerPanel,
                action: 'viewer.new'),
            MenuEntry(l10n.menuNew3dViewport, ui.addViewportPanel,
                action: 'viewer.new.viewport'),
            MenuEntry.divider(),
            MenuEntry(l10n.menuExportQueue,
                () => showExportQueueFrb(context: context),
                action: 'export.queue.open'),
            MenuEntry(l10n.menuLibrary, () => showLibrary(context),
                action: 'library.open'),
            MenuEntry(l10n.menuCommandPalette, palette, action: 'palette.open'),
          ]
    ),
    (
      title: l10n.menuHelp,
      items: () => [
            MenuEntry(l10n.menuAboutLumit, () => showAboutWindowFrb(context)),
            // A page has no account to buy Pro for and is always the newest.
            if (!kIsWeb) ...[
              MenuEntry(l10n.menuLumitPro, () => showProWindow(context)),
              MenuEntry.live(
                ui.updates,
                () => updateMenuEntry(context, app, ui, savePicker: savePicker),
              ),
            ],
            MenuEntry.divider(),
            // The documentation, in whatever the user reads the web with. Both are
            // pages on docs.lumitlab.com rather than one of them being the
            // marketing site: "online guides" is where you are taught, and that is
            // the walkthrough, not the download page.
            MenuEntry(l10n.menuLumitHelp, () => openLumitHelp(app),
                action: 'help.open'),
            MenuEntry(l10n.menuLumitOnlineGuides,
                () => _openLink(app, lumitGuidesUrl)),
            MenuEntry(l10n.menuShowTour, () => showTourFrb(context, app, ui)),
            MenuEntry(
                l10n.menuKeyboardShortcuts,
                () => showSettingsWindowFrb(context,
                    initialPage: SettingsPage.shortcuts)),
            MenuEntry.divider(),
            MenuEntry.toggle(
              l10n.menuEnableDebugPanel,
              () {
                setPanelVisible(ui.split, Panel.debug,
                    !panelVisible(ui.split, Panel.debug));
                ui.panelsChanged();
              },
              checked: () => panelVisible(ui.split, Panel.debug),
            ),
          ]
    ),
  ];
}

/// The Effect menu: one submenu per effect category, each applying its effect
/// to every selected layer as one undo step. Disabled outright with nothing
/// selected, since there is nowhere for an effect to go.
List<MenuEntry> _effectMenu(
        LumitState app, LumitUiState ui, List<LayerReference> layers) =>
    [
      MenuEntry(
          switch (_lastEffectLabel()) {
            final label? => l10n.menuApplyEffect(label),
            null => l10n.menuApplyLastEffect,
          },
          layers.isEmpty || EffectDragData.last == null
              ? null
              : () => addEffectToLayers(app, ui, layers, EffectDragData.last!),
          action: 'effect.apply.last'),
      MenuEntry(
          l10n.fxMenuRemoveAll,
          layers.any((l) =>
                  ui.model.byId(l.internallayerId)?.info.effects.isNotEmpty ??
                  false)
              ? () => removeAllEffects(app, layers)
              : null,
          action: 'effect.remove.all'),
      MenuEntry(l10n.fxMenuLearnNoise,
          canLearnNoise(ui) ? () => learnSelectedNoise(ui) : null,
          action: 'effect.learn'),
      MenuEntry.toggle(l10n.fxMenuRemovedOnly,
          canShowRemoved(ui) ? () => toggleRemovedOnly(ui) : null,
          action: 'effect.listen', checked: () => removedOnlyOn(ui)),
      MenuEntry.divider(),
      for (final group in _effectGroups().entries)
        MenuEntry.submenu(group.key, [
          for (final effect in group.value)
            MenuEntry(
              engineLabel(effect.label),
              layers.isEmpty
                  ? null
                  : () => addEffectToLayers(app, ui, layers, effect.name),
            ),
        ]),
      MenuEntry.divider(),
      MenuEntry.submenu(l10n.fxDrivers, [
        for (final (i, group) in _driverGroups().indexed) ...[
          if (i > 0) MenuEntry.divider(),
          for (final driver in group)
            MenuEntry(
              engineLabel(driver.label),
              layers.isEmpty
                  ? null
                  : () => addEffectToLayers(app, ui, layers, driver.name,
                      onPickedClip: false),
            ),
        ],
      ]),
    ];

/// Freeze frame on the selection, greyed when nothing picked has a frame at
/// the playhead to hold.
VoidCallback? freezeRow(BuildContext context, LumitUiState ui) {
  final can = retimeClips(ui).isNotEmpty ||
      retimeTargets(ui)
          .any((entry) => canFreezeAt(entry, ui.frameOn(entry.layer)));
  return can ? () => holdHere(context, ui) : null;
}

/// The Retime panel's Ramp… on the picked clips or else the selected layers,
/// greyed where its button is: with nothing picked under the playhead. With
/// no button to hang from, it opens a third of the way down the window.
VoidCallback? rampRow(BuildContext context, LumitUiState ui) {
  final clips = retimeClips(ui);
  final targets = retimeTargets(ui);
  final can = clips.isNotEmpty
      ? clips.any((c) => frameUnder(ui, c) != null)
      : targets.any((e) => ui.covers(e));
  if (!can) return null;
  return () {
    final size = MediaQuery.sizeOf(context);
    askToRamp(
        context, targets, clips, Offset(size.width / 2 - 120, size.height / 3));
  };
}

/// The clips picked in the Cut timeline as a composition of their own, which
/// one clip then plays where they were. Refused on a locked track.
void foldCutClips(LumitState app, LumitUiState ui) {
  final comp = ui.selectedComp;
  if (comp == null || ui.cutClips.value.isEmpty) return;
  CompositionReference? made;
  try {
    made = comp.cutClipsToComposition(
      clips: [for (final pick in ui.cutClips.value) pick.clip],
      linked: ui.cutLinked.value,
      name: l10n.cutSelectionCompName(comp.getSettings().name),
    );
  } catch (_) {
    return;
  }
  if (made == null) {
    ui.reportCut(BridgeCutResult.locked);
    return;
  }
  ui.cutClips.value = const [];
  app.notifyDocumentChanged();
}

Future<void> saveCompFrameFrb(
    BuildContext context, LumitUiState ui, CompositionReference comp) {
  final settings = comp.getSettings();
  final host = ViewerMenuHost()
    ..comp = comp
    ..compSize = Size(settings.width.toDouble(), settings.height.toDouble());
  return saveViewerFrame(context, ui, host);
}

/// Throw the changes since the last save away, once asked, by opening the
/// file again.
Future<void> revertToSavedFrb(
    BuildContext context, LumitState app, String path) async {
  if (!await askBefore(context, l10n.revertQuestion, l10n.revertYes)) return;
  await app.openProject(path, recover: false, ask: false);
}

/// Whether [project] has changes nobody has saved. False for one that has
/// gone.
bool _dirty(ProjectReference? project) {
  try {
    return project?.isDirty() ?? false;
  } catch (_) {
    return false;
  }
}

void addEffectToLayers(LumitState app, LumitUiState ui,
    Iterable<LayerReference> layers, String name,
    {bool onPickedClip = true}) {
  asOneUndoStep(app.project, () {
    for (final layer in layers) {
      ui.addEffect(layer, name, onPickedClip: onPickedClip);
    }
  });
  app.notifyDocumentChanged();
}

String? _lastEffectLabel() {
  final name = EffectDragData.last;
  if (name == null) return null;
  for (final group in _effectGroups().values) {
    for (final effect in group) {
      if (effect.name == name) return engineLabel(effect.label);
    }
  }
  return null;
}

void removeAllEffects(LumitState app, Iterable<LayerReference> layers) {
  asOneUndoStep(app.project, () {
    for (final layer in layers) {
      try {
        for (final effect in layer.getEffects()) {
          layer.removeEffect(effect: effect);
        }
      } catch (_) {}
    }
  });
  app.notifyDocumentChanged();
}

Widget effectFlyout(LumitState app, LumitUiState ui, LayerReference layer,
        VoidCallback close) =>
    _MenuList(
        items: _effectMenu(app, ui, [layer]),
        close: close,
        path: l10n.menuEffect);

Widget menuEntriesFlyout(List<MenuEntry> items, VoidCallback close) =>
    _MenuList(items: items, close: close);

List<MenuEntry> effectMenuEntries(
        LumitState app, LumitUiState ui, List<LayerReference> layers) =>
    _effectMenu(app, ui, layers);

Widget menuEntryList(List<MenuEntry> items, VoidCallback close,
        {double width = 300}) =>
    _MenuList(items: items, close: close, width: width);

/// Every built-in effect, grouped by its heading, each group sorted by name.
///
/// Read once for each state of the catalogue, not on every rebuild of the menu
/// bar, which follows every document change.
Map<String, List<BridgeEffectInfo>> _effectGroups() {
  if (_groupsRead != effectSchema.generation) {
    _groupsRead = effectSchema.generation;
    _effectGroupsCache = null;
    _driverGroupsCache = null;
  }
  return _effectGroupsCache ??= () {
    final groups = <String, List<BridgeEffectInfo>>{};
    for (final effect in listEffects()) {
      groups.putIfAbsent(effectHeading(effect), () => []).add(effect);
    }
    return groups..forEach((_, effects) => effects.sort(byEffectLabel));
  }();
}

int? _groupsRead;
Map<String, List<BridgeEffectInfo>>? _effectGroupsCache;

/// Every driver, the ones under one heading together and sorted by name. Read
/// once, for [_effectGroups]' reason.
List<List<BridgeEffectInfo>> _driverGroups() => _driverGroupsCache ??= () {
      final groups = <String, List<BridgeEffectInfo>>{};
      for (final driver in listDrivers()) {
        groups.putIfAbsent(driver.categoryLabel, () => []).add(driver);
      }
      return [for (final group in groups.values) group..sort(byEffectLabel)];
    }();

List<List<BridgeEffectInfo>>? _driverGroupsCache;

/// Whether this layer is a row of clips: a Sequence layer, or an audio row,
/// which answers Audio because audio_only is looked at before the kind is
/// (docs/impl/audio-timeline.md §8).
///
/// The clip list, for that reason: on the kind alone an audio row read as
/// unconverted, so the Layer menu offered it the conversion it had already
/// made and the press did nothing at all.
bool _sequenced(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() == BridgeLayerKind.sequence ||
        layer.getClips().isNotEmpty;
  } catch (_) {
    return false;
  }
}

bool _typed(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() == BridgeLayerKind.text;
  } catch (_) {
    return false;
  }
}

bool _shaped(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() == BridgeLayerKind.shape;
  } catch (_) {
    return false;
  }
}

bool _vector(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() == BridgeLayerKind.footage && layer.isVectorLayer();
  } catch (_) {
    return false;
  }
}

/// Create ▸ Shapes from text, Shapes from vector layer and Split into shape
/// layers, which the engine tells apart by the layer's kind.
void Function(LayerReference) _createShapes(LumitState app, LumitUiState ui,
        {bool apart = false}) =>
    (layer) async {
      try {
        await layer.createShapes(frame: ui.playheadFrame.value, apart: apart);
        app.notifyDocumentChanged();
      } catch (_) {
        // A line with no ink, or a file that has gone, has no art to make.
      }
    };

bool _convertible(LayerReference? layer) {
  if (layer == null) return false;
  try {
    final kind = layer.getKind();
    // An audio row is a Sequence layer that answers Audio, because audio_only
    // is looked at before the kind is - so the clip list is what says a row has
    // clips to put back (docs/impl/audio-timeline.md §8).
    return kind == BridgeLayerKind.footage ||
        kind == BridgeLayerKind.sequence ||
        layer.getClips().isNotEmpty;
  } catch (_) {
    return false;
  }
}

/// Whether this layer has a sound that could be put on a row of its own.
/// A layer that is *already* only sound has nothing to separate it from;
/// whether the rest of them actually make any is the engine's answer, and it
/// costs a probe, so it is given as a refusal rather than a grey row.
bool _detachable(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() != BridgeLayerKind.audio;
  } catch (_) {
    return false;
  }
}

/// The row a new layer should land on: the selected layer's, so it arrives
/// directly above it, or null for the top of the stack.
///
/// With more than one layer selected it is the topmost of them, which is where
/// After Effects puts one and the only answer that does not bury the new layer
/// inside a selection. Asked of the engine rather than of the Timeline's read
/// model, so a filtered outline cannot make it name the wrong row.
int? newLayerRow(LumitUiState ui, CompositionReference comp) {
  final selected = ui.selectedLayerIds;
  if (selected.isEmpty) return null;
  try {
    final row = comp
        .getLayers()
        .indexWhere((l) => selected.contains(l.internallayerId));
    return row < 0 ? null : row;
  } catch (_) {
    return null;
  }
}

/// An empty Sequence layer, an empty Audio layer or an Adjustment layer, by
/// its keymap action, above the selected layer as every new layer lands. With
/// nothing selected an Audio layer goes to the bottom, where sound lives, as
/// Vegas puts it.
LayerReference? insertEmptyLayer(
    LumitUiState ui, CompositionReference comp, String action) {
  final row = newLayerRow(ui, comp);
  return switch (action) {
    'layer.new.audio' =>
      comp.addEmptyAudioLayer(row: row ?? ui.model.layers.length),
    'layer.new.sequence' => comp.addSequenceLayer(row: row),
    'layer.new.adjustment' => comp.addAdjustmentLayer(row: row),
    'layer.new.bus' => comp.addBusLayer(row: row ?? ui.model.layers.length),
    _ => switch (sceneLayerActions[action]) {
        final kind? => comp.addSceneLayer(kind: kind, row: row),
        null => null,
      },
  };
}

/// Layer ▸ New, from the menu, a key or the Timeline's ground: the layer goes
/// in above the selection and comes out picked, which brings its row into
/// view. A Solid and a Light ask first.
Future<void> newLayerFrb(BuildContext context, LumitUiState ui,
    CompositionReference comp, String action) async {
  final app = context.read<LumitState>();
  if (action == 'layer.new.group') {
    if (ui.model.heldIsNodeGraph) return;
    final layers = ui.selectedLayers.value;
    if (layers.isNotEmpty) {
      if (groupSelectedLayers(
        comp: comp,
        layerIds: [for (final l in layers) l.internallayerId],
        name: l10n.groupDefaultName,
      )) {
        app.notifyDocumentChanged();
      }
      return;
    }
    final selected = ui.selectedGroupHeader.value;
    final before = ui.model.groups.any((group) => group.id == selected)
        ? selected : ui.selectedLayer.value?.internallayerId;
    final UuidValue id;
    try {
      id = comp.createLayerGroup(name: l10n.groupDefaultName, before: before);
    } catch (_) {
      return;
    }
    ui.model.refresh();
    ui.clearSelection();
    ui.selectedGroupHeader.value = id;
    return;
  }
  final row = newLayerRow(ui, comp);
  final asks = action == 'layer.new.solid' || action == 'layer.new.light.point';
  final made = asks
      ? await (action == 'layer.new.solid' ? newSolidFrb : newLightFrb)(
          context: context, comp: comp, row: row)
      : switch (action) {
          'layer.new.text' => comp.addTextLayer(row: row),
          'layer.new.camera' => comp.addCameraLayer(row: row),
          'layer.new.null' => comp.addNullLayer(row: row),
          'layer.new.card' =>
            comp.addCardLayer(row: row, frame: ui.playheadFrame.value),
          'layer.new.bus' => await _newBus(app, ui, comp),
          _ => insertEmptyLayer(ui, comp, action),
        };
  if (made == null) return;
  app.notifyDocumentChanged();
  ui.model.refresh();
  ui.setSelection([made]);
  if (action == 'layer.new.text') openTypeEdit(ui, made);
}

/// A new bus, and the picked layers that make a sound, buses aside, routed
/// into it, all as one undo step.
Future<LayerReference?> _newBus(
    LumitState app, LumitUiState ui, CompositionReference comp) async {
  final picked = ui.selectedLayerIds;
  final inputs = <LayerReference>[];
  for (final entry in ui.model.heldLayers) {
    if (!picked.contains(entry.layer.internallayerId) ||
        entry.info.kind == BridgeLayerKind.bus) {
      continue;
    }
    try {
      if (await entry.layer.hasAudio()) inputs.add(entry.layer);
    } catch (_) {
    }
  }
  LayerReference? bus;
  asOneUndoStep(app.project, () {
    bus = insertEmptyLayer(ui, comp, 'layer.new.bus');
    final id = bus?.internallayerId;
    if (id == null) return;
    for (final layer in inputs) {
      try {
        layer.setAudioRoutes(output: id, sends: layer.getInfo().sends);
      } catch (_) {
        // A locked layer refuses, and the rest still take it.
      }
    }
  });
  return bus;
}

/// The right-click menu on the empty ground under the Cut and Audio
/// timelines' rows, Vegas's own three. The Audio timeline holds sound only,
/// so it offers the Audio layer alone.
Future<void> showInsertLayerMenu(BuildContext context, LumitUiState ui,
    CompositionReference comp, Offset position,
    {required bool picture, required VoidCallback onDone}) {
  final t = ThemeScope.of(context).theme;
  final rows = [
    ('layer.new.audio', l10n.insertAudioLayer),
    if (!picture) ('layer.new.bus', l10n.insertBus),
    if (picture) ...[
      ('layer.new.sequence', l10n.insertVideoLayer),
      ('layer.new.adjustment', l10n.insertAdjustmentLayer),
    ],
  ];
  return showMenuAt<void>(
    context: context,
    position: position,
    width: 230,
    rows: (close) => [
      if (picture) ...[
        ...cutInsertRows(context, ui, comp,
            close: () => close(null),
            frame: ui.playheadFrame.value,
            row: newLayerRow(ui, comp),
            onDone: onDone),
        const MenuDivider(),
      ],
      for (final (action, label) in rows)
        MenuRow(
          key: ValueKey<String>('insert-$action'),
          onPressed: () {
            close(null);
            insertEmptyLayer(ui, comp, action);
            onDone();
          },
          child: Row(children: [
            Expanded(child: Text(label)),
            if (ui.keymap.chordFor(action) case final chord?)
              Padding(
                padding: const EdgeInsetsDirectional.only(start: 16),
                child:
                    Text(chord,
                        textDirection: TextDirection.ltr,
                        style: t.small.copyWith(color: t.textMuted)),
              ),
          ]),
        ),
    ],
  );
}

/// Whether this layer can carry a Retime at all. A row of clips cannot: its
/// clips each have one of their own, and an audio row is such a one even
/// though it answers Audio (docs/impl/audio-timeline.md §8).
bool _retimeable(LayerReference? layer) {
  if (layer == null) return false;
  try {
    return layer.getKind() != BridgeLayerKind.sequence &&
        layer.getClips().isEmpty;
  } catch (_) {
    return false;
  }
}

String _retimeLabel(LayerReference? layer) {
  if (layer == null) return l10n.menuEnableRetime;
  try {
    if (layer.getKind() == BridgeLayerKind.sequence) {
      return l10n.menuEnableRetime;
    }
    return layer.getRetimeProperty() == null
        ? l10n.menuEnableRetime
        : l10n.menuDisableRetime;
  } catch (_) {
    return l10n.menuEnableRetime;
  }
}

// --- The commands ---------------------------------------------------------
//
// Free functions, not methods, because the keyboard runs the same commands the
// menu does (dispatch lives in main.dart) and a shortcut that took a different
// path than its menu item would be two implementations to keep honest.
// [saveProjectFrb] was the first of these; the rest followed when the menu
// grew shortcuts.

/// Follow a Help-menu link, and say so in the status line when the desktop
/// would not take it — a machine with no browser registered leaves a menu row
/// that does nothing at all, which reads as broken rather than as a machine
/// without a browser.
Future<void> _openLink(LumitState app, String url) async {
  if (await openExternalLink(url)) return;
  app.postNotice(l10n.couldNotOpenLink(url), error: true);
}

Future<void> openLumitHelp(LumitState app) => _openLink(app, lumitDocsUrl);

/// The keymap action that puts [panel] up and takes it down, for the panels
/// that have one. They are the ones After Effects has a key for.
String? panelToggleAction(Panel panel) => switch (panel) {
      Panel.project => 'panel.toggle.project',
      Panel.effectControls => 'panel.toggle.effects',
      Panel.effectsAndPresets => 'panel.toggle.presets',
      Panel.audio => 'panel.toggle.audio',
      Panel.text => 'panel.toggle.text',
      Panel.paragraph => 'panel.toggle.paragraph',
      _ => null,
    };

void togglePanel(LumitUiState ui, Panel panel) {
  setPanelVisible(ui.split, panel, !panelVisible(ui.split, panel));
  ui.panelsChanged();
}

Future<void> openProjectFrb(LumitState app,
    {Future<String?> Function()? picker}) async {
  final path = await (picker ?? pickProjectToOpen)();
  if (path == null) return;
  await app.openOrStay(path);
}

/// Import what was picked, and say whether anything came in. Footage comes
/// in as footage. A Lumit project is not footage: one of its compositions is
/// brought in, chosen from a list. A graphics template joins the library.
Future<bool> importFootageFrb(BuildContext context, LumitState app,
    {Future<List<String>> Function()? picker}) async {
  var picked = await (picker ?? () => pickFootage(projects: true))();
  if (!context.mounted) return false;
  final templates = [
    for (final path in picked)
      if (path.toLowerCase().endsWith('.lumt')) path,
  ];
  if (templates.isNotEmpty) {
    await installTemplateFiles(
        context, app, context.read<LumitUiState>(), templates);
    if (!context.mounted) return false;
    picked = [
      for (final path in picked)
        if (!templates.contains(path)) path,
    ];
  }
  final projects = [
    for (final path in picked)
      if (path.toLowerCase().endsWith('.lum')) path,
  ];
  var landed = await asOneImport(app, () async {
    final rest = await importLottieFrb(context, app, [
      for (final path in picked)
        if (!projects.contains(path)) path,
    ]);
    return app.importFootagePaths(rest);
  });
  for (final path in projects) {
    if (!context.mounted) break;
    final brought = await bringCompositionFrom(context, path,
        earlierSave: false,
        subject: projectDisplayName(path),
        source: projectDisplayName(path));
    landed = landed || brought;
  }
  return landed;
}

/// Import an After Effects project, then show its report (docs/11 §9).
///
/// One function for both File ▸ Import rows: the `.aep` picker and the Bridge
/// bundle folder picker hand it a path, and which route the path takes is the
/// engine's decision from the bytes.
///
/// The report is shown whatever it says — an import that adjusted nothing still
/// opens the window, because "everything came across untouched" is the answer
/// the user came for. Something that is neither posts a notice instead and
/// leaves the open project alone.
Future<void> importAeBundleFrb(BuildContext context, LumitState app,
    {Future<String?> Function()? picker}) async {
  final path = await (picker ?? pickAeProject)();
  if (path == null) return;
  final report = await app.importAeBundle(path);
  if (report == null || !context.mounted) return;
  await showAeImportReport(context: context, report: report);
}

Future<void> importBlenderFrb(BuildContext context, LumitState app) async {
  final project = app.project;
  final path = await pickBlenderScene();
  if (project == null || path == null) return;
  try {
    final comp = await project.importBlender(path: path);
    if (comp == null) {
      app.postNotice(l10n.blenderNotFound, error: true);
      return;
    }
    if (context.mounted) context.read<LumitUiState>().setSelectedComp(comp);
    app.notifyDocumentChanged();
  } catch (_) {
    app.postNotice(l10n.couldNotOpen(path), error: true);
  }
}

Future<void> newCompositionFrb(BuildContext context, LumitState app) async {
  final comp = await app.newComposition(context);
  if (comp != null && context.mounted) {
    context.read<LumitUiState>().setSelectedComp(comp);
  }
}

Future<void> exportFrb(BuildContext context) async {
  final comp = context.read<LumitUiState>().selectedComp;
  if (comp == null) return;
  await showExportDialogFrb(context: context, comp: comp);
}

/// Export on another computer…: the export dialogue set to the computer last
/// chosen in this run of Lumit, else any free one. Without Lumit Pro, the Pro
/// window.
Future<void> exportRemoteFrb(BuildContext context) async {
  final ui = context.read<LumitUiState>();
  if (!ui.account.pro) {
    return showProWindow(context, focus: ProFeature.remoteExport);
  }
  final comp = ui.selectedComp;
  if (comp == null) return;
  await showExportDialogFrb(
      context: context, comp: comp, on: exportLastComputer ?? '*');
}

/// What Undo and Redo would each do, in the History window's own words, or
/// null where there is nothing that way.
({String? undo, String? redo}) _historySteps(ProjectReference? project) {
  try {
    final steps = project?.historyEntries() ?? const <BridgeHistoryEntry>[];
    final applied = project?.appliedSteps() ?? 0;
    return (
      undo: applied > 0 && applied <= steps.length
          ? engineLabel(steps[applied - 1].name)
          : null,
      redo: applied < steps.length ? engineLabel(steps[applied].name) : null,
    );
  } catch (_) {
    return (undo: null, redo: null);
  }
}

/// Delete every layer in [layers], or the picked group and all it holds, as
/// one undo step, for the Edit menu and the Delete key alike.
void deleteLayersFrb(
    LumitState app, LumitUiState ui, Iterable<LayerReference> layers) {
  if (ui.selectedGroupHeader.value case final id?
      when ui.model.groups.any((g) => g.id == id)) {
    deleteGroupFrb(app, ui, id);
    return;
  }
  final names = [
    for (final layer in layers)
      ui.model.byId(layer.internallayerId)?.info.name ?? '',
  ];
  asOneUndoStep(app.project, () {
    for (final layer in layers) {
      try {
        layer.delete();
      } catch (_) {
        continue;
      }
    }
  }, name: deleteStepName(names));
  ui.clearSelection();
  app.notifyDocumentChanged();
}

void deleteGroupFrb(LumitState app, LumitUiState ui, UuidValue group) {
  final comp = ui.selectedComp;
  if (comp == null) return;
  final name = ui.model.groups.where((g) => g.id == group).firstOrNull?.name;
  late final BridgeGroupDelete done;
  try {
    asOneUndoStep(app.project, () => done = comp.deleteLayerGroup(group: group),
        name: deleteStepName([if (name != null) name]));
  } catch (_) {
    return;
  }
  if (done == BridgeGroupDelete.locked) {
    app.postNotice(l10n.groupHoldsLockedLayer);
    return;
  }
  ui.clearSelection();
  ui.model.refresh();
  app.notifyDocumentChanged();
}

/// Duplicate every layer in [layers]. One function for the Edit menu, the
/// chord and the Timeline row's own menu, so they all copy the same set. A
/// layer that refuses leaves the rest standing.
void duplicateLayersFrb(
    LumitState app, LumitUiState ui, Iterable<LayerReference> layers) {
  var copies = <LayerReference>[];
  asOneUndoStep(app.project, () {
    copies = LayerReference.duplicateAll(layers: layers.toList());
  });
  if (copies.isNotEmpty) ui.setSelection(copies);
  app.notifyDocumentChanged();
}

bool duplicateGroupFrb(LumitState app, LumitUiState ui, UuidValue group) {
  final comp = ui.selectedComp;
  if (comp == null) return false;
  final UuidValue id;
  try {
    id = comp.duplicateLayerGroup(group: group);
  } catch (_) {
    app.postNotice(l10n.groupDuplicateRefused);
    return false;
  }
  ui.model.refresh();
  final members = ui.model.groups.firstWhere((g) => g.id == id).members.toSet();
  ui.setSelection([
    for (final entry in ui.model.layers)
      if (members.contains(entry.layer.internallayerId)) entry.layer,
  ]);
  ui.selectedGroupHeader.value = id;
  app.notifyDocumentChanged();
  return true;
}

bool _inLayerGraph(LumitUiState ui) =>
    ui.activePanel == Panel.graph && !ui.model.isNodeGraph;

/// What Duplicate takes, finest selection first as Copy does: the picked
/// effects, each copy after its original and picked in its place, else the
/// selected layers. False when there was nothing to duplicate.
bool duplicateSelectionFrb(LumitState app, LumitUiState ui) {
  if (ui.inShaderGraph) return false;
  if (ui.duplicateClaim?.call() ?? false) return true;
  if (duplicatePickedMasks(app, ui)) return true;
  if (ui.selectedEffectsLayer case final layer?
      when ui.selectedEffects.value.isNotEmpty) {
    try {
      ui.setEffectSelection(
          layer, layer.duplicateEffects(effects: ui.selectedEffects.value));
    } catch (_) {
      return false;
    }
  } else if (ui.selectedGroupHeader.value case final id?
      when ui.model.groups.any((g) => g.id == id)) {
    return duplicateGroupFrb(app, ui, id);
  } else if (ui.selectedLayers.value.isNotEmpty &&
      !_inLayerGraph(ui)) {
    duplicateLayersFrb(app, ui, ui.selectedLayers.value);
  } else {
    return false;
  }
  app.notifyDocumentChanged();
  ui.model.refresh();
  return true;
}

/// Whether Cut and Copy have anything to act on — an effect picked out of a
/// stack, or a layer. Keyframes are not counted: the panel holding them claims
/// the chord, and a menu row that ungreyed on a selection the menu cannot see
/// would be guessing.
bool _somethingSelected(LumitUiState ui) =>
    ui.selectedEffects.value.isNotEmpty ||
    ui.selectedLayer.value != null ||
    pickedMasks(ui).isNotEmpty;

/// What Copy takes, finest selection first: the keyframes a panel has claimed,
/// else the picked effects, else the selected layer. Returns whether anything
/// was copied, so the keyboard can leave the chord unhandled when there was
/// nothing to take.
///
/// One function for the Edit menu and the `Mod+C` chord, because a menu row and
/// a shortcut that disagreed about what "the selection" is would be the bug
/// this fixes, one layer down.
bool copySelectionFrb(LumitUiState ui) {
  if (ui.inShaderGraph) return false;
  if (ui.copyClaim?.call() ?? false) return true;
  if (copyPickedMasks(ui)) return true;
  if (ui.selectedEffectsLayer case final layer?
      when ui.selectedEffects.value.isNotEmpty) {
    try {
      ui.copyEffectsToClipboard(
          layer.copyEffects(effects: ui.selectedEffects.value));
      return true;
    } catch (_) {
      // The effects went away under the selection; the clipboard keeps what it
      // had, and the layer below is not a silent substitute for what was asked.
      return false;
    }
  }
  final layers = [for (final e in selectedEntries(ui)) e.layer];
  if (layers.isEmpty || _inLayerGraph(ui)) return false;
  ui.copyLayerToClipboard(
      layersDocument([for (final l in layers) l.copyLayer()]));
  return true;
}

/// Cut is Copy plus the removal, so the two can never disagree about what the
/// selection was, effects included.
bool cutSelectionFrb(LumitState app, LumitUiState ui) {
  if (ui.inShaderGraph) return false;
  // A panel holding a finer selection takes the whole of Cut, so its copy is
  // not followed by the layer under it going too.
  if (ui.cutClaim?.call() ?? false) return true;
  // Keyframes, boxes and the like: the panel that took the copy removes the
  // same things with its own Delete, and the layer under them stays.
  if (ui.copyClaim?.call() ?? false) {
    ui.deleteClaim?.call();
    return true;
  }
  if (copyPickedMasks(ui)) return deletePickedMasks(app, ui);
  final effects = ui.selectedEffects.value;
  final effectsLayer = ui.selectedEffectsLayer;
  final layers = [for (final e in selectedEntries(ui)) e.layer];
  if (!copySelectionFrb(ui)) return false;
  if (effectsLayer != null && effects.isNotEmpty) {
    try {
      asOneUndoStep(app.project, () {
        for (final instance in effectsLayer.getEffects()) {
          if (effects.contains(instance.getInfo().id)) {
            effectsLayer.removeEffect(effect: instance);
          }
        }
      });
    } catch (_) {
      app.postNotice(l10n.layerIsLocked);
      return true;
    }
    ui.clearEffectSelection();
    app.notifyDocumentChanged();
    return true;
  }
  if (layers.isEmpty ||
      ui.activePanel == Panel.captions ||
      ui.activePanel == Panel.graphicsTemplate) {
    return false;
  }
  asOneUndoStep(app.project, () {
    for (final layer in layers) {
      try {
        layer.delete();
      } catch (_) {
        // Gone already, or refused. The rest still go.
      }
    }
  });
  ui.clearSelection();
  app.notifyDocumentChanged();
  return true;
}

/// What Paste does with whatever is on the clipboard, or `null` when there is
/// nothing to paste — or nowhere to put it.
///
/// A layer goes into the composition on screen: at the playhead by default, or
/// at the time it was copied from when Settings → Interface says so. An effect
/// goes onto the selected layer, always with its first keyframe at the
/// playhead.
/// Paste for the `Mod+V` chord: a panel holding keyframes takes it first
/// (the same claim Delete uses), else the clipboard's layer or effects go in.
/// Returns whether anything was pasted.
///
/// The Edit menu's own row greys on [_pasteAction]: keyframes have never been
/// one of its cases, and a row that greys on the clipboard being empty must not
/// ungrey merely because the Timeline is open.
///
/// [claims] false skips the panels' claims, for a panel that took the chord and
/// then found nothing of its own to paste.
Future<bool> pasteSelectionFrb(
  LumitState app,
  LumitUiState ui,
  CompositionReference? comp,
  LayerReference? layer, {
  bool claims = true,
}) async {
  if (claims && (ui.pasteClaim?.call() ?? false)) return true;
  // A picture the system clipboard holds is a last resort, except when the tray
  // is no longer what was copied last: its mirror on the system clipboard has
  // been replaced, and what replaced it may be a picture.
  Future<bool> pictures() => pasteSystemPictures(app, ui, comp,
      row: comp == null ? null : newLayerRow(ui, comp));
  var triedPictures = false;
  if (!ui.clipboard.isEmpty && await ui.systemClipboardMovedOn()) {
    triedPictures = true;
    if (await pictures()) return true;
  }
  // Nothing in the tray: something may have been copied in another Lumit
  // window, or in this one before something else on the machine overwrote the
  // tray's mirror.
  if (ui.clipboard.isEmpty || triedPictures) await ui.adoptSystemClipboard();
  final paste = _pasteAction(app, ui, comp, layer);
  if (paste == null) return !triedPictures && await pictures();
  paste();
  return true;
}

VoidCallback? _pasteAction(
  LumitState app,
  LumitUiState ui,
  CompositionReference? comp,
  LayerReference? layer,
) {
  final text = ui.clipboard.text;
  if (text == null) return null;
  switch (ui.clipboard.kind) {
    case ClipboardKind.layer:
      if (comp == null) return null;
      return () {
        final atFrame = ui.workspace.interface.pasteLayersAtOriginalTime
            ? null
            : ui.playheadFrame.value;
        // Selecting what was just pasted is what every editor does, and it is
        // also what makes a second paste land somewhere you can see.
        try {
          ui.setSelection(
              comp.pasteLayers(texts: layerDocuments(text), atFrame: atFrame));
        } catch (_) {
          app.postNotice(l10n.replaceSourceRefused);
          return;
        }
        app.notifyDocumentChanged();
      };
    case ClipboardKind.effects:
      if (layer == null) return null;
      return () {
        try {
          layer.pasteEffects(text: text, atFrame: ui.playheadFrame.value);
        } catch (_) {
          app.postNotice(l10n.layerIsLocked);
          return;
        }
        app.notifyDocumentChanged();
      };
    case ClipboardKind.masks:
      if (layer == null) return null;
      return () => pasteMasksOnto(app, ui, ui.selectedLayers.value);
    case null:
      return null;
  }
}

/// **Trim comp to work area**, offered only when there is a work area to trim
/// to: a comp nobody has narrowed is already its own work area, so the row
/// would promise a change it could not make.
///
/// The read is inside the menu's own `items()` closure, so it costs one call on
/// a deliberate press rather than one per rebuild of the bar — and it is
/// guarded, like the bar's other engine reads, so a reference that has just
/// gone dead greys the row instead of taking the menu down with it.
VoidCallback? trimCompAction(
    LumitState app, LumitUiState ui, CompositionReference? comp) {
  if (comp == null) return null;
  try {
    if (comp.getWorkArea() == null) return null;
  } catch (_) {
    return null;
  }
  return () {
    final start = comp.getWorkArea()?.inPoint;
    final by = start == null ? 0 : frameAtTime(comp, start);
    comp.trimToWorkArea();
    if (ui.selectedComp?.internalid == comp.internalid) {
      ui.playheadFrame.value = (ui.playheadFrame.value - by)
          .clamp(0, math.max(0, comp.durationFrames() - 1));
    }
    app.notifyDocumentChanged();
  };
}

/// The menu's *Add marker* — the same call the keyboard makes, so the two
/// cannot drift into different ideas of what dropping a marker means (the
/// one-per-frame rule included).
void _markerAtPlayhead(LumitUiState ui, CompositionReference comp) =>
    addMarkerFrb(comp, frame: ui.playheadFrame.value);

/// Move the playhead to the composition marker either side of it, beats
/// included. False when there is none that way.
bool stepToMarkerFrb(LumitUiState ui, CompositionReference comp,
    {required bool back}) {
  final at = ui.playheadFrame.value;
  int? to;
  final typed = BeatGridLines.of(beatGridOf(comp),
      fps: ui.model.fps, frames: ui.model.durationFrames);
  final marked = {
    for (final marker in markersOf(comp)) frameAtTime(comp, marker.time),
  };
  final beats = {
    for (final marker in markersOf(comp))
      if (marker.isBeat) frameAtTime(comp, marker.time),
  };
  for (final frame in [
    ...marked,
    for (final beat in typed.beatFrames.map((b) => b.round()))
      if (!beats.contains(beat - 1) && !beats.contains(beat + 1)) beat,
  ]) {
    if (back ? frame >= at : frame <= at) continue;
    if (to == null || (back ? frame > to : frame < to)) to = frame;
  }
  if (to == null) return false;
  ui.scrubTo(to);
  return true;
}

Future<void> compSettingsFrb(BuildContext context, LumitState app) async {
  final comp = context.read<LumitUiState>().selectedComp;
  if (comp == null) return;
  final applied = await showCompSettingsFrb(context: context, comp: comp);
  if (applied) app.notifyDocumentChanged();
}

/// Offer to recover work beside the open project.
///
/// Only meaningful once the project has a path — recovery is about a *file*,
/// and a project that has never been saved has nothing beside it.
Future<void> _recover(BuildContext context, LumitState app) async {
  final path = app.project?.path();
  if (path == null) return;
  await showRecoveryDialogFrb(context: context, state: app, projectPath: path);
}

/// Where the welcome screen's thumbnails come from. Replaced in a test the way
/// [openExternalLink] is; the application's own is the Viewer's.
Future<Uint8List?> Function() projectThumbnailCapture = captureViewerPicturePng;

/// Keep a picture of the project just saved, for the welcome screen's recent
/// row to show next launch.
///
/// **Nothing here may cost anybody a save.** It runs after the write has
/// finished and the notice has been posted, and it swallows everything: a
/// boundary that has not painted, a driver that will not read the texture back,
/// a machine with no graphics adapter, a read-only appdata folder. Every one of
/// those costs one row its picture and shows the placeholder instead, which is
/// a state the row is built for.
///
/// **The Viewer first, the engine after.** A Viewer that is up has already
/// painted the frame, so photographing it costs nothing and shows exactly what
/// the user was looking at. A Viewer that is not — a headless save, an After
/// Effects conversion, the welcome screen's own New project card before the
/// shell exists, a workspace with the panel closed — used to end here with no
/// picture at all, which is what made the feature read as removed. [comp] is
/// what the engine draws instead, at [frame].
Future<void> fileProjectThumbnail(String path,
    {CompositionReference? comp, int frame = 0}) async {
  Uint8List? png;
  try {
    png = await projectThumbnailCapture();
  } catch (_) {
    // A boundary that would not photograph is not the end of it: the engine can
    // still draw the composition itself.
  }
  if (png == null && comp != null) {
    try {
      png = await Workspace.compThumbnailPng(comp, frame);
    } catch (_) {}
  }
  // The write swallows its own failures; a read-only appdata folder costs one
  // row its picture and nothing else.
  if (png != null) Workspace.writeThumbnail(path, png);
}

/// How much of the project's footage its file carries, or null for a project
/// that is not there to ask.
BridgePackState? _packState(ProjectReference? project) {
  try {
    return project?.packState();
  } catch (_) {
    return null;
  }
}

Future<void> unpackProjectFrb(LumitState app, LumitUiState ui) async {
  final project = app.project;
  if (project == null) return;
  try {
    final done = await app.withBusyCard(l10n.unpackingProject,
        (progress) => project.unpack(onProgress: progress),
        cancel: project.cancelPacking);
    if (done.cancelled) {
      app.postNotice(l10n.unpackCancelled);
    } else if (done.kept > 0) {
      app.postNotice(l10n.unpackKept(done.kept), error: true);
    } else {
      app.postNotice(l10n.unpackedProject(done.written, done.folder),
          done: true);
    }
  } catch (_) {
    app.postNotice(l10n.couldNotUnpackProject, error: true);
  }
  // An unpack saves the project, which is a save to back up like any other.
  final path = project.path();
  if (path != null) ui.backup.saved(path);
  app.notifyDocumentChanged();
}

/// Save the project, asking for a location only when there is not one already,
/// or it is an autosave, or always, for Save as.
///
/// The engine refuses an empty path on a project that has never been saved, so
/// whether to prompt is decided here from `path()` rather than by trying and
/// handling the failure.
///
/// [picker] is the injectable seam a widget test needs: no plugin channel can
/// open a real dialogue in one.
///
/// [pack] is Pack project file: the same save, with every footage item's file
/// written into the `.lum`. A project that packs already, or packs
/// automatically, takes the packing road without being asked.
///
/// [leaving] is a save on the way out of the project, which runs no
/// project-saved script.
Future<void> saveProjectFrb(
  LumitState app,
  LumitUiState ui, {
  bool forcePicker = false,
  Future<String?> Function()? picker,
  bool pack = false,
  bool leaving = false,
}) async {
  final project = app.project;
  if (project == null) return;
  app.sendHeldTyping();

  var target = '';
  final at = project.path();
  final autosave = at == null ? null : autosavePath.firstMatch(at);
  if (forcePicker || at == null || autosave != null) {
    final picked = await (picker ??
        () => autosave == null
            ? pickProjectSaveLocation()
            : pickProjectSaveLocation(
                suggestedName: '${autosave[2]}.lum',
                initialDirectory: autosave[1]))();
    if (picked == null) return;
    target = picked;
  }
  // How the interface is arranged goes into the file, so a project handed to
  // someone else opens the way it was left. Written here rather than as it
  // changes, because this is the moment it is asked for: recording a panel
  // drag into the document would make moving furniture an unsaved change.
  project.setUiState(uiState: ui.backup.stamp(ui.sessionJson(), target));
  try {
    final packs = project.packState();
    final String written;
    if (!pack && !packs.autoPack && packs.packed == 0) {
      written = await project.save(path: target);
      app.postNotice(l10n.savedTo(written));
    } else {
      final saved = await app.withBusyCard(
        l10n.packingProject,
        (progress) => project.savePacked(
            path: target, packAll: pack, onProgress: progress),
        cancel: project.cancelPacking,
        after: pack ? Duration.zero : const Duration(milliseconds: 300),
      );
      if (saved.cancelled) {
        app.postNotice(l10n.packCancelled);
        app.notifyDocumentChanged();
        return;
      }
      written = saved.path;
      if (saved.leftOut > 0) {
        app.postNotice(l10n.packedProjectLeftOut(saved.leftOut), error: true);
      } else if (pack) {
        app.postNotice(l10n.packedProject(saved.packed, written));
      } else {
        app.postNotice(l10n.savedTo(written));
      }
    }
    await handOver(written);
    // Save as gives the project a new path, and the session is filed by path —
    // and the title bar carries the name.
    ui.workspace.rememberProject(written);
    ui.rememberSession();
    app.refreshWindowTitle();
    ui.pushDiscordStatus();
    // Told and not waited for: sending the save is no part of making it.
    ui.backup.saved(written);
    if (!leaving) app.runEventScript?.call(ScriptEvent.save, written);
    // The welcome screen's picture of this project, taken *after* the save and
    // never in front of it: the save is done, the notice is posted, and taking
    // the picture happens on its own time. The fronted composition at the
    // playhead is what it is a picture of, falling back to the project's first
    // comp — a save made from the welcome screen fronts nothing, and a
    // project's first comp is the one its row is recognised by.
    final comps = app.comps();
    unawaited(fileProjectThumbnail(
      written,
      comp: ui.selectedComp ?? (comps.isEmpty ? null : comps.first.$1),
      frame: ui.playheadFrame.value,
    ));
  } catch (_) {
    // The work is still in the document and the journal; say so calmly and let
    // the user pick somewhere writable.
    app.postNotice(
        pack ? l10n.couldNotPackProject : l10n.couldNotSaveProject,
        error: true);
  }
  app.notifyDocumentChanged();
}

/// The Help ▸ Check for updates row, reading whatever the updater is doing.
///
/// Built fresh every time the service notifies, which is what makes one row
/// carry the whole sequence: check, offer, download, restart. Disabled while
/// something is in flight — a second press during a check would start a second
/// one, and there is nothing useful for it to do.
MenuEntry updateMenuEntry(
  BuildContext context,
  LumitState app,
  LumitUiState ui, {
  Future<String?> Function()? savePicker,
}) {
  final updates = ui.updates;
  return MenuEntry(
    updates.menuLabel,
    updates.busy
        ? null
        : () => pressUpdateRow(
              context,
              updates: updates,
              notice: app.postNotice,
              projectIsDirty: () => app.project?.isDirty() ?? false,
              saveProject: () => saveProjectFrb(app, ui, picker: savePicker),
            ),
  );
}

/// The same tree as native macOS menus.
///
/// Two Mac conventions are applied here and nowhere else, because they are only
/// conventions there: the application menu leads the bar, carrying About, the
/// system-provided Services/Hide/Quit rows and Settings — so Settings is lifted
/// out of Edit and About out of Help on that platform alone. Ticks are drawn as
/// a leading mark in the label, since Flutter's platform-menu API has no
/// checked state of its own. For the same reason a row for Lumit Pro, which
/// the in-app menu marks with the Pro badge, says "(Pro)" after its name.
///
/// **The tick is a character here and only here.** Flutter's platform-menu API
/// hands macOS a label and nothing else — [PlatformMenuItem] has no checked
/// state and no leading widget — so there is no channel to put a glyph down.
/// The in-app renderer below draws the set's tick like every other menu; this
/// one prefixes `✓ ` to the label and pads the untick to match. The ceiling is
/// exactly that API: when `PlatformMenuItem` gains a checked state, or when
/// Lumit draws its own bar on macOS, this branch loses its reason to exist.
List<PlatformMenuItem> platformMenusFor(
    BuildContext context, List<MenuSection> menus) {
  final keymap = context.read<LumitUiState>().keymap;
  // The system's bar stays clickable under the busy card and under a window,
  // so a row does nothing while either is up, as a key does.
  final app = context.read<LumitState>();
  VoidCallback? guarded(VoidCallback? run, [String? action]) => run == null
      ? null
      : () {
          if (app.opening.value || app.busy.value != null || lumitModalOpen) {
            return;
          }
          final field = FocusManager.instance.primaryFocus?.context;
          final typing = switch (action) {
            _ when field?.findAncestorWidgetOfExactType<EditableText>() == null =>
              null,
            'edit.undo' => const UndoTextIntent(SelectionChangedCause.toolbar),
            'edit.redo' => const RedoTextIntent(SelectionChangedCause.toolbar),
            'edit.cut' =>
              const CopySelectionTextIntent.cut(SelectionChangedCause.toolbar),
            'edit.copy' => CopySelectionTextIntent.copy,
            'edit.paste' => const PasteTextIntent(SelectionChangedCause.toolbar),
            'edit.delete.selection' =>
              const DeleteCharacterIntent(forward: false),
            'edit.select.all' =>
              const SelectAllTextIntent(SelectionChangedCause.toolbar),
            _ => null,
          };
          if (typing != null) {
            Actions.maybeInvoke(field!, typing);
            return;
          }
          if (action != null) UsageData.note('command', action);
          run();
        };

  List<PlatformMenuItem> rows(List<MenuEntry> items) {
    final out = <PlatformMenuItem>[];
    var group = <PlatformMenuItem>[];
    void flush() {
      if (group.isEmpty) return;
      out.add(PlatformMenuItemGroup(members: group));
      group = [];
    }

    for (final raw in MenuEntry.shown(items)) {
      if (raw.isDivider) {
        flush();
        continue;
      }
      // A live row resolves to whatever it currently reads. The Mac menu is
      // read again whenever the object the row watches speaks (see
      // [_SystemMenuBar]), so this stays in step without the in-app
      // renderer's rebuild-in-place machinery.
      final item = raw.current;
      // The system draws no badge, so a row for Lumit Pro says so in words.
      final text = item.pro != null ? l10n.menuNeedsPro(item.text) : item.text;
      final label = switch (item.checked) {
        true => '✓ $text',
        false => '  $text',
        null => text,
      };
      if (item.children case final children?) {
        group.add(PlatformMenu(label: label, menus: rows(children)));
        continue;
      }
      final chord =
          item.action == null ? null : keymap.rawChordFor(item.action!);
      group.add(PlatformMenuItem(
        label: label,
        // A null callback is how the platform menu draws a row disabled.
        onSelected: guarded(item.onPressed, item.action),
        shortcut: chord == null ? null : activatorForChord(chord),
      ));
    }
    flush();
    return out;
  }

  MenuEntry? take(String title, String label) {
    for (final menu in menus) {
      if (menu.title != title) continue;
      for (final item in menu.items()) {
        if (item.label == label) return item;
      }
    }
    return null;
  }

  final settings = take(l10n.menuEdit, l10n.menuSettings);
  final about = take(l10n.menuHelp, l10n.menuAboutLumit);

  return [
    PlatformMenu(label: 'Lumit', menus: [
      PlatformMenuItemGroup(members: [
        PlatformMenuItem(
            label: l10n.menuAboutLumit,
            onSelected: guarded(about?.onPressed)),
      ]),
      PlatformMenuItemGroup(members: [
        if (settings != null)
          PlatformMenuItem(
            label: l10n.menuSettings,
            onSelected: guarded(settings.onPressed),
            shortcut:
                activatorForChord(keymap.rawChordFor('app.settings') ?? ''),
          ),
      ]),
      const PlatformMenuItemGroup(members: [
        PlatformProvidedMenuItem(
            type: PlatformProvidedMenuItemType.servicesSubmenu),
      ]),
      const PlatformMenuItemGroup(members: [
        PlatformProvidedMenuItem(type: PlatformProvidedMenuItemType.hide),
        PlatformProvidedMenuItem(
            type: PlatformProvidedMenuItemType.hideOtherApplications),
        PlatformProvidedMenuItem(
            type: PlatformProvidedMenuItemType.showAllApplications),
      ]),
      const PlatformMenuItemGroup(members: [
        PlatformProvidedMenuItem(type: PlatformProvidedMenuItemType.quit),
      ]),
    ]),
    for (final menu in menus)
      PlatformMenu(
        label: menu.title,
        menus: rows([
          for (final item in menu.items())
            if (item.label != settings?.label && item.label != about?.label)
              item,
        ]),
      ),
  ];
}

/// The bar on macOS, where the menus are the system's and this draws nothing.
///
/// **Read when something changes, not when the bar is rebuilt.** The system is
/// handed the whole tree at once, every row of every menu with its enablement
/// worked out, where the in-window bar reads one menu as it opens. Working
/// that out asks the engine a few dozen questions, and the bar is rebuilt
/// whenever the shell is, which a resized window does on every frame. So the
/// tree is read here when what it shows has changed — the document, the
/// selection, the shell's own state, the updater's row — and kept. A rebuild
/// hands over what was kept and asks the engine nothing, and because the
/// rows are then the same objects, `PlatformMenuBar` sends the system nothing
/// either. A read that finds every row as it was hands over what was kept too.
class _SystemMenuBar extends StatefulWidget {
  final LumitMenuBarFrb bar;
  final Widget child;

  const _SystemMenuBar({required this.bar, required this.child});

  @override
  State<_SystemMenuBar> createState() => _SystemMenuBarState();
}

class _SystemMenuBarState extends State<_SystemMenuBar> {
  List<PlatformMenuItem> _menus = const [];
  List<PlatformMenuItem> _latestRows = const [];
  late final LumitUiState _ui = context.read<LumitUiState>();
  StreamSubscription<Object>? _edits;

  /// Whether a read is already on its way, so that an edit which says so
  /// three times over is read once.
  bool _stale = false;

  /// Coming back to Lumit, which may be from putting a script in the Scripts
  /// folder.
  late final AppLifecycleListener _back;

  @override
  void initState() {
    super.initState();
    _watch(widget.bar.app);
    _back = AppLifecycleListener(onResume: _markStale);
    // The selection, the updater and the account each speak for themselves,
    // and none tells the shell state. The account is whether Pro's rows say
    // so.
    for (final each in _sources) {
      each.addListener(_markStale);
    }
    _ui.playheadFrame.addListener(_onPlayhead);
  }

  late final List<Listenable> _sources = [
    _ui,
    _ui.selectedLayers,
    _ui.selectedEffects,
    _ui.selectedProperties,
    _ui.selectedGroupHeader,
    _ui.cutClips,
    _ui.cutOverlap,
    _ui.keymap,
    _ui.updates,
    _ui.account,
  ];

  /// Counting down since the playhead last moved.
  Timer? _rest;

  void _onPlayhead() {
    _rest?.cancel();
    _rest = Timer(const Duration(milliseconds: 100), _markStale);
  }

  /// An edit made elsewhere comes down the change stream and one made here is
  /// announced on the state itself, so both are listened to.
  void _watch(LumitState app) {
    app.addListener(_markStale);
    _edits = app.onChange.listen((_) => _markStale());
  }

  void _unwatch(LumitState app) {
    app.removeListener(_markStale);
    _edits?.cancel();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // The first read, once there is a tree above to read the rows against,
    // and another only if something they were built from up there changes.
    _read();
  }

  @override
  void didUpdateWidget(covariant _SystemMenuBar old) {
    super.didUpdateWidget(old);
    if (old.bar.app == widget.bar.app) return;
    _unwatch(old.bar.app);
    _watch(widget.bar.app);
    _markStale();
  }

  @override
  void dispose() {
    _unwatch(widget.bar.app);
    for (final each in _sources) {
      each.removeListener(_markStale);
    }
    _ui.playheadFrame.removeListener(_onPlayhead);
    _rest?.cancel();
    _back.dispose();
    super.dispose();
  }

  void _markStale() {
    if (_stale) return;
    _stale = true;
    scheduleMicrotask(() {
      _stale = false;
      if (mounted) setState(_read);
    });
  }

  void _read() {
    final read = platformMenusFor(context, widget.bar._menus(context));
    final was = _latestRows;
    final rows = _latestRows = [..._systemRows(read)];
    if (rows.length == was.length &&
        Iterable<int>.generate(rows.length)
            .every((i) => _sameSystemRow(rows[i], was[i]))) {
      return;
    }
    var at = 0;
    PlatformMenuItem handed(PlatformMenuItem row) {
      final place = at++;
      return switch (row) {
        PlatformMenu() =>
          PlatformMenu(label: row.label, menus: [...row.menus.map(handed)]),
        PlatformMenuItemGroup() =>
          PlatformMenuItemGroup(members: [...row.members.map(handed)]),
        PlatformProvidedMenuItem() => row,
        _ => PlatformMenuItem(
            label: row.label,
            shortcut: row.shortcut,
            onSelected: row.onSelected == null
                ? null
                : () => _latestRows[place].onSelected?.call(),
          ),
      };
    }

    _menus = [...read.map(handed)];
  }

  @override
  Widget build(BuildContext context) =>
      PlatformMenuBar(menus: _menus, child: widget.child);
}

Iterable<PlatformMenuItem> _systemRows(List<PlatformMenuItem> menus) sync* {
  for (final row in menus) {
    yield row;
    yield* _systemRows(_inside(row));
  }
}

List<PlatformMenuItem> _inside(PlatformMenuItem row) => switch (row) {
      PlatformMenu(:final menus) => menus,
      PlatformMenuItemGroup(:final members) => members,
      _ => const [],
    };

bool _sameSystemRow(PlatformMenuItem a, PlatformMenuItem b) =>
    a.runtimeType == b.runtimeType &&
    a.label == b.label &&
    (a.onSelected == null) == (b.onSelected == null) &&
    _inside(a).length == _inside(b).length &&
    mapEquals(a.shortcut?.serializeForMenu().toChannelRepresentation(),
        b.shortcut?.serializeForMenu().toChannelRepresentation()) &&
    (a is! PlatformProvidedMenuItem ||
        (b is PlatformProvidedMenuItem &&
            a.type == b.type &&
            a.enabled == b.enabled));

/// Holds the subscription to a shortcut-request bump — the palette's
/// Ctrl+Shift+P, the console's Ctrl+Space — and opens its surface when the
/// notifier fires. Draws nothing; it exists only so the menu bar itself stays
/// a plain stateless widget.
class _RequestHotkey extends StatefulWidget {
  final ValueNotifier<int> requests;
  final VoidCallback onRequested;

  const _RequestHotkey({required this.requests, required this.onRequested});

  @override
  State<_RequestHotkey> createState() => _RequestHotkeyState();
}

class _RequestHotkeyState extends State<_RequestHotkey> {
  @override
  void initState() {
    super.initState();
    widget.requests.addListener(_open);
  }

  @override
  void didUpdateWidget(covariant _RequestHotkey old) {
    super.didUpdateWidget(old);
    if (old.requests != widget.requests) {
      old.requests.removeListener(_open);
      widget.requests.addListener(_open);
    }
  }

  void _open() {
    if (mounted) widget.onRequested();
  }

  @override
  void dispose() {
    widget.requests.removeListener(_open);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}

/// The heading whose menu is up.
///
/// While one menu is open the bar is *in menus*: crossing another heading hands
/// over to it rather than making the user click a second time, which is how the
/// bar behaves in every application these menus sit beside. One for the whole
/// bar, because only one menu is ever open.
String? _openHeading;

class _MenuButton extends StatefulWidget {
  final String title;

  /// Built when the menu opens, not when the bar does — see [MenuSection].
  final List<MenuEntry> Function() items;
  const _MenuButton({required this.title, required this.items});

  @override
  State<_MenuButton> createState() => _MenuButtonState();
}

class _MenuButtonState extends State<_MenuButton> {
  /// Whether this heading's menu is up. The heading keeps its hover face for
  /// as long as it is, so the pointer moving into the menu still shows which
  /// one is open.
  bool _up = false;

  /// Counts the menus this heading has opened, so the close of one it has
  /// just replaced doesn't take the face off the one now up.
  int _opens = 0;

  String get title => widget.title;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final button = MouseRegion(
      // Only once a menu is already open: hovering the bar with nothing open
      // must not start dropping menus at a passing pointer.
      onEnter: (_) {
        if (_openHeading != null && _openHeading != title) _open(context);
      },
      child: HouseButton(
        key: ValueKey<String>('menu-$title'),
        frameless: true,
        snaps: true,
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        onPressed: () => _open(context),
        child: t.tokens.roomed
            ? Text(title, style: t.bodyPrimary.copyWith(color: t.roomInk))
            : Text(title, style: const TextStyle(fontWeight: FontWeight.w400)),
      ),
    );
    return DecoratedBox(
      decoration: _up
          ? BoxDecoration(
              color: t.m.fill,
              borderRadius: BorderRadius.circular(t.tokens.rAction),
            )
          : const BoxDecoration(),
      child: button,
    );
  }

  void _open(BuildContext context) {
    final box = context.findRenderObject();
    if (box is! RenderBox) return;
    final origin = box.localToGlobal(Offset(0, box.size.height));
    _openHeading = title;
    // Built here, once, rather than inside the popup's builder: the rows are
    // this menu's answer at the moment it was asked for.
    final rows = widget.items();
    final mine = ++_opens;
    setState(() => _up = true);
    showLumitPopup<void>(
      context: context,
      position: origin,
      // The bar underneath has to keep feeling the pointer; that is the whole
      // mechanism of handing over to the next heading.
      hoverThrough: true,
      builder: (close) {
        return _OpenMenu(
          title: title,
          child: _MenuList(
              items: rows, close: () => close(null), path: title),
        );
      },
    ).then((_) {
      if (_openHeading == title && mine == _opens) _openHeading = null;
      if (mounted && mine == _opens) setState(() => _up = false);
    });
  }
}

/// The open menu itself, which forgets it is open when it goes.
///
/// Told by disposal rather than by the close call, so a menu that goes with its
/// window — a test ending, a reload — leaves the bar out of menus too, rather
/// than with a heading it thinks is still open.
class _OpenMenu extends StatefulWidget {
  final String title;
  final Widget child;
  const _OpenMenu({required this.title, required this.child});

  @override
  State<_OpenMenu> createState() => _OpenMenuState();
}

class _OpenMenuState extends State<_OpenMenu> {
  @override
  Widget build(BuildContext context) => widget.child;

  @override
  void dispose() {
    // Not if another heading has already taken over: this menu's disposal
    // arrives a frame after the one that replaced it opened.
    if (_openHeading == widget.title) {
      _openHeading = null;
    }
    super.dispose();
  }
}

class _MenuList extends StatefulWidget {
  final List<MenuEntry> items;
  final VoidCallback close;
  final double width;

  /// The menus this list is in, as the palette writes a row's place, so a
  /// row run from here counts towards the palette's recents. Null for rows
  /// borrowed by a right-click elsewhere, which the palette doesn't place.
  final String? path;
  const _MenuList(
      {required this.items, required this.close, this.path, this.width = 300});

  @override
  State<_MenuList> createState() => _MenuListState();
}

/// Stateful for one reason: a [MenuEntry.toggle] row leaves the menu up, so the
/// list has to redraw itself to show the tick it just changed.
class _MenuListState extends State<_MenuList> {
  @override
  Widget build(BuildContext context) {
    final items = MenuEntry.shown(widget.items);
    final close = widget.close;
    final t = ThemeScope.of(context).theme;
    final keymap = context.read<LumitUiState>().keymap;
    // A tick column only where something in this menu is a toggle, so an
    // ordinary menu is not indented for a mark it never shows.
    final ticks = items.any((i) => i.checked != null);
    // No cap of its own: a list taller than the window scrolls and fades in
    // the popup that holds it (popups.dart), menu and flyout alike.
    return FloatSurface(
      width: widget.width,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          for (final item in items)
            if (item.isDivider)
              const MenuDivider()
            else if (item.children case final children?)
              SubmenuRow(
                key: ValueKey<String>('menu-sub-${item.label}'),
                closeParent: close,
                submenu: (dismiss) => _MenuList(
                    items: children, close: dismiss, path: _within(item)),
                child: _label(t, item, ticks: ticks, shortcut: null),
              )
            else if (item.live case final listenable?)
              // Stays open and redraws in place: the point of a live row is
              // to watch what pressing it did.
              ListenableBuilder(
                listenable: listenable,
                builder: (context, _) {
                  final row = item.current;
                  return MenuRow(
                    enabled: row.onPressed != null,
                    onPressed: row.onPressed == null
                        ? () {}
                        : () {
                            _noteRun(row);
                            row.onPressed!();
                          },
                    child: _label(t, row, ticks: ticks, shortcut: null),
                  );
                },
              )
            else
              MenuRow(
                key: item.label == null
                    ? null
                    : ValueKey<String>('menu-row-${item.label}'),
                enabled: item.onPressed != null,
                onPressed: item.onPressed == null
                    ? close
                    : item.keepsMenuOpen
                        ? () {
                            _noteRun(item);
                            item.onPressed!();
                            if (mounted) setState(() {});
                          }
                        : () {
                            _noteRun(item);
                            close();
                            item.onPressed!();
                          },
                child: _label(
                  t,
                  item,
                  ticks: ticks,
                  shortcut: item.action == null
                      ? null
                      : keymap.chordFor(item.action!),
                ),
              ),
        ],
      ),
    );
  }

  /// [item] is run: the palette leads with it next time it opens empty, by
  /// the label the palette gives it.
  void _noteRun(MenuEntry item) {
    if (item.action case final action?) {
      context.read<LumitUiState>().usage.count('command', action);
    }
    final path = widget.path;
    if (path == null) return;
    context.read<LumitUiState>().workspace.noteCommandRun(
        path.isEmpty ? item.text : '$path$palettePathSeparator${item.text}');
  }

  /// Where the rows of [submenu] stand. The palette lists an effect by its
  /// name rather than its place in the Effect menu, so the rows below that
  /// menu are noted by their name alone.
  String? _within(MenuEntry submenu) => switch (widget.path) {
        null => null,
        '' => '',
        final path when path == l10n.menuEffect => '',
        final path => '$path$palettePathSeparator${submenu.text}',
      };

  /// One row's contents: the tick column where the menu has toggles, the name,
  /// and the chord it answers to on the right. A row for Lumit Pro, to an
  /// account without it, wears the badge on the right too, just before any
  /// chord so the chords keep their column, faded to about the chord's weight
  /// so a menu of them doesn't shout.
  Widget _label(LumitTheme t, MenuEntry item,
      {required bool ticks, required String? shortcut}) {
    final style = item.enabled ? null : t.body.copyWith(color: t.textDisabled);
    final text = Text(item.text,
        style: style, maxLines: 1, overflow: TextOverflow.ellipsis);
    return Row(
      children: [
        if (ticks) menuTick(item.checked == true, colour: style?.color),
        if (item.icon case final icon?) ...[
          lumitIcon(icon,
              size: iconSize,
              color: item.enabled ? t.textSecondary : t.textDisabled),
          const SizedBox(width: 8),
        ],
        Expanded(
          child: item.tip == null
              ? text
              : Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: LumitTooltip(message: item.tip!, child: text),
                ),
        ),
        if (item.pro != null)
          const Padding(
            padding: EdgeInsetsDirectional.only(start: 16),
            child: Opacity(opacity: 0.6, child: ProBadge()),
          ),
        if (shortcut != null)
          Padding(
            padding: const EdgeInsetsDirectional.only(start: 16),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: menuChordWidth),
              child: Text(shortcut,
                  textDirection: TextDirection.ltr,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: t.small.copyWith(color: t.textMuted)),
            ),
          ),
      ],
    );
  }
}
