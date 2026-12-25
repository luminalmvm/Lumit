// The Project panel, built to the approved redesign mockup.
//
// **In plain terms**: this is the shelf the project's things live on. Top to
// bottom: a search well, a row of column headings, the tree of items, a preview
// card while one thing is picked, and a bottom bar carrying the new-item controls
// at the left and a factual count at the right.
//
// **Where the panel's parts live.** This file is the panel itself — the walk
// of the document, the caches that walk fills, the selection, and the
// commands. The furniture is `project_chrome_frb.dart` (preview card, search
// row, column headings, scrollbar, bottom bar), one tree line is
// `project_row_frb.dart`, the right-click menu is `project_menu_frb.dart`, and
// the measurements and column arithmetic every one of them reads are in
// `project_columns_frb.dart`. Those four are re-exported from here, so
// everything that imported this panel still sees one library.
//
// **Behaviour is unchanged from the panel this replaces.** A click selects the
// instant the button goes down; a click on the lone selected row *opens* it,
// which makes a double-click "select, then open" in one motion, and what
// opening means is the item's own answer: a comp fronts, footage
// raises New composition on it, a folder shows or hides its children. Renaming
// is `Enter` or the row menu. A right-click raises that menu; footage and comp
// rows drag onto the Timeline (a comp lands as a Precomp layer);
// double-clicking empty space imports, and files dragged in from the OS file
// manager import the same way — the panel lights up while they hover.
// A right-click anywhere brings up what can be done there: on a row, on the
// blank ground and on the headings. Missing footage wears the mockup's
// `missing` badge, and that badge *is* the relink control — clicking it opens
// the file picker, which is where the old inline "Relink…" button's job went.
// The "show only missing" filter moved onto the bottom bar's count, which
// reads `1 missing · 10 items`: the owner's order, with the total hard right
// where the eye looks for it and the broken half beside it.
//
// **What the panel reads and when.** The handles *are* the identity: a row
// holds an `ItemReference` and calls `rename`/`delete`/`duplicate` straight on
// it. Everything a row *draws* — its name, its column values, its badge — is
// handed to it by the panel's own walk, and every engine answer that walk needs
// (a status probe, a media probe, a comp's settings, a folder's child count) is
// cached until a change could have altered it. That is what keeps a hover, which
// rebuilds one row, costing nothing at the bridge (the budget test expects zero).

import 'dart:typed_data';
import 'package:flutter/rendering.dart' show ScrollCacheExtent, SliverGridLayout, SliverGridGeometry, SliverConstraints;
import 'dart:convert';
import 'dart:math' as math;
import 'package:crypto/crypto.dart';
import '../src/rust/api/template/media_library.dart';
import '../src/rust/api/presets/preview.dart' show presetStage;
import '../src/rust/api/shell.dart' show revealInFolder;
import '../src/rust/api/template/library.dart';
import '../state/media_library.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../shell/theme_name_dialog.dart';
import '../shell/settings_account.dart' show askBefore;
import 'asset_preview_frame.dart';
import 'media_placement.dart';
import 'media_waveform.dart';
import 'timeline_extras_frb.dart' show DoubleTap, Segment, SegmentOption;
import 'dart:async';
import 'dart:io';
import 'dart:ui' as ui;

import 'package:lumit_flutter/l10n/engine_labels.dart';
import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/foundation.dart' show listEquals, setEquals;
import 'package:flutter/gestures.dart' show kBackMouseButton, kForwardMouseButton;
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/folder.dart' show FolderReference;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/styles.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/share.dart' show BridgeFootageHere;
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/strings.dart';
import '../shell/interpret_footage_frb.dart';
import '../shell/lottie_import_frb.dart';
import '../shell/menu_bar_frb.dart' show importFootageFrb, pasteSelectionFrb;
import '../shell/run_script_frb.dart' show isScriptFile, runDroppedScripts;
import '../state/drag_payloads.dart' show TemplateDragData, droppedProjectItems, LibraryDragData;
import '../state/file_dialogs.dart';
import '../state/template_library.dart';
import '../state/timecode.dart';
import '../state/workspace.dart' show Workspace;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/name_direction.dart';
import '../widgets/middle_ellipsis.dart';
import '../widgets/drag_out.dart';
import '../widgets/edge_fade.dart';
import '../widgets/row_marquee.dart';
import 'project_chrome_frb.dart';
import 'project_columns_frb.dart';
import 'project_menu_frb.dart';
import 'project_row_frb.dart';
import 'template_place.dart' show bringTemplate, placeTemplateAtPlayhead;
import 'timeline_extras_frb.dart' show showMenuAt;

export 'project_chrome_frb.dart';
export 'project_columns_frb.dart';
export 'project_row_frb.dart';
part 'asset_browser.dart';
part 'asset_layout.dart';
part 'asset_tile.dart';
part 'library_panel.dart';
part 'library_actions.dart';
part 'project_browser.dart';


/// The longer edge the preview card's thumbnail is decoded at: the card draws
/// it 128 logical px wide, so 2× for crispness on a high-DPI display.
const int _thumbMaxEdge = 256;

/// Put what the OS file manager dropped on the Project panel down the road it
/// belongs on, and say whether anything was imported.
///
/// **In plain terms**: dropping files on the panel is the same command as
/// **File › Import footage**, so it goes through the same call — one undo step
/// for the whole batch, the probe worker started per file, image sequences
/// spotted by the engine rather than here.
///
/// Three shapes arrive and each is answered differently:
///
/// * a **folder** is read all the way down for the files the import filter
///   offers, sorted, and handed over as if they had been picked, each with
///   the folder it was in so the project gets the same folders. A folder of
///   numbered stills becomes one image-sequence item: the engine sees the run
///   and folds it, and folds every later frame of the same run into the item
///   it already made. **File › Import folder** comes here too;
/// * a **`.lum`** or an After Effects **`.aep`/`.zip`** is *not* opened
///   quietly. Opening a project throws away the one on screen, and importing
///   an After Effects project is a long conversion with a report at the end;
///   neither should happen because something landed on a panel. The status
///   line names the menu road instead;
/// * anything else is handed to the engine as footage. The list above is the
///   *dialogue's* filter, not the engine's — a format the picker does not
///   think to offer still imports, and a file the engine cannot read wears the
///   panel's own missing badge, which is a truer answer than silence.
Future<bool> importDroppedPaths(LumitState state, List<String> dropped, {FolderReference? parent}) async {
  final media = <String>[];
  final bins = <String>[];
  var isProject = false;
  var isAe = false;
  String nameOf(FileSystemEntity entry) => entry.path
      .split(RegExp(r'[/\\]'))
      .lastWhere((part) => part.isNotEmpty, orElse: () => '');
  // A folder that can't be read is passed over, and so is anything hidden,
  // which is where a Mac leaves its `._clip.mov` shadows on a shared drive.
  void walk(Directory folder, String bin) {
    final List<FileSystemEntity> entries;
    try {
      entries = folder.listSync(followLinks: false)
        ..sort((a, b) => a.path.compareTo(b.path));
    } on FileSystemException {
      return;
    }
    for (final entry in entries) {
      if (nameOf(entry).startsWith('.')) continue;
      if (entry is Directory) {
        walk(entry, '$bin/${nameOf(entry)}');
      } else if (footageExtensions.contains(_extensionOf(entry.path))) {
        media.add(entry.path);
        bins.add(bin);
      }
    }
  }

  for (final path in dropped) {
    final folder = Directory(path);
    if (folder.existsSync()) {
      walk(folder, nameOf(folder));
      continue;
    }
    switch (_extensionOf(path)) {
      case 'lum':
        isProject = true;
      case 'zip' when styleReadPackage(path: path) is BridgeStyleOutcome_Ready:
        break;
      case 'aep':
      case 'zip':
        isAe = true;
      case 'lfx':
      case 'lumstyle':
      case 'lumt':
      case 'lumfx':
      case 'lumtheme':
        break;
      default:
        media.add(path);
        bins.add('');
    }
  }
  if (isProject) state.postNotice(l10n.dropProjectFile);
  if (isAe) state.postNotice(l10n.dropAeProject);
  return state.importFootagePaths(media, bins: bins, parent: parent);
}

String _extensionOf(String path) {
  final dot = path.lastIndexOf('.');
  return dot < 0 ? '' : path.substring(dot + 1).toLowerCase();
}

class ProjectPanelFrb extends StatefulWidget {
  /// The relink file picker seam (chosen path, or null when cancelled). Defaults
  /// to the real footage picker; tests inject their own so no plugin channel
  /// opens.
  final Future<String?> Function()? relinkPicker;

  /// The import picker seam, for the bottom bar's button and the double-click.
  /// Same reason: a widget test must never open a plugin channel.
  final Future<List<String>> Function()? importPicker;

  const ProjectPanelFrb({super.key, this.relinkPicker, this.importPicker});

  @override
  State<ProjectPanelFrb> createState() => _ProjectPanelFrbState();
}

class _ProjectPanelFrbState extends State<ProjectPanelFrb>
    with WidgetsBindingObserver {
  bool get _missingOnly => _browse.filter==_Filter.missing;

  /// The live search needle (docs/07 §3.1): lowercase, empty means "show all".
  void _redraw() {
    if (mounted) setState(() {});
  }

  late _Browse _browse;
  late final _Browse _shared;
  bool _library=false;
  final _libraryKey=GlobalKey<_LibraryContentsState>();

  void _switch(bool library) {
    if(_library==library)return;
    _searchFocus.unfocus();
    if(library) {
      if(_vScroll.hasClients)_browse.offsets[_browse.folder]=_vScroll.offset;
      _shared.displayLike(_browse);
    }else{
      _browse.displayLike(_shared);
      _restoreScroll(_vScroll,_browse);
    }
    setState(()=>_library=library);
  }

  void _toLibrary(){
    if(_boundUi?.libraryPickRequest.value!=null)_switch(true);
  }
  bool get _inLibrary => _library && _boundUi?.activePanel==Panel.project;

  late _BrowserLayout _layout;
  final _parents=<String,String>{};
  final _positions=<String,int>{};
  final _probeQueue=<String>{};
  final TextEditingController _searchController = TextEditingController();
  String _search = '';

  /// The search field's focus, owned here so `Ctrl+F` can put the cursor in it
  /// (docs/07 §15, "Panels").
  final FocusNode _searchFocus = FocusNode();

  /// The sideways scroll the width ladder's last step rides on (§12A.6): below
  /// [projectMinWidth] the tree keeps its width and slides instead of shrinking
  /// any further.
  final ScrollController _hScroll = ScrollController();
  final ScrollController _vScroll = ScrollController();

  /// The shell state this panel is listening to, so the listener can be taken
  /// off the same object it was put on.
  LumitUiState? _boundUi;

  StreamSubscription<ScopedChange>? _changes;

  @override
  void initState() {
    super.initState();
    // Edits made ELSEWHERE reach us here — the menu bar, an undo, another panel.
    // That is the point of the scoped-change stream: no panel has to be told
    // about an edit it did not make, and none has to poll.
    //
    // Only `items` changes concern this panel, and each drops what is known of
    // the items it names — see `op_scope` and `touched_items` in
    // api/state/scope.rs.
    //
    // This panel's own edits do *not* wait for the round trip; each calls
    // `_documentChanged` directly. Waiting would put a Rust→Dart hop between a
    // click and the row updating, for information this panel already had — and it
    // would make the panel untestable without real async, since a fake-async test
    // never delivers an FFI stream event.
    final state = Provider.of<LumitState>(context, listen: false);
    _usageState = state..addListener(_scheduleUsage);
    _scheduleUsage();
    _changes = state.onChange.listen((event) {
      if (event.items) {
        _documentChanged(event.touched?.map((id)=>'$id'));
      } else {
        _scheduleUsage();
      }
      _scheduleCardUses();
    });
    WidgetsBinding.instance.addObserver(this);
    _searchController.addListener(() {
      final needle = _searchController.text.trim().toLowerCase();
      if (needle == _search) return;
      if (_vScroll.hasClients) _vScroll.jumpTo(0);
      _clearPick();
      setState(() => _search = needle);
    });
    // Enter renames the lone selected item — the same key the
    // Timeline gives its layers. Registered on the hardware keyboard like the
    // Timeline's commands; the handler stands down for modals, focused
    // fields, and whenever this panel is not the active one.
    HardwareKeyboard.instance.addHandler(_onKey);
    // `Ctrl+F` puts the cursor in the search field (docs/07 §15). The shell
    // asks rather than reaching in, and this answers only while the Project
    // panel is the focused one — the Effects & presets panel answers the same
    // request for its own field.
    _boundUi = Provider.of<LumitUiState>(context, listen: false);
    _browse=_Browse(_boundUi!.workspace,false);
    _shared=_Browse(_boundUi!.workspace,true);
    _boundUi!.libraryPickRequest.addListener(_toLibrary);
    _layout=_BrowserLayout(_browse,180,0);
    unawaited(MediaLibrary.current.ready);
    _boundUi!.model.addListener(_scheduleCardUses);
    _boundUi!.panelSearchRequest.addListener(_onSearchRequested);
    // `Ctrl+A` selects every item this panel is showing, asked for the
    // same way the search focus is: the shell routes the chord to whichever
    // panel is focused rather than deciding what "everything" means itself.
    _boundUi!.selectAllRequest.addListener(_onSelectAllRequested);
    _boundUi!.projectPickRequest.addListener(_onPickRequested);
    // Delete, Copy, Cut and Paste act on the picked items while this panel is
    // the focused one, and fall through to whoever claimed them before.
    _priorDelete = _boundUi!.deleteClaim;
    _priorCopy = _boundUi!.copyClaim;
    _priorCut = _boundUi!.cutClaim;
    _priorPaste = _boundUi!.pasteClaim;
    _boundUi!
      ..deleteClaim = _deleteClaim
      ..copyClaim = _copyClaim
      ..cutClaim = _cutClaim
      ..pasteClaim = _pasteClaim;
    _updates = TemplateUpdates.of(state, _boundUi!)
      ..addListener(_updatesChanged);
  }

  late final TemplateUpdates _updates;

  void _updatesChanged() {
    if (mounted) setState(() {});
  }

  Future<void> _updateTemplates(Iterable<UuidValue> comps) async {
    await _updates.update(comps);
    if (mounted) _documentChanged();
  }

  List<UuidValue> _updatesIn(FolderReference folder) {
    final found = <UuidValue>[];
    void walk(ItemReference item) {
      switch (item) {
        case ItemReference_Composition(:final field0)
            when _updates.forComp(field0.internalid) != null:
          found.add(field0.internalid);
        case ItemReference_Folder(:final field0):
          try {
            field0.getChildren().forEach(walk);
          } catch (_) {}
        default:
      }
    }

    walk(ItemReference.folder(folder));
    return found;
  }

  bool Function()? _priorDelete, _priorCopy, _priorCut, _priorPaste;

  List<ItemReference> _copied = const [];
  String _copiedNames = '';
  UuidValue? _copiedFrom;

  bool get _keysAreOurs => mounted && !_library && _boundUi?.activePanel == Panel.project;

  List<ItemReference> get _picked => [
        for (final id in _visibleIds)
          if (_selectedIds.contains(id)) _itemById[id],
      ].whereType<ItemReference>().toList();

  bool _deleteClaim() {
    if (_inLibrary) {
      _libraryKey.currentState?._deleteSelected();
      return true;
    }
    if (!_keysAreOurs) return _priorDelete?.call() ?? false;
    final picked = _picked;
    if (picked.isEmpty){
      if(_browse.folder.isNotEmpty && HardwareKeyboard.instance.isLogicalKeyPressed(LogicalKeyboardKey.backspace)){
        _enterFolder(_parents[_browse.folder]??'',0);
      }
      return true;
    }
    deleteProjectItems(context, picked).then((deleted) {
      if (!deleted || !mounted) return;
      _selectedIds.clear();
      _publishPicks();
      _publishSelection();
      _documentChanged(picked.map(projectItemId));
    });
    return true;
  }

  bool _copyClaim() {
    if (_inLibrary) return true;
    if (!_keysAreOurs) {
      // A copy anywhere else is what the next paste here should not undo.
      _copied = const [];
      return _priorCopy?.call() ?? false;
    }
    _copyItems(_picked);
    return true;
  }

  void _copyItems(List<ItemReference> items) {
    _copied = items;
    _copiedNames = _copied.map(_nameOf).join('\n');
    _copiedFrom = Provider.of<LumitState>(context, listen: false)
        .project
        ?.internalid;
    if (_copied.isNotEmpty) {
      unawaited(Clipboard.setData(ClipboardData(text: _copiedNames)));
    }
  }

  /// Taken and dropped: items do not move by cut and paste, and a layer in
  /// the Timeline must not go because the keys were pressed here.
  bool _cutClaim() => _inLibrary || _keysAreOurs || (_priorCut?.call() ?? false);

  bool _pasteClaim() {
    if (_inLibrary) return true;
    if (!_keysAreOurs) {
      return _priorPaste?.call() ?? false;
    }
    unawaited(_pasteCopied());
    return true;
  }

  Future<void> _pasteCopied() async {
    final app = Provider.of<LumitState>(context, listen: false);
    final items = _copied, names = _copiedNames, ui = _boundUi;
    String? held;
    try {
      held = (await Clipboard.getData(Clipboard.kTextPlain))?.text;
    } catch (_) {
      held = names;
    }
    if (!mounted) return;
    if (held == names && app.project?.internalid == _copiedFrom) {
      await _duplicate(items);
      return;
    }
    _copied = const [];
    if (ui != null) {
      await pasteSelectionFrb(app, ui, ui.selectedComp, ui.selectedLayer.value);
    }
  }

  Future<void> _duplicate(List<ItemReference> items,
      {ItemReference_Folder? folder}) async {
    // Pasting into a folder is one thing to undo, the copy and the filing both.
    final project = Provider.of<LumitState>(context, listen: false).project;
    final group = folder != null && project != null;
    if (group) project.beginUndoGroup();
    final List<ItemReference> copies;
    try {
      copies = await duplicateProjectItems(context, items);
      if (copies.isEmpty || !mounted) return;
      if (folder != null) _fileInto(folder, copies);
    } finally {
      if (group) project.endUndoGroup();
    }
    _pick(copies);
  }

  void _onPickRequested() {
    final item = _boundUi?.projectPickRequest.value;
    if (mounted && item != null) _showItems([item]);
  }

  void _showItems(List<ItemReference> items){
    if(items.isEmpty)return;
    _switch(false);
    _browse.filter=_Filter.all;
    _searchController.clear();
    _labelFilter=null;
    _pick(items);
    SchedulerBinding.instance.addPostFrameCallback((_){
      if(!mounted||_library||!_vScroll.hasClients)return;
      final index=_visibleIds.indexOf(projectItemId(items.first));
      if(index>=0)_revealRow(index);
    });
  }

  void _pick(List<ItemReference> items) {
    final ids = {for (final item in items) projectItemId(item)};
    String? parent;
    bool holds(ItemReference at,[String folder='']) {
      if (ids.contains(projectItemId(at))) {
        parent??=folder;
        return true;
      }
      if (at is! ItemReference_Folder) return false;
      final inside =
          at.field0.getChildren().fold(false, (hit, c) => holds(c,projectItemId(at)) || hit);
      if (inside) _closedFolders.remove(projectItemId(at));
      return inside;
    }

    final project = Provider.of<LumitState>(context, listen: false).project;
    for (final root in project?.getItems() ?? const <ItemReference>[]) {
      holds(root);
    }
    if (_browse.folder.isNotEmpty && parent!=null && parent!=_browse.folder){
      _browse.go(parent!, _vScroll);
    }
    // The rows have not been drawn with them yet, and the selection is
    // published from what the rows hold.
    for (final item in items) {
      _itemById[projectItemId(item)] = item;
    }
    _selectedIds
      ..clear()
      ..addAll(ids);
    _anchorId = _cursorId = ids.last;
    _publishPicks();
    _publishSelection();
    _documentChanged(ids);
  }

  void _onSearchRequested() {
    if (!mounted || _library) return;
    if (_boundUi?.searchRequestIsFor(Panel.project) ?? false) {
      _searchFocus.requestFocus();
    }
  }

  /// Every row currently listed — which is every row the *search and the label
  /// filter* leave, and the open folders' children only. Selecting rows that
  /// are not on screen would be selecting things the user cannot see.
  void _onSelectAllRequested() {
    if (!mounted || _library) return;
    if (!(_boundUi?.selectAllRequestIsFor(Panel.project) ?? false)) return;
    if (_visibleIds.isEmpty) return;
    _selectedIds
      ..clear()
      ..addAll(_visibleIds);
    _anchorId = _cursorId = _visibleIds.last;
    _publishPicks();
    _publishSelection();
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _boundUi?.panelSearchRequest.removeListener(_onSearchRequested);
    _boundUi?.selectAllRequest.removeListener(_onSelectAllRequested);
    _boundUi?.libraryPickRequest.removeListener(_toLibrary);
    _boundUi?.projectPickRequest.removeListener(_onPickRequested);
    _boundUi?.model.removeListener(_scheduleCardUses);
    _usageState.removeListener(_scheduleUsage);
    _updates.removeListener(_updatesChanged);
    final ui = _boundUi;
    if (ui != null) {
      if (ui.deleteClaim == _deleteClaim) ui.deleteClaim = _priorDelete;
      if (ui.copyClaim == _copyClaim) ui.copyClaim = _priorCopy;
      if (ui.cutClaim == _cutClaim) ui.cutClaim = _priorCut;
      if (ui.pasteClaim == _pasteClaim) ui.pasteClaim = _priorPaste;
    }
    WidgetsBinding.instance.removeObserver(this);
    _changes?.cancel();
    _blenderPoll?.cancel();
    _searchController.dispose();
    _searchFocus.dispose();
    _rowPicks.dispose();
    _hScroll.dispose();
    _browse.zoom.dispose();
    _shared.zoom.dispose();
    _vScroll.dispose();
    _cardItem.dispose();
    _cardUses.dispose();
    _dropThumbs();
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event is! KeyDownEvent || !mounted) return false;
    if (lumitModalOpen) return false;
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null)) {
      return false;
    }
    final ui = Provider.of<LumitUiState>(context, listen: false);
    // A per-panel binding is live in the *focused* panel (docs/07 §15); this
    // handler hears every key wherever it lands, so the panel checks that it
    // is the active one itself.
    if(_inLibrary)return _libraryKey.currentState?._onKey(event.logicalKey)??false;
    if (!_keysAreOurs) return false;
    {
      final key=event.logicalKey;
      if(key==LogicalKeyboardKey.enter&&_picked.length==1&&_picked.first is ItemReference_Folder){
        _enterFolder(projectItemId(_picked.first),0);
        return true;
      }
      if (_browse.view==_View.grid && (_itemById[_cursorId] is! ItemReference_Folder ||
          key==LogicalKeyboardKey.arrowUp || key==LogicalKeyboardKey.arrowDown)){
        final step=_layout.step(_visibleIds.indexOf(_cursorId??""),key);
        if(step!=0)return _step(step,extend:HardwareKeyboard.instance.isShiftPressed);
      }
    }
    final action = ui.keymap.actionFor(BridgeKeyContext.project, event);
    if (action == 'item.rename') {
      if (_selectedIds.length != 1 || _renamingId != null) return false;
      if (!_visibleIds.contains(_selectedIds.first)) return false;
      setState(() => _renamingId = _selectedIds.first);
      return true;
    }
    switch (action) {
      case 'item.duplicate':
        if (_picked.isEmpty) return false;
        _duplicate(_picked);
        return true;
      case 'item.select.prev':
        return _step(-1);
      case 'item.select.next':
        return _step(1);
      case 'item.select.prev.extend':
        return _step(-1, extend: true);
      case 'item.select.next.extend':
        return _step(1, extend: true);
      case 'item.folder.close' || 'item.folder.open':
        final id = _cursorId;
        if (id == null || _itemById[id] is! ItemReference_Folder) return false;
        setState(() {
          if (action == 'item.folder.open') {
            _closedFolders.remove(id);
          } else {
            _closedFolders.add(id);
          }
        });
        return true;
    }
    final chosen = [
      for (final id in _visibleIds)
        if (_selectedIds.contains(id))
          if (_itemById[id] case final ItemReference_Footage item) item,
    ];
    final footage = [for (final item in chosen) item.field0];
    if (footage.isEmpty) return false;
    switch (action) {
      case 'footage.interpret':
        showInterpretFootageFrb(
          context: context,
          items: footage,
          subject: footage.length == 1
              ? chosen.single.name()
              : l10n.interpretSeveral(footage.length),
          colour: ui.colourSummary,
        ).then((applied) {
          if (applied && mounted) {
            _documentChanged([for (final f in footage) '${f.internalid}']);
          }
        });
        return true;
      case 'footage.interpretation.remember':
        rememberInterpretation(footage.first);
        return true;
      case 'footage.interpretation.apply':
        if (rememberedInterpretation == null) return false;
        applyRememberedInterpretation(footage);
        _documentChanged([for (final f in footage) '${f.internalid}']);
        return true;
    }
    return false;
  }

  bool _step(int by, {bool extend = false}) {
    if (_visibleIds.isEmpty) return false;
    final at = _visibleIds.indexOf(_cursorId ?? '');
    final next = at < 0
        ? (by > 0 ? 0 : _visibleIds.length - 1)
        : (at + by).clamp(0, _visibleIds.length - 1);
    _select(_visibleIds[next], extend ? SelectMode.range : SelectMode.replace);
    _revealRow(next);
    return true;
  }

  void _revealRow(int at) => _layout.reveal(_vScroll,at);

  /// The items currently selected, by id, in the order the panel lists them.
  /// Held here rather than in `LumitUiState` because nothing outside this panel
  /// reads the full set — only the anchor item is published, for the FX
  /// console, through [_publishSelection].
  ///
  /// A set rather than one id because more than one row can be picked:
  /// `Ctrl`-click adds or removes one, `Shift`-click takes the run between the
  /// last click and this one, and a plain click goes back to just that row — the
  /// selection rules every file list has. Multi-selection is what lets several
  /// clips be dropped on the Timeline, or on New composition, in one gesture.
  final Set<String> _selectedIds = {};

  /// The same set, published for the rows to listen to.
  ///
  /// A click used to be a `setState` on this panel, so lighting one row walked
  /// every item in the project and redrew every row on screen. That was 982
  /// widgets on a 240-item project, and it grew with the project. Each row
  /// listens for its own share of this instead ([_PickedRow]), which is the
  /// Timeline's rule for the same problem.
  final ValueNotifier<Set<String>> _rowPicks = ValueNotifier(const {});

  String? _anchorId;

  String? _cursorId;

  /// Every row id currently drawn, top to bottom, so a `Shift`-click knows what
  /// "between these two" means. Rebuilt with the rows.
  final List<String> _visibleIds = [];

  /// The footage handle behind each row, so a drag can carry the whole selection
  /// without walking the tree again. Rebuilt with the rows.
  final Map<String, FootageReference> _footageById = {};

  final Map<String, ItemReference> _itemById = {};

  /// Decoded media facts per footage id, for the preview card and the Size and
  /// fps columns. Cached because `mediaInfo` probes the file; dropped when the
  /// item changes.
  final Map<String, BridgeMediaInfo?> _mediaInfo = {};

  /// When each footage file was last changed, in seconds since 1970, for the
  /// Date column. Asked with the media facts and kept through a change, so
  /// the column does not blink.
  final Map<String, int> _modified = {};

  /// A composition's own size and rate, for the same two columns. Comp settings
  /// are a synchronous read, so the cache is what keeps them off every rebuild
  /// rather than off the build thread.
  final Map<String, ProjectCells> _compCells = {};

  /// How many things each folder holds, for the Items column — including the
  /// folders that are shut, whose children the walk would otherwise never ask
  /// about.
  final Map<String, int> _childCounts = {};

  /// Where each footage item's file is, for the Path column. Cached with the
  /// rest: it is document data, so it can only change when the document does.
  final Map<String, String> _paths = {};

  /// Which items a composition places, for the `in use` badge, and each item's
  /// colour tag, for the row-icon tint and the chip filter. Both are one walk
  /// of the document engine-side, so they are asked once per document change
  /// and never in a rebuild.
  late final LumitState _usageState;
  Set<String> _used = const {};
  bool _usageQueued = false;
  final Map<String, int> _labels = {};

  /// Each item's name, remembered until the item changes. Reading one is the
  /// dearest question this panel asks - the engine clones the whole item to
  /// answer it.
  final Map<String, String> _names = {};

  /// A rebuild is already booked for the end of this frame.
  ///
  /// The three probes this panel fires - the poster frame, the container's
  /// facts, and whether the file is still on disc - each answer whenever they
  /// answer, and each answer used to call `setState` on its own. Opening a
  /// folder of twenty clips therefore booked up to sixty full rebuilds of the
  /// panel, which is exactly the gesture that felt slowest and exactly the
  /// frames a scroll wants for itself.
  ///
  /// They write into their caches and ask for **one** rebuild instead. Nothing
  /// is lost: every one of them is read during the next build, so the answers
  /// arrive together rather than one frame apart.
  bool _rebuildBooked = false;

  /// Each footage item's proxy, or null where it has none — for the
  /// `proxy` badge and for the row menu's four commands. A document read like
  /// every other entry here, so it is asked once per document change and never
  /// in a rebuild: the budget test expects a hover to cost nothing.
  final Map<String, BridgeProxy?> _proxies = {};

  final Map<String, bool> _models = {};

  /// The project-wide *use proxies* switch, cached with the rest: it is
  /// a document read, so a rebuild must never ask for it again.
  bool? _useProxies;

  /// The colour the swatch filter is holding, or null for "show everything"
  /// (§12A.3a). Session state, like the search text and the shut folders: a
  /// filter is where you are looking, not something about the document.
  int? _labelFilter;

  /// Whether the tree is being narrowed at all — by a search term or by a
  /// held colour. A narrowed tree opens every folder, because what is being
  /// looked for is usually inside one.
  bool get _filtering =>
      _search.isNotEmpty || _labelFilter != null || _onMissing;

  bool _onMissing = false;

  /// Decoded poster frames by footage id, held in RAM for the session so the
  /// preview card never re-decodes for a selection change. A null entry claims
  /// the slot while the decode is in flight (or records that the item has no
  /// picture to give). Dropped, and its image disposed, when the item changes.
  final Map<String, ui.Image?> _thumbs = {};
  final Set<String> _oldThumbs = {};

  /// Whether the rows wear those poster frames too (Settings, **Thumbnails on
  /// footage rows**). Read once per build; the rows are handed the picture
  /// out of [_thumbs], which the walk fills for every drawn row anyway, so
  /// the switch costs nothing at the bridge that the card was not paying.
  bool _thumbnails = false;

  /// The selected footage, in the order the panel lists it. Anything selected
  /// that is not footage — a folder, a comp — is simply not part of a drag.
  List<FootageReference> get _selectedFootage => [
        for (final id in _visibleIds)
          if (_selectedIds.contains(id) && _footageById[id] != null)
            _footageById[id]!,
      ];

  void _clearPick(){
    _anchorId=_cursorId=null;
    _selectedIds.clear();
    _publishPicks();
    _publishSelection();
  }

  void _select(String id, SelectMode mode) {
    _cursorId = id;
    final recent = List<String>.from(_prefs['recent'] as List? ?? const []);
    recent.remove(id);
    recent.insert(0, id);
    _prefs['recent'] = recent.take(100).toList();
    switch (mode) {
      case SelectMode.replace:
        _selectedIds
          ..clear()
          ..add(id);
        _anchorId = id;
      case SelectMode.toggle:
        if (!_selectedIds.remove(id)) _selectedIds.add(id);
        _anchorId = id;
      case SelectMode.range:
        final from = _visibleIds.indexOf(_anchorId ?? id);
        final to = _visibleIds.indexOf(id);
        if (from < 0 || to < 0) {
          _selectedIds.add(id);
          break;
        }
        // The anchor stays put, so widening and narrowing the run with
        // repeated Shift-clicks both work.
        _selectedIds
          ..clear()
          ..addAll(_visibleIds.sublist(
            from < to ? from : to,
            (from < to ? to : from) + 1,
          ));
    }
    _publishPicks();
    _publishSelection();
  }

  Set<String> _boxedOnto = const {};
  (Set<String>, String?, String?) _beforeBox = (const {}, null, null);

  void _dropBox() {
    final (ids, anchor, cursor) = _beforeBox;
    _selectedIds
      ..clear()
      ..addAll(ids);
    _anchorId = anchor;
    _cursorId = cursor;
    _publishPicks();
    _publishSelection();
  }

  void _boxSelect(Rect box) {
    final boxed = [for (final i in _layout.intersecting(box)) _visibleIds[i]];
    final next = {..._boxedOnto, ...boxed};
    if (setEquals(next, _selectedIds)) return;
    _selectedIds
      ..clear()
      ..addAll(next);
    if (boxed.isNotEmpty) _anchorId = _cursorId = boxed.last;
    _publishPicks();
    _publishSelection();
  }

  /// Hand the rows the selection as it now stands.
  ///
  /// A fresh set each time, because a notifier holding the value it already
  /// has tells nobody anything.
  void _publishPicks() {
    _rowPicks.value = Set<String>.unmodifiable(_selectedIds);
    final id = _selectedIds.length == 1 ? _selectedIds.single : null;
    _cardItem.value=id;
    if (_browse.info) {
      _refreshCardUses(id);
      if (_itemById[id] case ItemReference_Footage(:final field0)) {
        _refreshMediaInfo(field0);
      }
    }
    Provider.of<LumitUiState>(context, listen: false)
        .setProjectPicks(_selectedIds);
  }

  final ValueNotifier<String?> _cardItem = ValueNotifier(null);
  final ValueNotifier<int?> _cardUses = ValueNotifier(null);
  bool _cardUsesQueued = false;

  /// Mirror the anchor item to the shell, where the FX console reads
  /// it. The anchor, not the set: the console acts on one thing, the way the
  /// preview card describes one thing. Deselected (a toggle off) or unknown
  /// (a stale id after a delete) publishes null rather than a dead handle.
  void _publishSelection() {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    ui.selectedProjectItem.value =
        _selectedIds.contains(_anchorId) ? _itemById[_anchorId] : null;
    ui.selectedProjectItems.value = _picked;
  }

  String? _renamingId;

  /// Each column's width. Dragging a header seam changes one of these and
  /// leaves the rest alone, so the panel's columns move by exactly what the
  /// drag moved — the Timeline outline's own rule (`_resizeGroup`).
  ///
  /// Session-lived, like the Timeline's group widths and like this panel's own
  /// twirls: nothing writes a column width to the settings file.
  Map<ProjectColumn, double> _columnWidths = {...defaultProjectColumnWidths};

  /// Widen (or narrow) one column, never below what its cells need — and not
  /// at all for a column that has no width of its own to change.
  void _resizeColumn(ProjectColumn column, double delta) => setState(() {
        if (projectColumnIsFixedWidth(column)) return;
        final next = ((_columnWidths[column] ?? 0) + delta)
            .clamp(minProjectColumnWidth(column), 900.0);
        _columnWidths = {..._columnWidths, column: next};
      });

  /// The column the list is sorted by, and which way. Null is the project's
  /// own order, which is how the panel opens. Kept only while the panel is
  /// up, like the column widths, and never written to the settings file.
  ProjectColumn? _sortColumn;
  bool _sortAscending = true;

  String _summary = '';

  Set<ProjectColumn> _hiddenColumns = const {};

  void _columnMenu(Offset at) => showProjectColumnMenu(
        context: context,
        position: at,
        hidden: _hiddenColumns,
        onToggle: (column) => setState(() {
          _hiddenColumns = _hiddenColumns.contains(column)
              ? _hiddenColumns.difference({column})
              : _hiddenColumns.union({column});
        }),
        sort: _sortColumn,
        onSort: _sortTo,
        onReset: () => setState(() {
          _hiddenColumns = const {};
          _columnWidths = {...defaultProjectColumnWidths};
          _sortColumn = null;
          _sortAscending = true;
        }),
      );

  void _sortTo(ProjectColumn? column) => setState(() {
        _sortColumn = column;
        _sortAscending = true;
      });

  void _sortBy(ProjectColumn column) => setState(() {
        _sortAscending = _sortColumn != column || !_sortAscending;
        _sortColumn = column;
      });

  Widget _columnHeader(LumitTheme t, ProjectColumns cols) =>
      projectColumnHeader(t, cols,
          onResize: _resizeColumn,
          sort: _sortColumn,
          ascending: _sortAscending,
          onSort: _sortBy,
          onMenu: _columnMenu);

  /// The rows in the order the sorted column asks for. A row keeps the rows
  /// under it, so a folder still holds its own items and only siblings swap.
  List<_TreeRow> _sortRows(List<_TreeRow> rows, int from, int to) {
    final runs = <(int, int)>[];
    for (var i = from; i < to;) {
      var end = i + 1;
      while (end < to && rows[end].shownDepth > rows[i].shownDepth) {
        end++;
      }
      runs.add((i, end));
      i = end;
    }
    final keys = {for (final (head, _) in runs) head: _sortKey(rows[head])};
    final way = _sortAscending ? 1 : -1;
    runs.sort((a, b) {
      final order = Comparable.compare(keys[a.$1]!, keys[b.$1]!) * way;
      return order != 0 ? order : a.$1 - b.$1;
    });
    return [
      for (final (head, end) in runs) ...[
        rows[head],
        ..._sortRows(rows, head + 1, end),
      ],
    ];
  }

  Comparable<dynamic> _sortKey(_TreeRow row) {
    final item = row.item;
    final id = projectItemId(item);
    ProjectCells cells() => _cellsFor(item, id,
        item is ItemReference_Footage && (_missing[id] ?? false));
    return switch (_sortColumn!) {
      ProjectColumn.name => _naturalKey(_names[id] ?? ''),
      ProjectColumn.items => _childCounts[id] ?? -1,
      ProjectColumn.size => _cellNumber(cells().size),
      ProjectColumn.fps => _cellNumber(cells().fps),
      ProjectColumn.duration => projectClockSeconds(cells().duration),
      ProjectColumn.date => _modified[id] ?? -1,
      ProjectColumn.path => (cells().path ?? '').toLowerCase(),
    };
  }

  static final _digits = RegExp(r'\d+');

  static String _naturalKey(String name) =>
      name.toLowerCase().replaceAllMapped(_digits, (m) {
        final n = m[0]!.replaceFirst(RegExp(r'^0+(?=\d)'), '');
        return '${n.length.toString().padLeft(4, '0')}$n';
      });

  /// A Size or fps cell as a number: the pixel count of `1920×1080`, and the
  /// leading figure of anything else (`25`, `48 kHz`).
  static double _cellNumber(String? cell) {
    if (cell == null) return -1;
    final sides = cell.split('×').map(double.tryParse).toList();
    if (sides case [final w?, final h?]) return w * h;
    return double.tryParse(cell.split(' ').first) ?? -1;
  }

  /// The folders the user has shut, by id. Closed rather than open, so
  /// a project opens showing everything it has — which is what the panel did
  /// before folders could be shut at all. Session state, like the search text:
  /// a twirl is where you are looking, not something about the document.
  final Set<String> _closedFolders = {};

  /// Which footage items failed to resolve, by id.
  ///
  /// Cached because `getStatus` probes the file, which is far too slow to do in a
  /// build — and because the missing-only filter has to know every item's status
  /// at once to decide what to draw. An item's answer is dropped when that item
  /// changes: a probe of every footage file is far too expensive to repeat
  /// because someone nudged a layer value.
  final Map<String, bool> _missing = {};

  final Set<String> _undecodable = {};

  final Map<String, List<String>> _pictures = {};

  final Map<String, BridgeBlenderState> _blender = {};

  final Map<String, FootageReference> _watched = {};
  final Set<String> _reading = {};
  Timer? _blenderPoll;

  /// Back in front, a file may have been changed elsewhere, so each is checked
  /// again, and a 3D model being converted shows it.
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state != AppLifecycleState.resumed) return;
    _missing.removeWhere((id, _) => _models[id] ?? false);
    _oldThumbs.addAll(_thumbs.keys);
    _bookRebuild();
    unawaited(_checkFiles());
  }

  int _check = 0;

  Future<void> _checkFiles() async {
    final check = ++_check;
    final files = <FootageReference>[];
    void walk(ItemReference item) {
      if (item is ItemReference_Footage) files.add(item.field0);
      if (item is ItemReference_Folder) _childrenOf(item).forEach(walk);
    }

    context.read<LumitState>().project?.getItems().forEach(walk);
    for (var at = 0; at < files.length && check == _check; at += 4) {
      await Future.wait(files.skip(at).take(4).map(_checkFile));
      if (!mounted) return;
    }
  }

  Future<void> _checkFile(FootageReference footage) async {
    final id = footage.internalid.toString();
    final epoch = _epoch;
    try {
      final date = await footage.modified();
      if (!mounted || _stale(id, epoch)) return;
      if (date != null && date != _modified[id]) {
        _modified[id] = date;
        _bookRebuild();
      }
      final status = await footage.getStatus();
      if (!mounted || _stale(id, epoch)) return;
      if (_missing.containsKey(id) && _takeStatus(id, status)) {
        setState(() {
          _edits[id] = ++_epoch;
          _mediaInfo.remove(id);
          _thumbs.remove(id)?.dispose();

        });
        return;
      }
      if (status == LumitMediaStatus.missing) return;
    } catch (_) {
      return;
    }
    if (_mediaInfo.containsKey(id)) _refreshMediaInfo(footage, again: true);
  }

  void _pollBlender() {
    for (final MapEntry(key: id, value: footage) in _watched.entries.toList()) {
      BridgeBlenderState? state;
      try {
        state = footage.blenderState();
      } catch (_) {
        state = null;
      }
      if (state != _blender[id]) {
        if (state == null) {
          _blender.remove(id);
        } else {
          _blender[id] = state;
        }
        // A timer tick, so nothing else is drawing a frame to wait for.
        if (mounted) setState(() {});
      }
      // No Blender stays watched, so picking one in Settings shows here.
      final settled = state == null ||
          state is BridgeBlenderState_Failed ||
          state is BridgeBlenderState_NoImporter ||
          state is BridgeBlenderState_Stopped;
      if (settled && !_reading.contains(id)) _watched.remove(id);
    }
    if (_watched.isEmpty) {
      _blenderPoll?.cancel();
      _blenderPoll = null;
    }
    if (mounted) {
      Provider.of<LumitUiState>(context, listen: false).modelTrouble.value =
          switch (_blender.values.firstOrNull) {
        BridgeBlenderState_Converting() => l10n.projectItemConverting,
        BridgeBlenderState_NoBlender() => l10n.projectItemNoBlender,
        BridgeBlenderState_Stopped() => l10n.projectItemStopped,
        null => null,
        _ => l10n.projectItemUndecodable,
      };
    }
  }

  void _stopBlender(ItemReference item) {
    if (item is! ItemReference_Footage) return;
    try {
      item.field0.stopBlender();
    } catch (_) {
    }
    _pollBlender();
  }

  /// Stopped, it converts again: the row is asked after as if it were new, and
  /// the Viewer asks for its frame, which starts it there too.
  void _convertAgain(ItemReference item) {
    if (item is! ItemReference_Footage) return;
    try {
      item.field0.convertAgain();
    } catch (_) {
      return;
    }
    final id = projectItemId(item);
    _blender.remove(id);
    _missing.remove(id);
    _bookRebuild();
    Provider.of<LumitUiState>(context, listen: false).requestFrame();
  }

  /// Bumped whenever the document changes, to key the thumbnail futures so a
  /// relink re-decodes rather than showing the stale picture. The frb equivalent
  /// of v0's `documentEpoch`.
  int _epoch = 0;
  int _cleared = 0;
  final Map<String, int> _edits = {};

  bool _stale(String id, int epoch) =>
      epoch < _cleared || epoch < (_edits[id] ?? 0);

  bool _dropHover = false;

  bool _rootHover = false;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    context.select<LumitState,ProjectReference?>((state)=>state.project);
    if(_library)return _LibraryContents(key:_libraryKey, browse:_shared,project:()=>_switch(false),added:_showItems);
    return _browserPane(_browse,_enterFolder,DragTarget<LibraryDragData>(
      onAcceptWithDetails:(d)async{
        final app=context.read<LumitState>();
        if(d.data.arrangement){await _bringTemplate(d.data.paths.single);}
        else{await importLibraryFiles(app,d.data.paths,parent:_bin);}
        if(mounted)_documentChanged();
      },
      builder:(context,_,__)=>DropTarget(
      onDragEntered: (_) => setState(() => _dropHover = true),
      onDragExited: (_) => setState(() => _dropHover = false),
      onDragDone: (details) async {
        setState(() => _dropHover = false);
        _dropped(await droppedPaths(details.files));
      },
      // Painted over the panel rather than behind it, for the reason the row
      // target gives: the panel draws its own fill, and a drop with no
      // feedback is indistinguishable from one that did nothing.
      // A graphics template from Effects & presets is brought in, and
      // placed nowhere.
      child: DragTarget<TemplateDragData>(
        onAcceptWithDetails: (d) => _bringTemplate(d.data.path),
        builder: (context, templates, _) {
        final lit = _dropHover || _rootHover || templates.isNotEmpty;
        return Container(
        // Always a decoration, only its look changing: one that appears adds
        // a box above the list, which rebuilds it and scrolls it to the top.
        foregroundDecoration: BoxDecoration(
          border: lit ? Border.all(color: t.m.drop, width: 1.5) : null,
          color: lit ? t.m.drop.withValues(alpha: 0.1) : null,
        ),
        child: LayoutBuilder(builder:(context, box)=>_build(context,box.maxWidth,box.maxHeight)),
      );
      },
      ),
    )));
  }

  Future<void> _bringTemplate(String path) async {
    final state = Provider.of<LumitState>(context, listen: false);
    if (await bringTemplate(state, path) != null) _documentChanged();
  }

  Future<void> _dropped(List<String> paths) async {
    final state = Provider.of<LumitState>(context, listen: false);
    final imported = await asOneImport(state, () async {
      final rest = await importLottieFrb(context, state, paths);
      return mounted &&
          await importDroppedPaths(
              state, rest.where((path) => !isScriptFile(path)).toList(),parent:_bin);
    });
    if (!mounted) return;
    if (imported) _documentChanged(const []);
    if (mounted) await runDroppedScripts(context, paths);
  }

  Widget _build(BuildContext context, double width, double height) {
    final t = ThemeScope.of(context).theme;
    final state = context.read<LumitState>();
    final roots = state.project?.getItems() ?? const <ItemReference>[];
    _thumbnails = context.select<LumitUiState,bool>((ui)=>ui.workspace.interface.projectThumbnails);

    if (roots.isEmpty) {
      _browse.folder='';
      _visibleIds.clear();
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if(height>120||width>=478&&height>90)_tools(t,width),
          Expanded(
            child: Stack(fit: StackFit.expand, children: [
              _importOnDoubleTap(child: const SizedBox.expand()),
              Center(
                child: Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  alignment: WrapAlignment.center,
                  children: [
                    HouseButton(
                      key: const ValueKey('project-empty-import'),
                      onPressed: _import,
                      child: Text(l10n.menuImport),
                    ),
                    HouseButton(
                      key: const ValueKey('project-empty-new-comp'),
                      onPressed: () => _newComposition(const []),
                      child: Text(l10n.newComposition),
                    ),
                  ],
                ),
              ),
            ]),
          ),
          _footer(t, items: 0, missing: 0, project: state.project),
        ],
      );
    }

    _refreshMissing(roots);

    // The filter only bites while something is missing, so a healthy project can
    // never trap the user behind an empty "missing only" view.
    final missingCount = _missing.values.where((m) => m).length;
    if(_missingOnly&&missingCount==0)_browse.filter=_Filter.all;
    final missingOnly = _missingOnly;
    _onMissing=missingOnly;

    final rows = <_TreeRow>[];
    _parents.clear();
    _rowById.clear();
    _visibleIds.clear();
    var itemCount = 0;
    final kinds = [0, 0, 0, 0];

    // A row shows when its own name matches, or an ancestor folder's did —
    // searching a folder finds what it holds (docs/07 §3.1). Missing-only is
    // stricter: it is never widened by a folder name, so every visible row is
    // something to fix (docs/07 §3.3).
    // `inherited` is the colour of the nearest ancestor folder that carries
    // one, 0 where no ancestor does (A12). A folder's tag tints what it holds,
    // and an item with a tag of its own overrides it — so what walks down is
    // the effective colour, which makes the nearest tagged ancestor the one
    // that wins without the walk having to look up the tree.
    void walk(
        ItemReference item, int depth, bool ancestorMatched, int inherited,[String parent="", int shownDepth=0]) {
      final id = projectItemId(item);
      _itemById[id] = item;
      _parents[id]=parent;
      itemCount++;
      kinds[switch (item) {
        ItemReference_Composition() => 0,
        ItemReference_Footage() => 1,
        ItemReference_Solid() => 2,
        ItemReference_Folder() => 3,
      }]++;
      // Cached like every other row fact beside it: nothing asks the engine
      // twice for an answer that only a document change can alter.
      // The name was the one that was not, and it is the dearest of them:
      // `ProjectItem::name` clones the whole item across the seam to read one
      // string, so a composition's every layer was copied per row per build.
      final name = _names[id] ??= _nameOf(item);
      final ownMatch = _search.isEmpty || name.toLowerCase().contains(_search) ||
          (item is ItemReference_Footage && (_paths[id]??=_pathOf(item.field0)).toLowerCase().contains(_search));
      final selfMatched = ancestorMatched || ownMatch;
      final isMissingFootage =
          item is ItemReference_Footage && (_missing[id] ?? false);
      final label = _labels[id] ??= _labelOf(item);
      final searchHit = selfMatched ||
          (item is ItemReference_Folder && _subtreeMatches(item));
      // Sound with no picture at all — the probe's own answer, not the zero
      // picture width the panel used to infer it from. A silent
      // still has no sound and a picture that does not run; the old guess
      // called it audio.
      final audio =
          _mediaInfo[id] != null && _mediaInfo[id]!.videoCodec == null;
      // Missing-only is matched on the row's own name alone (docs/07 §3.3).
      // The swatch filter narrows *with* whatever else is running, and on the
      // colour the row is actually **wearing** — its own tag where it has one,
      // the nearest tagged folder's where it has not, and the
      // kind's own default tint where it has neither. Filing a shoot into a
      // red folder colours the shoot, so picking red has to find it — and a
      // just-imported clip visibly wears azure, so picking azure has to find
      // *it*: the filter used to stop at the inherited tag and missed every
      // untagged item showing its per-type colour.
      final worn = label != 0
          ? label
          : inherited != 0
              ? inherited
              : projectDefaultLabel(item, audio: audio);
      final chipHit = _labelFilter == null || worn == _labelFilter;
      final show =
          chipHit && (missingOnly ? isMissingFootage && ownMatch : searchHit);
      // Counted before the row is built rather than after it: the Items cell
      // reads this cache, so counting afterwards left the column one build
      // behind — a folder just filed into still said what it held before.
      final children = item is ItemReference_Folder
          ? _childrenOf(item)
          : const <ItemReference>[];
      if (item is ItemReference_Folder) _childCounts[id] = children.length;
      if (show) {
        _visibleIds.add(id);
        final row = _TreeRow(item, depth, shownDepth, inherited);
        rows.add(row);
        _rowById[id] = row;
      }
      if (item case ItemReference_Footage(:final field0)) {
        _footageById[id] = field0;
      }
      // A closed folder keeps its children to itself — unless a filter is
      // running, which has to be able to find what is inside one. A colour
      // counts as much as a search term here: the items wearing a folder's
      // colour are the ones inside it, so a shut folder would hide exactly
      // what was asked for.
      if (_browse.folder==id||missingOnly||_browse.filter!=_Filter.all||_filtering || !_closedFolders.contains(id)) {
        for (final child in children) {
          walk(child, depth + 1, selfMatched, label != 0 ? label : inherited,id, shownDepth + (show?1:0));
        }
      }
    }

    _footageById.clear();
    _itemById.clear();
    for (final item in roots) {
      walk(item, 0, false, 0);
    }
    _summary = l10n.projectSummary(kinds[0], kinds[1], kinds[2], kinds[3]);
    // Sorted after the walk, off what the walk cached, so the project's own
    // order costs nothing extra and a sorted one asks the engine no more.
    if (_sortColumn != null) {
      final sorted = _sortRows(rows, 0, rows.length);
      rows
        ..clear()
        ..addAll(sorted);
      _visibleIds
        ..clear()
        ..addAll([for (final row in rows) projectItemId(row.item)]);
    }

    _filterRows(rows);
    return ValueListenableBuilder<double>(valueListenable:_browse.zoom,builder:(context,_,__){
    final cols = _browse.view==_View.list?ProjectColumns.forWidth(width,
        widths: _columnWidths, hidden: _hiddenColumns):ProjectColumns(
          items:width>=245,size:false,fps:false,duration:false,date:false,path:false,panelWidth:width);
    _layout=_BrowserLayout(_browse,width,rows.length,tree:rows,
      rootDepth:(_rowById[_browse.folder]?.depth??-1)+1,
      rtl:Directionality.of(context)==TextDirection.rtl);
    final list=_browse.view==_View.list;
    final nav=_browse.folder.isNotEmpty||_browse.back.isNotEmpty||_browse.forward.isNotEmpty||_browse.filter!=_Filter.all;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if(height>120||width>=478&&height>90)_tools(t,width),
        if(height>155&&nav)_navigation(context,_browse,_trail,_enterFolder,_filter,_folderDrop),
        if(list&&height>128)_columnHeader(t, cols),
        Expanded(
          // The import sits **behind** the list, and the list takes the pointer
          // only where a row actually is. That is what makes the gesture the
          // blank space's own. Wrapping the list put the import over every row
          // instead: any two clicks inside the window were a double-tap to it,
          // so a double-click that slipped across a row boundary, or two quick
          // clicks picking one row and then the next, raised the file dialogue.
          //
          // Nothing is lost by a list that no longer takes the whole panel:
          // dragging blank space to scroll only means something when there is
          // no blank space to drag.
          //
          // The scrollbar stands outside all of this. Left to the list, as the
          // app's scroll behaviour would, it covers the list's whole height and
          // takes the pointer before anything behind it hears about it.
          child: SmoothWheel(
            controller: _vScroll,
            child: HouseScrollbar(
              controller: _vScroll,
              notificationPredicate: (n) => n.metrics.axis == Axis.vertical,
              child: ScrollConfiguration(
                behavior:
                    ScrollConfiguration.of(context).copyWith(scrollbars: false),
                child: RowMarquee(
                scroll: _vScroll,
                onStart: (additive) {
                            _beforeBox = ({..._selectedIds},_anchorId,_cursorId);
                            _boxedOnto = additive ? {..._selectedIds} : const {};
                          },
                          onCancel: _dropBox,
                          onSelect: (box, _) => _boxSelect(box),
                child: Stack(
            children: [
              Positioned.fill(
                child: DragTarget<Object>(
                  onWillAcceptWithDetails: (d) {
                    final out = droppedProjectItems(d.data)
                            ?.any((i) => _parents[projectItemId(i)] != _browse.folder) ??
                        false;
                    if (out) setState(() => _rootHover = true);
                    return out;
                  },
                  onLeave: (_) => setState(() => _rootHover = false),
                  onAcceptWithDetails: (d) {
                    setState(() => _rootHover = false);
                    if (dragOut.value) return;
                    final items = droppedProjectItems(d.data)!;
                    if (_itemById[_browse.folder] case final folder?) {
                      _fileInto(folder,items);
                      return;
                    }
                    eachInOneUndo(context.read<LumitState>(), items, (item) => item.moveToRoot());
                    _documentChanged();
                  },
                  builder: (context, _, __) =>
                      _importOnDoubleTap(child: const SizedBox.expand()),
                ),
              ),
              if (rows.isEmpty)
                Center(
                  child: IgnorePointer(
                    child: Text(l10n.noMatches,
                        style: t.body.copyWith(color: t.textSecondary)),
                  ),
                ),
              if(!list)
                _layout.content(_vScroll,rows.length,(context,i)=>NoRowMarquee(child: _treeRow(rows[i],cols)))
              else SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                controller: _hScroll,
                hitTestBehavior: HitTestBehavior.deferToChild,
                child: SizedBox(
                  width: width < projectMinWidth ? projectMinWidth : width,
                  // Only the rows in the viewport are built (docs/13 §5). The
                  // walk above still visits the whole open tree, because a
                  // Shift-click's range and Ctrl+A both mean "every row the
                  // filters leave". What it collects is a list of facts, and a
                  // row becomes a widget when the list reaches it. Every row is
                  // the same height, so the list never has to measure one it
                  // has not built.
                  child: EdgeFade(
                    axis: Axis.vertical,
                    reach: 16,
                    child: ListView.builder(
                    controller: _vScroll,
                    hitTestBehavior: HitTestBehavior.deferToChild,
                    // A little ground under the last row, so a full list still
                    // has somewhere to right-click.
                    padding: const EdgeInsets.only(bottom: projectRowHeight * 2),
                    itemExtent: projectRowHeight,
                    itemCount: rows.length,
                    itemBuilder: (context, i) =>
                        NoRowMarquee(child: _treeRow(rows[i], cols)),
                  ),
                  ),
                ),
              ),
            ],
          )),
              ),
            ),
          ),
        ),
        if (list&&width < projectMinWidth) projectScrollStrip(t, _hScroll),
        // The card describes the one thing picked, so it listens for the
        // selection rather than waiting to be rebuilt with the panel.
        if (_browse.info&&width >= projectWidthForPreview &&
            height >= projectHeightForPreview)
          ValueListenableBuilder<String?>(
            valueListenable: _cardItem,
            builder: (context, id, _) => ValueListenableBuilder<int?>(
              valueListenable: _cardUses,
              builder: (context, uses, _) {
                final item = _itemById[id];
                if (id==null || item == null) return const SizedBox.shrink();
                return projectInfo(t, item, _names[id]??'',_missing[id]??false,_mediaInfo[id],uses,(at)=>_revealUses(item,at),_thumbs[id]);
              },
            ),
          ),
        _footer(t,
            items: _browse.folder.isNotEmpty||_filtering||_browse.filter!=_Filter.all?rows.length:itemCount, missing: missingCount, project: state.project),
      ],
    );
    });
  }

  /// One tree row, built when the list reaches it.
  ///
  /// Everything here comes out of the caches the walk filled, so a row costs
  /// what it draws and nothing at the bridge. The one thing it does not take
  /// from above is whether it is picked: that arrives through [_rowPicks], so
  /// a click redraws the rows whose shading moved and leaves the rest alone.
  Widget _treeRow(_TreeRow row, ProjectColumns cols) {
    final item = row.item;
    final id = projectItemId(item);
    final missing = item is ItemReference_Footage && (_missing[id] ?? false);
    final audio = _mediaInfo[id] != null && _mediaInfo[id]!.videoCodec == null;
    final state = context.read<LumitState>();
    final share = state.share;
    final kind = state.compositionKinds[id];
    if(item is ItemReference_Footage&&_browse.view==_View.list)_requestRow(item.field0,id);
    Widget picked() => _PickedRow(
      key: ValueKey<String>('project-row-$id'),
      picks: _rowPicks,
      id: id,
      builder: (context, selected, lone) => ProjectRowFrb(
        item: item,
        name: _names[id] ??= _nameOf(item),
        depth: _browse.folder.isEmpty?row.depth:math.max(0,row.depth-(_rowById[_browse.folder]?.depth??0)-1),
        openFolder:()=>_enterFolder(id,0),
        preview: _browse.view == _View.list ? null : (title, disclosure) =>
            _tile(item, id, title, missing, kind?.nodeGraph ?? false, disclosure),
        missing: missing,
        undecodable: _undecodable.contains(id),
        missingPictures: [for (final n in _pictures[id] ?? const <String>[]) engineLabel(n)],
        blender: _blender[id],
        onStopBlender: () => _stopBlender(item),
        onConvertAgain: () => _convertAgain(item),
        audio: audio,
        label: _labels[id] ??= _labelOf(item),
        inherited: row.inherited,
        nodeGraph: kind?.nodeGraph ?? false,
        multicam: kind?.multicam ?? false,
        model: _models[id] ??= _isModel(item),
        inUse: _used.contains(id),
        proxy: _proxies.putIfAbsent(
            id,
            () =>
                item is ItemReference_Footage ? item.field0.getProxy() : null),
        standIn: _standIns.putIfAbsent(id, () => _isStandIn(item)),
        people: [
          if (item case ItemReference_Composition(:final field0))
            for (final p in share.inComp(field0))
              (p.colour, p.name, share.lettersOf(p.name)),
        ],
        peopleStale: share.outOfStep,
        holders: share.holding('item:$id'),
        selected: selected,
        renaming: _renamingId == id,
        loneSelection: lone,
        columns: cols,
        cells: _cellsFor(item, id, missing),
        thumbnails: _thumbnails,
        thumb: _thumbnails ? _thumbs[id] : null,
        selectedFootage: () => _selectedFootage,
        picked: () => _picked,
        onSelect: (modifier) => _select(id, modifier),
        onEndRename: () => setState(() => _renamingId = null),
        onMenu: (at) => _itemMenu(item, at),
        onNewComposition: _newComposition,
        folderOpen: _filtering || _browse.filter!=_Filter.all || !_closedFolders.contains(id),
        onToggleFolder: () => setState(() {
          if (!_closedFolders.remove(id)) _closedFolders.add(id);
        }),
        onLocalEdit: _documentChanged,
        onSetLabel: (picked) => _setLabel(item, picked),
        onDropItems: item is ItemReference_Folder
            ? (dropped) => _fileInto(item, dropped)
            : null,
        onFileOut: row.depth == 0 ? null : (items) => _fileOut(item, items),
        onRelink: _relink,
        onUpdate: switch (item) {
          ItemReference_Composition(:final field0)
              when _updates.forComp(field0.internalid) != null =>
            () => _updateTemplates([field0.internalid]),
          _ => null,
        },
      ),
    );
    // A composition row shows who has it open, and in a shared project any
    // row shows who has it selected. Those rows follow the people in it, and
    // the panel is not rebuilt for them. Outside one, only compositions do.
    final rowWidget= item is ItemReference_Composition || share.active
        ? ValueListenableBuilder<int>(
            valueListenable: share.roster,
            builder: (context, _, __) => picked())
        : picked();
    if(_browse.view==_View.list && audio && !missing && item is ItemReference_Footage){
      final seconds=_seconds(_mediaInfo[id]);
      final path=_paths[id]??=_pathOf(item.field0);
      if(path.isNotEmpty && seconds>0) return _AudioSkim(key:ValueKey(id),path:path,seconds:seconds,child:rowWidget);
    }
    return rowWidget;
  }

  Widget _searchRow(LumitTheme t) => projectSearchRow(
        t,
        controller: _searchController,
        focus: _searchFocus,
        labelFilter: _labelFilter,
        onFilter: (picked) { _clearPick();setState(() => _labelFilter = picked);},
      );

  /// The bottom bar. The proxies switch is a document read, so it comes off
  /// this panel's cache rather than being asked for again per build.
  Widget _footer(LumitTheme t,
          {required int items,
          required int missing,
          ProjectReference? project}) =>
      GestureDetector(
        behavior: HitTestBehavior.opaque,
        onSecondaryTapUp: (d) => _groundMenu(d.globalPosition),
        child: projectFooter(
        t,
        items: items,
        missing: missing,
        summary: _summary,
        picks: _rowPicks,
        hasProject: project != null,
        useProxies: project != null && (_useProxies ??= project.useProxies()),
        missingOnly: _missingOnly,
        onToggleMissing: () => _filter(_missingOnly?_Filter.all:_Filter.missing),
        onImport: _import,
        onNewFolder: _newFolder,
        onNewComposition: _newComposition,
        onToggleProxies: () => _toggleProxies(project),
      ),
      );

  void _toggleProxies(ProjectReference? project) {
    if (project == null) return;
    project.setUseProxies(useProxies: !(_useProxies ?? false));
    _documentChanged();
  }

  /// What is on the clipboard's mind, for a paste from a menu: into [folder]
  /// when one is given, beside the originals otherwise. Null with nothing to
  /// paste, which greys the row.
  VoidCallback? _pasteAction({ItemReference_Folder? folder}) =>
      _copied.isEmpty ? null : () => _duplicate(_copied, folder: folder);

  void _itemMenu(ItemReference item, Offset at) {
    final id = projectItemId(item);
    final row = _rowById[id];
    final targets = _targets(item);
    final anyMissing = _missing.values.any((m) => m);
    final folder = item is ItemReference_Folder ? item : null;
    final info = _mediaInfo[id];
    final match=_libraryMatch(item);
    showProjectMenuFrb(
      context: context,
      onSaveLibrary:(copy)=>_saveItems(context.read<LumitState>(),targets,'',copy:copy),
      onRevealLibrary:match==null?null:(){
        _openLibrary(match.id);
      },
      onPoster:_positions.containsKey(id)?()=>_setPoster(id):null,
      starred:targets.every((e)=>_starred(projectItemId(e))),
      onFavourite:()=>_toggleStars(targets.map(projectItemId).toList()),
      item: item,
      missing: item is ItemReference_Footage && (_missing[id] ?? false),
      position: at,
      onFindMissing:
          anyMissing ? () => _filter(_Filter.missing) : null,
      onLocalEdit: _documentChanged,
      onStartRename: () => setState(() => _renamingId = id),
      onSetLabel: (picked) => _setLabel(item, picked),
      label: _labels[id] ?? 0,
      inherited: row?.inherited ?? 0,
      onRelink: switch (item) {
        ItemReference_Footage(:final field0) => () => _relink(field0),
        _ => null,
      },
      proxy: _proxies[id],
      // The same picker seam the relink uses: picking a proxy file and
      // picking a replacement are the same gesture over the same dialogue,
      // and tests inject one stub for both.
      proxyPicker: widget.relinkPicker,
      // Read here, not in build: raising the menu is a gesture.
      folders: _folderChoices(item),
      onMoveToFolder: (target) => _fileInto(target, _targets(item)),
      onPick: _pick,
      targets: targets,
      atRoot: targets
          .every((t) => (_rowById[projectItemId(t)]?.depth ?? 0) == 0),
      // Until it is probed, a file might have sound.
      hasAudio: info == null || info.audioCodec != null,
      onCopy: () => _copyItems(targets),
      onPaste: _pasteAction(folder: folder),
      onOpenFolder: folder == null ? null : () => _enterFolder(id, 0),
      onNewFolder: _newFolder,
      onNewComposition: _newComposition,
      onUpdateTemplate: switch (item) {
        ItemReference_Composition(:final field0)
            when _updates.forComp(field0.internalid) != null =>
          () => _updateTemplates([field0.internalid]),
        _ => null,
      },
      onUpdateAll: switch (item) {
        ItemReference_Folder(:final field0)
            when field0.internalid ==
                Provider.of<LumitState>(context, listen: false)
                    .project
                    ?.templatesFolderItem(name: l10n.templatesFolder) =>
          switch (_updatesIn(field0)) {
            final comps when comps.isNotEmpty => () => _updateTemplates(comps),
            _ => null,
          },
        _ => null,
      },
    );
  }

  void _groundMenu(Offset at) {
    final state = Provider.of<LumitState>(context, listen: false);
    final project = state.project;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final folders = {
      for (final id in _visibleIds)
        if (_itemById[id] is ItemReference_Folder) id,
    };
    final hasProject = project != null;
    showProjectGroundMenu(
      context: context,
      position: at,
      onNewComposition: hasProject ? _newComposition : null,
      onNewNodeGraph: hasProject
          ? () async {
              // The one funnel every route to a node graph goes through: it
              // asks for the settings, makes the comp and fronts it.
              await state.newNodeGraph(context);
              if (mounted) _documentChanged(const []);
            }
          : null,
      onNewFolder: hasProject
          ? () {
              project.newFolder(name: '', parent: _bin?.internalid);
              _documentChanged();
            }
          : null,
      onImport: hasProject ? _import : null,
      onImportFolder: hasProject ? _importFolder : null,
      onSaveArrangement:ui.selectedCutPlacements.isEmpty&&ui.selectedLayers.value.isEmpty?null:()=>_saveSelection(context,''),
      onPaste: _pasteAction(),
      onSelectAll: _visibleIds.isEmpty ? null : _selectAll,
      sort: _sortColumn,
      onSort: _sortTo,
      onExpandAll: _closedFolders.isEmpty
          ? null
          : () => setState(_closedFolders.clear),
      onCollapseAll: folders.isEmpty || _closedFolders.containsAll(folders)
          ? null
          : () => setState(() => _closedFolders.addAll(folders)),
      onFindMissing: _missing.values.any((m) => m)
          ? () => _filter(_Filter.missing)
          : null,
      useProxies: _useProxies ?? false,
      onToggleProxies: hasProject ? () => _toggleProxies(project) : null,
      thumbnails: _thumbnails,
      onToggleThumbnails: () {
        ui.workspace.interface.projectThumbnails = !_thumbnails;
        ui.workspace.settingsChanged();
      },
    );
  }

  /// Every row the list is showing, kept so the card and the menu can say what
  /// sits where without walking the tree again. Rebuilt with the rows.
  final Map<String, _TreeRow> _rowById = {};

  void _refreshCardUses(String? id) {
    final item = _itemById[id];
    _cardUses.value =
        item == null || item is ItemReference_Folder ? null : _usesOf(item);
  }

  void _scheduleCardUses() {
    if (!_browse.info || _library || _cardUsesQueued || _cardItem.value == null) return;
    _cardUsesQueued = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _cardUsesQueued = false;
      if (mounted) _refreshCardUses(_cardItem.value);
    });
  }

  void _revealUses(ItemReference item, Offset at) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final comps = compsUsing(item);
    if (comps.length < 2) {
      revealInComposition(ui, item);
      return;
    }
    showMenuAt<void>(
      context: context,
      position: at,
      rows: (close) => [
        for (final (comp, name) in comps)
          MenuRow(
            onPressed: () {
              close(null);
              revealInComposition(ui, item, comp: comp);
            },
            child: Text(name, overflow: TextOverflow.ellipsis),
          ),
      ],
    );
  }

  int _usesOf(ItemReference item) {
    try {
      if (item case ItemReference_Composition(:final field0)) return field0.compositionUseCount();
      return item.uses();
    } catch (_) {
      return 0;
    }
  }

  void _selectAll() {
    _selectedIds
      ..clear()
      ..addAll(_visibleIds);
    _anchorId = _cursorId = _visibleIds.last;
    _publishPicks();
    _publishSelection();
  }

  /// Whether anything under this folder matches the needle, so a folder that
  /// holds a hit stays visible as the path to it.
  bool _subtreeMatches(ItemReference_Folder folder) {
    if (_search.isEmpty) return true;
    for (final child in _childrenOf(folder)) {
      if ((_names[projectItemId(child)] ??= _nameOf(child))
          .toLowerCase()
          .contains(_search)) {
        return true;
      }
      if (child is ItemReference_Folder && _subtreeMatches(child)) return true;
    }
    return false;
  }

  /// The Size, fps and Items values this row can truthfully state, off the
  /// caches the walk fills. A row never works these out itself — it is handed
  /// finished strings, which is what keeps a hover free at the bridge.
  ProjectCells _cellsFor(ItemReference item, String id, bool missing) {
    switch (item) {
      case ItemReference_Footage(:final field0):
        // The path is what the *project* records, so it is worth stating even
        // for a file that is not there — it is where the item is pointing,
        // which is exactly what a relink is about to change.
        final full = _paths[id] ??= _pathOf(field0);
        final cut = full.lastIndexOf(RegExp(r'[/\\]'));
        final path = cut<0?'':full.substring(0,cut);
        if (missing) {
          return ProjectCells(
              size: projectNoValue,
              fps: projectNoValue,
              duration: projectNoValue,
              date: projectNoValue,
              path: path);
        }
        final date = projectDateText(_modified[id]);
        // Blank until the probe the preview card already asks for has
        // answered: the length comes out of that same cache, so no row ever
        // probes on its own account.
        final info = _mediaInfo[id];
        if (info == null) return ProjectCells(date: date, path: path);
        return _mediaCells(info, date: date, path: path);
      case ItemReference_Composition(:final field0):
        return _compCells[id] ??= () {
          final s = field0.getSettings();
          final frames = field0.durationFrames().toInt();
          return ProjectCells(
            size: '${s.width}×${s.height}',
            fps: projectRateText(s.fpsNum, s.fpsDen),
            seconds: s.fpsNum > 0 ? frames * s.fpsDen / s.fpsNum : 0,
            duration: timecodeOfRate(frames, s.fpsNum, s.fpsDen),
          );
        }();
      case ItemReference_Folder():
        final n = _childCounts[id];
        return ProjectCells(items: n?.toString());
      case ItemReference_Solid():
        return const ProjectCells();
    }
  }

  /// Double-clicking the panel's blank space imports, which is the gesture
  /// every editor has and the one people reach for before finding a menu.
  /// One click there lets go of the selection, and a right-click brings up
  /// what can be done with the list.
  Widget _importOnDoubleTap({required Widget child}) => GestureDetector(
        key: const ValueKey('project-empty-area'),
        behavior: HitTestBehavior.opaque,
        onSecondaryTapUp: (d) => _groundMenu(d.globalPosition),
        onDoubleTap: _import,
        onTap: () {
          if (_selectedIds.isEmpty) return;
          _selectedIds.clear();
          _publishPicks();
          _publishSelection();
        },
        child: child,
      );

  void _refreshMediaInfo(FootageReference footage, {bool again = false}) {
    final id = footage.internalid.toString();
    if (_mediaInfo.containsKey(id) && !again) return;
    // Claim the slot first, so a rebuild mid-probe does not probe twice.
    _mediaInfo.putIfAbsent(id, () => null);
    final epoch = _epoch;
    footage.mediaInfo().then((info) {
      if (!mounted || _stale(id, epoch) || info == _mediaInfo[id]) return;
      _mediaInfo[id] = info;
      _bookRebuild();
    }, onError: (_) {});
    if (again) return;
    footage.modified().then((seconds) {
      if (!mounted ||
          seconds == null ||
          _stale(id, epoch) ||
          _modified[id] == seconds) {
        return;
      }
      _modified[id] = seconds;
      _bookRebuild();
    }, onError: (_) {});
  }

  /// Ask for one rebuild at the end of this frame, however many probes have
  /// answered during it. Safe to call from a probe's `then`: it takes no
  /// account of what changed, because every cache it serves is read afresh by
  /// the next build.
  void _bookRebuild() {
    if (_rebuildBooked || !mounted) return;
    _rebuildBooked = true;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      _rebuildBooked = false;
      if (mounted) setState(() {});
    });
    SchedulerBinding.instance.ensureVisualUpdate();
  }

  String _nameOf(ItemReference item) {
    try {
      return item.name();
    } catch (_) {
      return '';
    }
  }

  /// The **folder** a footage item points into. Display data — the engine
  /// reads the path the project records and touches no disk for it.
  ///
  /// The folder, not the whole path, because the Name column two cells left is
  /// already saying the file name: a Path column that repeated it would be the
  /// same fact twice rather than the context §12A.3a asks it to carry, and the
  /// mockup draws a folder (`~/…`) here for exactly that reason.
  ///
  /// Empty when the recorded path is a bare name — a project that has never
  /// been saved, and the footage-beside-the-project convention — because there
  /// genuinely is no folder to state: the reference is relative to wherever
  /// the project lands.
  String _pathOf(FootageReference footage) {
    try {
      final owner=context.read<LumitState>().project;
      return owner==null ? footage.filePath() : libraryPath(owner, footage);
    } catch (_) {
      return '';
    }
  }

  /// This item's colour tag, and whether a composition places it. Both are
  /// document questions with document answers, so both are cached rather than
  /// asked per rebuild; the same calm-on-a-deleted-item rule the name read
  /// follows applies to both.
  int _labelOf(ItemReference item) {
    try {
      return item.label();
    } catch (_) {
      return 0;
    }
  }

  void _scheduleUsage() {
    if (_usageQueued) return;
    _usageQueued = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _usageQueued = false;
      if (!mounted) return;
      final project = _usageState.project;
      final used = project?.usedItemIds().map((id) => id.toString()).toSet() ??
          const <String>{};
      if (!setEquals(_used, used)) setState(() => _used = used);
    });
  }

  bool _isModel(ItemReference item) {
    if (item case ItemReference_Footage(:final field0)) {
      try {
        return field0.isModel();
      } catch (_) {
        return false;
      }
    }
    return false;
  }

  /// What a row menu's command acts on: the whole selection when the row is
  /// part of it, and that row alone when it is not. The menu is about what is
  /// picked, and a right-click on an unpicked row is about that row.
  List<ItemReference> _targets(ItemReference item) =>
      _selectedIds.contains(projectItemId(item)) ? _picked : [item];

  void _setLabel(ItemReference item, int label) {
    final targets = _targets(item);
    eachInOneUndo(Provider.of<LumitState>(context, listen: false), targets,
        (target) {
      if (target.label() != label) target.setLabel(label: label);
    });
    _documentChanged(targets.map(projectItemId));
  }

  /// File `items` into `folder` — the drag onto a folder row, and the row
  /// menu's **Move to folder**.
  ///
  /// One undo step for the whole gesture, so undo takes the drop back whole
  /// rather than one item at a time.
  ///
  /// A refusal is calm and silent: the engine turns down a folder dropped into
  /// its own descendant (and anything whose item has since been deleted), and
  /// the rest of the drop still lands.
  void _fileInto(ItemReference folder, List<ItemReference> picked) {
    final items = outermostItems(picked);
    if (folder is! ItemReference_Folder) return;
    // What's in there already stays where it is, rather than being shuffled.
    final inside = {
      for (final c in folder.field0.getChildren()) projectItemId(c),
    };
    final moving = [
      for (final item in items)
        if (!inside.contains(projectItemId(item))) item,
    ];
    if (moving.isEmpty) return;
    moveProjectItems(Provider.of<LumitState>(context, listen: false), moving,
        folder.field0.internalid);
    _documentChanged(const []);
  }

  void _fileOut(ItemReference from, List<ItemReference> items) {
    final state = Provider.of<LumitState>(context, listen: false);
    final id = projectItemId(from);
    List<ItemReference>? above(List<ItemReference> trail, ItemReference at) {
      if (projectItemId(at) == id) return trail;
      if (at is! ItemReference_Folder) return null;
      for (final child in at.field0.getChildren()) {
        final found = above([...trail, at], child);
        if (found != null) return found;
      }
      return null;
    }

    for (final root in state.project?.getItems() ?? const <ItemReference>[]) {
      final trail = above(const [], root);
      if (trail == null) continue;
      if (trail.length > 1) {
        _fileInto(trail[trail.length - 2], items);
      } else if (trail.isNotEmpty) {
        moveProjectItems(state, outermostItems(items));
        _documentChanged(const []);
      }
      return;
    }
  }

  /// The folders a **Move to folder** menu may offer, in the order the panel
  /// lists them, walked at gesture time rather than held: a menu is not a
  /// rebuild path, and the tree it must offer includes folders inside shut
  /// ones, which the panel's own walk never reaches.
  ///
  /// `excluding` drops an item's own subtree — a folder cannot be filed into
  /// itself or into anything it holds, and offering the move only to have the
  /// engine refuse it is a dead entry.
  List<(String, ItemReference)> _folderChoices(ItemReference excluding) {
    final out = <(String, ItemReference)>[];
    final skip = projectItemId(excluding);
    void walk(ItemReference item) {
      if (item is! ItemReference_Folder) return;
      if (projectItemId(item) == skip) return;
      out.add((_nameOf(item), item));
      item.field0.getChildren().forEach(walk);
    }

    (Provider.of<LumitState>(context, listen: false).project?.getItems() ??
            const <ItemReference>[])
        .forEach(walk);
    return out;
  }

  Future<void> _newFolder([ItemReference? on]) async {
    final state = Provider.of<LumitState>(context, listen: false);
    // Filed inside the picked folder when one is picked, at the root
    // otherwise — the folder you are looking at is the one a new folder
    // belongs in. The engine takes it from there: a blank name becomes the
    // next unused "Folder N", and a parent that has since gone leaves the
    // folder at the root rather than refusing to make it.
    final anchor = _anchorId != null ? _itemById[_anchorId] : null;
    final parent = anchor is ItemReference_Folder && _selectedIds.contains(_anchorId)
        ? anchor.field0.internalid : _bin?.internalid;
    state.project?.newFolder(name: '', parent: parent);
    _documentChanged();
  }

  Future<void> _import() async {
    final state = Provider.of<LumitState>(context, listen: false);
    if (await importFootageFrb(context, state, picker: widget.importPicker, parent: _bin) &&
        mounted) {
      _documentChanged(const []);
    }
  }

  Future<void> _newComposition([
    List<FootageReference> footage = const [],
  ]) async {
    final state = Provider.of<LumitState>(context, listen: false);
    final comp = await state.newComposition(context, footage: footage);
    if (comp == null || !mounted) return;
    _documentChanged();
  }

  Future<void> _importFolder() async {
    final state = Provider.of<LumitState>(context, listen: false);
    final folder = await pickFolder();
    if (folder != null && await importDroppedPaths(state, [folder], parent: _bin) && mounted) {
      _documentChanged();
    }
  }

  /// Which footage items are read from a stand-in someone sent, by id. Read
  /// once a row and again when the document changes, which a stand-in
  /// arriving counts as.
  final Map<String, bool> _standIns = {};

  bool _isStandIn(ItemReference item) {
    if (item is! ItemReference_Footage) return false;
    if (!context.read<LumitState>().share.active) return false;
    try {
      return item.field0.shareState().here == BridgeFootageHere.standIn;
    } catch (_) {
      return false;
    }
  }

  final _children = <String,List<ItemReference>>{};
  List<ItemReference> _childrenOf(ItemReference_Folder folder) =>
      _children[projectItemId(folder)] ??= folder.field0.getChildren();

  Future<void> _relink(FootageReference footage) async {
    final changed = await relinkFootage(context.read<LumitState>(), footage, picker: widget.relinkPicker);
    if (mounted && changed) _documentChanged(['${footage.internalid}']);
  }

  void _documentChanged([Iterable<String>? touched]) {
    if (_watched.isNotEmpty) {
      context.read<LumitState>().project?.stopUnusedBlenders();
    }
    setState(() {
      _children.clear();
      if (touched == null) {
        _cleared = ++_epoch;
        _edits.clear();
        _probeQueue.clear();
        _missing.clear();
        _undecodable.clear();
        _mediaInfo.clear();
        _models.clear();
        _labels.clear();
        _names.clear();
        _dropThumbs();
      } else {
        _dropAnswers(touched.toSet());
      }
      _standIns.clear();
      _compCells.clear();
      _childCounts.clear();
      _paths.clear();
      _scheduleUsage();
      _proxies.clear();
      _useProxies = null;
    });
  }

  void _dropAnswers(Set<String> ids) {
    _epoch++;
    for (final id in ids) {
      _edits[id] = _epoch;
      _missing.remove(id);
      _undecodable.remove(id);
      _mediaInfo.remove(id);
      _labels.remove(id);
      _names.remove(id);
      _models.remove(id);
      _thumbs.remove(id)?.dispose();
    }
  }

  void _dropThumbs() {
    for (final image in _thumbs.values) {
      image?.dispose();
    }
    _thumbs.clear();
  }

  void _refreshThumb(FootageReference footage) {
    final id = footage.internalid.toString();
    final again = _oldThumbs.remove(id);
    if (_thumbs.containsKey(id) && !again) return;
    // Claim the slot first, so a rebuild mid-decode does not decode twice.
    _thumbs.putIfAbsent(id, () => null);
    final epoch = _epoch;
    footage.thumbnail(maxEdge: _thumbMaxEdge, frame: 0).then((frame) {
      if (!mounted || _stale(id, epoch)) return;
      if (frame == null || frame.width == 0 || frame.height == 0) {
        _takeThumb(id, null);
        return;
      }
      ui.decodeImageFromPixels(
        frame.rgba,
        frame.width,
        frame.height,
        ui.PixelFormat.rgba8888,
        (image) {
          if (!mounted || _stale(id, epoch)) {
            image.dispose();
            return;
          }
          _takeThumb(id, image);
        },
      );
    }, onError: (_) {});
  }

  void _takeThumb(String id, ui.Image? image) {
    final old = _thumbs[id];
    _thumbs[id] = image;
    if (old != null) {
      setState(old.dispose);
    } else if (image != null) {
      _bookRebuild();
    }
  }

  bool _takeStatus(String id, LumitMediaStatus status) {
    final isMissing = status == LumitMediaStatus.missing;
    final undecodable = status == LumitMediaStatus.undecodable;
    if (_missing[id] == isMissing && _undecodable.contains(id) == undecodable) {
      return false;
    }
    _missing[id] = isMissing;
    if (undecodable) {
      _undecodable.add(id);
    } else {
      _undecodable.remove(id);
    }
    return true;
  }

  /// Fill in any footage status we do not yet know, off the build.
  ///
  /// `getStatus` probes the file, so this must never be awaited inside `build`.
  /// Statuses arrive over one or more frames and each one that changes triggers a
  /// rebuild; an item already known is not re-probed until [_documentChanged]
  /// drops it or the window comes back to the front.
  void _refreshMissing(List<ItemReference> roots) {
    final here = <String>{};
    void walk(ItemReference item) {
      if (item is ItemReference_Footage) {
        final id = projectItemId(item);
        here.add(id);
        if (!_missing.containsKey(id)) {
          // Claim the slot first, so a rebuild mid-probe does not probe twice.
          _missing[id] = false;
          final epoch = _epoch;
          item.field0.getStatus().then((status) {
            if (!mounted || _stale(id, epoch)) return;
            if (_takeStatus(id, status)) _bookRebuild();
            // A probe can outlive its document: opening a project clears the
            // engine's registry and every reference held from the outgoing one
            // throws. Nothing is missing in a document that is gone, and the
            // panel is about to be rebuilt from the new one.
          }).catchError((_) {});
          if (_models[id] ??= _isModel(item)) {
            // The old names stay until the new answer lands, so the badge
            // doesn't blink on every edit.
            // Reading a model Blender converts takes a while, so it is
            // watched until that is done.
            _watched[id] = item.field0;
            _reading.add(id);
            _blenderPoll ??= Timer.periodic(
                const Duration(milliseconds: 500), (_) => _pollBlender());
            item.field0.getModelMissing().whenComplete(() {
              _reading.remove(id);
              if (mounted) _pollBlender();
            }).then((names) {
              if (!mounted) return;
              final had = _pictures[id];
              if (names.isEmpty ? had == null : listEquals(had, names)) return;
              if (names.isEmpty) {
                _pictures.remove(id);
              } else {
                _pictures[id] = names;
              }
              _bookRebuild();
            }).catchError((_) {});
          }
        }
      }
      if (item is ItemReference_Folder) {
        _childrenOf(item).forEach(walk);
      }
    }

    roots.forEach(walk);
    if (_missing.length > here.length) {
      _missing.removeWhere((id, _) => !here.contains(id));
    }
  }
}

/// One row of the tree as the walk found it, before it is a widget.
///
/// The walk has to visit the whole open tree, because a `Shift`-click's range
/// and `Ctrl+A` both mean "every row the filters leave". Only the rows in the
/// viewport are worth building, so the walk collects these and the list turns
/// the ones it reaches into rows.
class _TreeRow {
  const _TreeRow(this.item, this.depth, this.shownDepth, this.inherited);

  final ItemReference item;
  final int depth;
  final int shownDepth;

  /// The colour the containing folders hand down, which only the walk knows:
  /// everything else about a row can be read off the panel's caches.
  final int inherited;
}

/// Rebuilds one row only when that row's own share of the selection changes.
///
/// The share is two answers, because they are the only two the row draws or
/// acts on: whether it is picked, and whether it is the only one picked. A row
/// that is not picked has the same share whatever else is, so clicking one row
/// redraws the row that lit and the row that went out.
class _PickedRow extends StatefulWidget {
  const _PickedRow({
    super.key,
    required this.picks,
    required this.id,
    required this.builder,
  });

  final ValueNotifier<Set<String>> picks;
  final String id;
  final Widget Function(BuildContext context, bool selected, bool lone) builder;

  @override
  State<_PickedRow> createState() => _PickedRowState();
}

class _PickedRowState extends State<_PickedRow> {
  late Set<String> _picks = widget.picks.value;
  late bool _selected = _picks.contains(widget.id);
  late bool _lone = _selected && _picks.length == 1;

  @override
  void initState() {
    super.initState();
    widget.picks.addListener(_follow);
  }

  @override
  void didUpdateWidget(covariant _PickedRow old) {
    super.didUpdateWidget(old);
    if (old.picks != widget.picks) {
      old.picks.removeListener(_follow);
      widget.picks.addListener(_follow);
    }
    // The panel is rebuilding for some other reason, so this is the free
    // moment to take the share as it stands rather than hold one the notifier
    // has moved past.
    _read();
  }

  @override
  void dispose() {
    widget.picks.removeListener(_follow);
    super.dispose();
  }

  bool _read() {
    final picks = widget.picks.value;
    final selected = picks.contains(widget.id);
    final lone = selected && picks.length == 1;
    // A picked row's drag carries the whole selection, so it follows the set
    // itself; an unpicked row only ever draws its own shading. Without this a
    // third Ctrl-click left the first row dragging two items.
    final same = selected == _selected &&
        lone == _lone &&
        (!selected || picks == _picks);
    _picks = picks;
    _selected = selected;
    _lone = lone;
    return !same;
  }

  void _follow() {
    if (_read()) setState(() {});
  }

  @override
  Widget build(BuildContext context) =>
      widget.builder(context, _selected, _lone);
}
