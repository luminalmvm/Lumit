import 'dart:async';
import 'dart:math' as math;

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../main.dart' show LumitState, LumitUiState;
import '../shell/same_palette_dialog.dart';
import '../shell/settings_account.dart' show askBefore;
import '../shell/theme_name_dialog.dart';
import '../src/rust/api/palettes.dart';
import '../src/rust/api/project.dart';
import '../state/file_dialogs.dart' show droppedPaths;
import '../state/palettes.dart';
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/file_drop.dart';
import '../widgets/twirl_sweep.dart';
import 'fx_section.dart' show FxRenameField;
import 'grade_actions.dart' show shortClock;
import 'grade_controls.dart';
import 'palette_board.dart';
import 'palette_use.dart';
import 'timeline_extras_frb.dart' show Segment, SegmentOption;

const Size _chip = Size(28, 22);
const double _leastBoard = 120, _boardName = 18;

class PalettesPanelFrb extends StatefulWidget {
  const PalettesPanelFrb({super.key});

  @override
  State<PalettesPanelFrb> createState() => _PalettesPanelFrbState();
}

class _PalettesPanelFrbState extends State<PalettesPanelFrb> {
  late final LumitState _app = Provider.of<LumitState>(context, listen: false);
  late final LumitUiState _ui =
      Provider.of<LumitUiState>(context, listen: false);

  List<KeptPalette> _project = const [], _library = const [];
  late bool _inLibrary = _ui.workspace.paletteLibrary;
  late bool _using = _ui.workspace.paletteUse;
  late final Set<String> _hidden = _ui.workspace.hiddenPalettes;
  bool _taking = false, _dropping = false;
  int _reading = 0, _waiting = 0;
  Future<void> _saving = Future.value();
  final Map<String, String> _renamed = {};
  (String, int, PickedColour)? _live;
  (String, int)? _opening;
  String? _naming;
  BridgeColourLink? _link;
  bool _asking = false;
  int? _used;
  final GlobalKey<ColourPickerTapState> _opened = GlobalKey();

  @override
  void initState() {
    super.initState();
    _project = palettesIn(_app.project);
    _app.addListener(_readProject);
    _ui.presetsChanged.addListener(_readLibrary);
    for (final source in _chosen) {
      source.addListener(_askLink);
    }
    _readLibrary();
    _askLink();
  }

  late final List<Listenable> _chosen = [
    _ui.model,
    _ui.selectedLayers,
    _ui.selectedProperties,
    _ui.timelineClipIds,
  ];

  void _askLink() {
    if (_asking || !_using) return;
    _asking = true;
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        _asking = false;
        if (!mounted) return;
        final now =
            _using && _project.isNotEmpty ? selectedColourLink(_ui) : null;
        if (now != _link) setState(() => _link = now);
      })
      ..ensureVisualUpdate();
  }

  @override
  void dispose() {
    _app.removeListener(_readProject);
    _ui.presetsChanged.removeListener(_readLibrary);
    for (final source in _chosen) {
      source.removeListener(_askLink);
    }
    super.dispose();
  }

  List<KeptPalette> get _shown => _inLibrary ? _library : _project;

  void _readProject() {
    final now = palettesIn(_app.project);
    if (now.isEmpty && _project.isEmpty) return;
    setState(() => _project = now);
  }

  Future<void> _readLibrary() async {
    final id = ++_reading;
    final now = await palettesInLibrary();
    if (mounted && id == _reading && _waiting == 0) {
      setState(() => _library = now);
    }
  }

  bool _writeProject(List<BridgePalette> palettes) {
    final project = _app.project;
    if (project == null) return false;
    try {
      project.setProjectPalettes(palettes: palettes);
    } catch (error) {
      _app.postNotice(l10n.paletteNotSaved, error: true, cause: error);
      return false;
    }
    _app.notifyDocumentChanged();
    _ui.model.refresh();
    return true;
  }

  Future<KeptPalette?> _writeLibrary(BridgePalette palette, {String? path}) {
    final done = Completer<KeptPalette?>();
    _waiting++;
    _saving = _saving.then((_) async {
      try {
        final kept = KeptPalette.library(await saveLibraryPalette(
            path: _renamed[path] ?? path, palette: palette));
        if (path != null) _follow(path, kept);
        done.complete(kept);
      } catch (error) {
        _app.postNotice(l10n.paletteNotSaved, error: true, cause: error);
        done.complete(null);
      }
      if (--_waiting == 0) {
        _renamed.clear();
        _ui.presetsChanged.value++;
      }
    });
    return done.future;
  }

  void _follow(String path, KeptPalette kept) {
    final now = kept.key;
    final was = _renamed[path] ?? path;
    if (now == was) return;
    _renamed.updateAll((_, to) => to == was ? now : to);
    _renamed[was] = now;
    if (_hidden.remove(was)) _ui.workspace.hiddenPalettes = _hidden..add(now);
    if (_ui.workspace.pickerPalette == was) _ui.workspace.pickerPalette = now;
    if (!mounted) return;
    setState(() => _library = [
          for (final p in _library)
            if (p.path == was)
              KeptPalette.library(
                  BridgeLibraryPalette(path: now, palette: p.palette))
            else
              p
        ]);
  }

  Future<bool> _addNamed(String name, List<BridgeSwatch> colours,
      {required bool library, List<BridgeBoardRow> board = const []}) async {
    final among = library ? await palettesInLibrary() : _project;
    if (!mounted) return false;
    final same = paletteNamed(name, among);
    if (same == null) {
      return await _add(freshPalette(name, colours, board),
              library: library) !=
          null;
    }
    final project = _app.project;
    final answer = await askSamePalette(context, name);
    if (!mounted || answer == null) return false;
    if (!library && _app.project != project) return false;
    if (answer == SamePalette.keepBoth) {
      final beside = freshPalette(nameBeside(name, among), colours, board);
      return await _add(beside, library: library) != null;
    }
    final now = same.palette.replacedBy(colours, board);
    if (same.path case final path?) {
      return await _writeLibrary(now, path: path) != null;
    }
    return _writeProject(
        [for (final p in _project) p.key == same.key ? now : p.palette]);
  }

  Future<KeptPalette?> _add(BridgePalette palette,
      {required bool library}) async {
    if (library) return _writeLibrary(palette);
    final kept = _writeProject([for (final p in _project) p.palette, palette]);
    return kept ? KeptPalette.project(palette) : null;
  }

  void _change(KeptPalette was, BridgePalette now) {
    if (was.path case final path?) {
      setState(() => _library = [
            for (final p in _library)
              if (p.path == path)
                KeptPalette.library(
                    BridgeLibraryPalette(path: path, palette: now))
              else
                p
          ]);
      _writeLibrary(now, path: path);
    } else {
      _writeProject([
        for (final p in _project) p.key == was.key ? now : p.palette
      ]);
    }
  }

  Future<bool> _remove(KeptPalette palette) async {
    if (palette.path case final path?) {
      try {
        await deleteLibraryPalette(path: path);
      } catch (error) {
        _app.postNotice(l10n.libraryNotDeleted(palette.name), error: true, cause: error);
        return false;
      }
      _ui.presetsChanged.value++;
      return true;
    }
    return _writeProject([
      for (final p in _project)
        if (p.key != palette.key) p.palette
    ]);
  }

  String get _freshName {
    final taken = {for (final p in _shown) p.name};
    var number = 1;
    while (taken.contains(l10n.paletteNumber(number))) {
      number++;
    }
    return l10n.paletteNumber(number);
  }

  Future<void> _take(
      Future<List<BridgeSwatch>> Function() read, String name) async {
    final project = _app.project;
    final library = _inLibrary;
    setState(() => _taking = true);
    List<BridgeSwatch>? colours;
    try {
      colours = await read();
    } catch (error) {
      _app.postNotice(l10n.paletteReadFailed, error: true, cause: error);
    }
    if (!mounted) return;
    setState(() => _taking = false);
    if (colours == null || !library && _app.project != project) return;
    if (colours.isEmpty) {
      _app.postNotice(l10n.paletteNoColours);
      return;
    }
    if (library) {
      await _addNamed(name, colours, library: true);
    } else {
      await _add(freshPalette(name, colours), library: false);
    }
  }

  void _fromFrame() {
    final comp = _ui.selectedComp;
    if (comp == null) return;
    final frame = _ui.playheadFrame.value;
    final (num, den) = _ui.model.fpsExact;
    final clock =
        shortClock(timecodeOfRate(frame + _ui.model.startFrame, num, den));
    _take(
        () => comp.coloursOfFrame(
            frame: frame,
            count: _ui.workspace.frameColours,
            colourView: _ui.colourView),
        '${comp.getSettings().name} $clock');
  }

  Future<void> _fromPictures(DropDoneDetails drop) async {
    setState(() => _dropping = false);
    if (_taking || !_inLibrary && _app.project == null) return;
    if (!dropLandsOn(context, drop.globalPosition)) return;
    for (final path in await droppedPaths(drop.files)) {
      if (!mounted) return;
      final file = path.split(RegExp(r'[/\\]')).last;
      final dot = file.lastIndexOf('.');
      await _take(
          () => coloursOfPicture(path: path, count: _ui.workspace.frameColours),
          dot > 0 ? file.substring(0, dot) : file);
    }
  }

  void _fromComposition() {
    final comp = _ui.selectedComp;
    if (comp == null) return;
    _take(() => comp.coloursInUse(frame: _ui.playheadFrame.value),
        comp.getSettings().name);
  }

  Future<void> _rename(KeptPalette palette) async {
    final name = await askThemeName(context,
        title: l10n.rename,
        suggested: palette.name,
        confirm: l10n.rename,
        label: l10n.name);
    if (!mounted || name == null || name.trim().isEmpty) return;
    _change(palette, palette.palette.named(name.trim()));
  }

  void _named(KeptPalette palette, String name) {
    setState(() => _naming = null);
    if (name.trim().isEmpty || name.trim() == palette.name) return;
    _change(palette, palette.palette.named(name.trim()));
  }

  Future<void> _delete(KeptPalette palette) async {
    if (palette.inLibrary &&
        !await askBefore(
            context, l10n.paletteDeleteQuestion(palette.name), l10n.delete)) {
      return;
    }
    if (mounted) await _remove(palette);
  }

  Future<void> _send(KeptPalette palette, {required bool move}) async {
    final kept = await _addNamed(palette.name, palette.colours,
        library: !palette.inLibrary, board: palette.palette.board);
    if (kept && move && mounted) await _remove(palette);
  }

  BridgeSwatch _swatch(PickedColour colour, [String name = '']) => BridgeSwatch(
      r: colour.r, g: colour.g, b: colour.b, a: 1, name: name);

  void _use(PickedColour colour) {
    final before = _app.project?.revision();
    final gave = giveColour(_ui, colour);
    final now = _app.project?.revision();
    _used = now == before ? null : now;
    if (!gave && colourTargets(_ui).isEmpty) {
      _app.postNotice(l10n.paletteNoProperty);
    }
    _changed(gave);
  }

  void _linkUsed(KeptPalette palette, int index) {
    final project = _app.project;
    final folds =
        project != null && project.revision() == _used && !_app.historyHeld;
    _used = null;
    if (folds) {
      project.undo();
      _ui.model.refresh();
    }
    if (!_linkTo(palette, index) && folds) {
      project.redo();
      _changed(true);
    }
  }

  void _hide(KeptPalette palette) {
    setState(() {
      if (!_hidden.remove(palette.key)) _hidden.add(palette.key);
    });
    _ui.workspace.hiddenPalettes = _hidden;
  }

  (BridgePalette, int)? _tied(KeptPalette palette, int index) {
    if (_app.project == null) return null;
    bool same(BridgePalette p) =>
        p.name == palette.name &&
        p.colours.length == palette.colours.length &&
        [
          for (var i = 0; i < p.colours.length; i++)
            p.colours[i].r == palette.colours[i].r &&
                p.colours[i].g == palette.colours[i].g &&
                p.colours[i].b == palette.colours[i].b
        ].every((same) => same);
    var held = palette.inLibrary
        ? _project.map((p) => p.palette).where(same).firstOrNull
        : palette.palette;
    if (held == null || held.colours.any((c) => c.id == null)) {
      final made = held ??
          freshPalette(palette.name, palette.colours, palette.palette.board);
      final written = _writeProject([
        for (final p in _project) p.palette,
        if (held == null) made,
      ]);
      if (!written) return null;
      _project = palettesIn(_app.project);
      _ui.model.refresh();
      held = _project
          .map((p) => p.palette)
          .where((p) => p.id == made.id)
          .firstOrNull;
    }
    return held == null || index >= held.colours.length ? null : (held, index);
  }

  void _changed(bool wrote) {
    if (!wrote) return;
    _app.notifyDocumentChanged();
    _ui.model.refresh();
    _askLink();
  }

  bool _linkTo(KeptPalette palette, int index) {
    final targets = colourTargets(_ui);
    if (targets.spots.isEmpty) {
      _app.postNotice(
          targets.isEmpty ? l10n.paletteNoProperty : l10n.paletteNotLinked);
      return false;
    }
    final project = _app.project;
    var linked = false;
    project?.beginUndoGroup();
    try {
      if (_tied(palette, index) case (final held, final at)?) {
        final colour = held.colours[at].id!;
        linked = linkColour(_ui, held.id, colour) ||
            selectedColourLink(_ui) ==
                BridgeColourLink(palette: held.id, colour: colour);
        if (!linked) _app.postNotice(l10n.paletteNotLinked);
      }
    } finally {
      linked ? project?.endUndoGroup() : project?.abandonUndoGroup();
    }
    _changed(true);
    return linked;
  }

  void _point(KeptPalette palette) {
    if (_tied(palette, 0) case (final held, _)?) {
      final turned = _app.project?.pointLinksAt(palette: held.id) ?? false;
      if (!turned) _app.postNotice(l10n.paletteNoLinks);
      _changed(turned);
    }
  }

  void _setColour(KeptPalette palette, int index, PickedColour colour) {
    _live = null;
    final colours = [...palette.colours];
    final was = colours[index];
    colours[index] = _swatch(colour, was.name).tagged(was.id);
    _change(palette, palette.palette.holding(colours));
  }

  void _addColour(KeptPalette palette) {
    final last = palette.colours.lastOrNull;
    setState(() => _opening = (palette.key, palette.colours.length));
    _change(
        palette,
        palette.palette.holding([
          ...palette.colours,
          _swatch(last == null
              ? const PickedColour(1, 1, 1)
              : PickedColour(last.r, last.g, last.b))
        ]));
    WidgetsBinding.instance
        .addPostFrameCallback((_) => _opened.currentState?.open());
  }

  Future<void> _nameColour(KeptPalette palette, int index) async {
    final name = await askThemeName(context,
        title: l10n.rename,
        suggested: palette.colours[index].name,
        confirm: l10n.rename,
        label: l10n.name);
    if (!mounted || name == null) return;
    final colours = [...palette.colours];
    colours[index] = colours[index].named(name.trim());
    _change(palette, palette.palette.holding(colours));
  }

  void _drop(BoardDrag drag, KeptPalette onto, int at) {
    final colour = drag.from.colours[drag.index];
    final colours = [...onto.colours];
    if (drag.from.key == onto.key) {
      colours.removeAt(drag.index);
      colours.insert(at.clamp(0, colours.length), colour);
    } else {
      colours.insert(at, colour.tagged(null));
    }
    _change(onto, onto.palette.holding(colours));
  }

  void _place(BoardDrag drag, KeptPalette onto, int at, BoardSide side,
      Size size) {
    final within = drag.from.key == onto.key;
    final now = within
        ? onto.palette
        : onto.palette.holding(
            [...onto.colours, drag.from.colours[drag.index].tagged(null)]);
    if (now.colours.length > 64) return;
    final (order, board) = boardMoved(now.colours.length, now.board, size,
        within ? drag.index : now.colours.length - 1, at, side);
    _change(
        onto,
        now
            .holding([for (final i in order) now.colours[i]])
            .laidOut(board));
  }

  List<Widget> _menu(KeptPalette palette, VoidCallback close) {
    Widget row(String id, String label, VoidCallback? run) =>
        commandRow(label, run, close, id: 'palette-menu-$id');
    final there = palette.inLibrary && _app.project == null;
    return [
      row('rename', l10n.renameEllipsis, () => _rename(palette)),
      row(
          'duplicate',
          l10n.menuDuplicate,
          () => _add(freshPalette(
                  _freshName, palette.colours, palette.palette.board),
              library: palette.inLibrary)),
      const MenuDivider(),
      row(
          'copy',
          palette.inLibrary
              ? l10n.paletteCopyToProject
              : l10n.paletteCopyToLibrary,
          there ? null : () => _send(palette, move: false)),
      row(
          'move',
          palette.inLibrary
              ? l10n.paletteMoveToProject
              : l10n.paletteMoveToLibrary,
          there ? null : () => _send(palette, move: true)),
      if (_app.project != null && palette.colours.isNotEmpty) ...[
        const MenuDivider(),
        row('point', l10n.palettePointLinks, () => _point(palette)),
      ],
      const MenuDivider(),
      row('delete', l10n.delete, () => _delete(palette)),
    ];
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DropTarget(
      onDragEntered: (_) => setState(() => _dropping = true),
      onDragExited: (_) => setState(() => _dropping = false),
      onDragDone: _fromPictures,
      child: Container(
      color: t.m.panel,
      foregroundDecoration: BoxDecoration(
        border: _dropping ? Border.all(color: t.m.drop, width: 1.5) : null,
        color: _dropping ? t.m.drop.withValues(alpha: 0.1) : null,
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(6, 5, 6, 5),
            child: LayoutBuilder(
              builder: (context, box) => EdgeFade(
                child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minWidth: box.maxWidth),
                    child: _bar(t),
                  ),
                ),
              ),
            ),
          ),
          SizedBox(height: 1, child: ColoredBox(color: t.hairline)),
          Expanded(child: _using ? _boards(t) : _list(t)),
        ],
      ),
      ),
    );
  }

  Widget _bar(LumitTheme t) {
    Widget home(bool library, String label) => SegmentOption(
          key: ValueKey(library ? 'palettes-library' : 'palettes-project'),
          active: _inLibrary == library,
          horizontalPadding: 8,
          onTap: () {
            _ui.workspace.paletteLibrary = library;
            setState(() => _inLibrary = library);
          },
          child: Text(label,
              style: t.small.copyWith(
                  color: _inLibrary == library
                      ? t.textPrimary
                      : t.textSecondary)),
        );
    return ListenableBuilder(
      listenable: _ui.model,
      builder: (context, _) {
        final held = _inLibrary || _app.project != null;
        final takes = held && !_taking && _ui.selectedComp != null;
        return Row(
            mainAxisSize: MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
          Segment(tall: 22, children: [
            home(false, l10n.panelProject),
            home(true, l10n.assetsLibrary),
          ]),
          const SizedBox(width: 8),
          Row(mainAxisSize: MainAxisSize.min, children: [
          if (!_using) ...[
          LumitTooltip(
            message: l10n.paletteCount,
            child: SizedBox(
              width: 34,
              child: DragValueField(
                key: const ValueKey('palettes-count'),
                value: _ui.workspace.frameColours,
                min: 2,
                max: 16,
                speed: 0.1,
                onChanged: (v) =>
                    setState(() => _ui.workspace.frameColours = v.toInt()),
                stageLive: false,
              ),
            ),
          ),
          const SizedBox(width: 2),
          GradeIconButton(
            key: const ValueKey('palettes-frame'),
            glyph: LumitIcons.snapshot,
            tip: l10n.paletteFromFrame,
            onPressed: takes ? _fromFrame : null,
          ),
          GradeIconButton(
            key: const ValueKey('palettes-composition'),
            glyph: LumitIcons.composition,
            tip: l10n.paletteFromComposition,
            onPressed: takes ? _fromComposition : null,
          ),
          GradeIconButton(
            key: const ValueKey('palettes-new'),
            glyph: LumitIcons.addEffect,
            tip: l10n.paletteNew,
            onPressed: held
                ? () => _add(freshPalette(_freshName, const []),
                    library: _inLibrary)
                : null,
          ),
          ],
          GradeIconButton(
            key: const ValueKey('palettes-use'),
            glyph: _using ? LumitIcons.eyedropperOn : LumitIcons.eyedropper,
            tip: l10n.paletteUse,
            active: _using,
            onPressed: () {
              _ui.workspace.paletteUse = !_using;
              setState(() {
                _using = !_using;
                _naming = null;
              });
              _askLink();
            },
          ),
          ]),
        ]);
      },
    );
  }

  Widget _boards(LumitTheme t) {
    final shown = [
      for (final p in _shown)
        if (!_hidden.contains(p.key) && p.colours.isNotEmpty) p
    ];
    if (shown.isEmpty) return const SizedBox.expand();
    return LayoutBuilder(
      builder: (context, box) {
        final gaps = 4.0 * (shown.length - 1);
        final each =
            math.max(_leastBoard + _boardName, (box.maxHeight - gaps) / shown.length);
        return ListView.builder(
          key: ValueKey(_inLibrary),
          primary: false,
          padding: EdgeInsets.zero,
          itemCount: shown.length,
          itemBuilder: (context, i) {
            final palette = shown[i];
            return Container(
              height: each + (i < shown.length - 1 ? 4 : 0),
              padding: EdgeInsets.only(bottom: i < shown.length - 1 ? 4 : 0),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
              Container(
                height: _boardName,
                padding: const EdgeInsets.symmetric(horizontal: 8),
                alignment: AlignmentDirectional.centerStart,
                child: Text(palette.palette.name,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(color: t.textMuted)),
              ),
              Expanded(child: PaletteBoard(
                key: ValueKey('palette-board-${palette.key}'),
                palette: palette,
                linked: _link?.palette == palette.palette.id
                    ? palette.colours.indexWhere((c) => c.id == _link!.colour)
                    : null,
                onUse: (at) {
                  final c = palette.colours[at];
                  _use(PickedColour(c.r, c.g, c.b));
                },
                onLink: (at) => _linkUsed(palette, at),
                onMenu: (at, where) => _colourMenu(palette, at, where),
                onDrop: (drag, onto, side, size) =>
                    _place(drag, palette, onto, side, size),
                onLayout: (board) =>
                    _change(palette, palette.palette.laidOut(board)),
              )),
              ]),
            );
          },
        );
      },
    );
  }

  void _colourMenu(KeptPalette palette, int index, Offset at) {
    final kept = palette.colours[index];
    showColourWellMenu(
      context,
      at,
      current: PickedColour(kept.r, kept.g, kept.b),
      onPicked: (colour) => _setColour(palette, index, colour),
      more: [
        if (_using) ...[
          if (_link?.palette == palette.palette.id &&
              _link?.colour == kept.id)
            ('unlink', l10n.tipUnlinkPair, () => _changed(unlinkColours(_ui)))
          else
            ('link', l10n.tipLinkPair, () => _linkTo(palette, index)),
          if (_app.project != null)
            ('point', l10n.palettePointLinks, () => _point(palette)),
        ],
        ('name', l10n.renameEllipsis, () => _nameColour(palette, index)),
        (
          'remove',
          l10n.paletteRemoveColour,
          () => _change(palette, palette.palette.without(index))
        ),
      ],
    );
  }

  Widget _list(LumitTheme t) {
    final shown = _shown;
    return EdgeFade(
      axis: Axis.vertical,
      child: ListView.builder(
        key: ValueKey(_inLibrary),
        primary: false,
        padding: const EdgeInsets.fromLTRB(8, 4, 8, 8),
        itemCount: shown.length,
        itemBuilder: (context, i) => _palette(t, shown[i]),
      ),
    );
  }

  Widget _palette(LumitTheme t, KeptPalette palette) => GradeMenu(
        key: ValueKey('palette-${palette.key}'),
        rows: (close) => _menu(palette, close),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 5),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(children: [
                Expanded(
                  child: _naming == palette.key
                      ? FxRenameField(
                          initial: palette.name,
                          width: double.infinity,
                          onDone: (name) => _named(palette, name),
                          onCancel: () => setState(() => _naming = null))
                      : GestureDetector(
                          behavior: HitTestBehavior.opaque,
                          onDoubleTap: () =>
                              setState(() => _naming = palette.key),
                          child: Text(palette.name,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: t.body.copyWith(color: t.textPrimary)),
                        ),
                ),
                TwirlSweep(
                  open: !_hidden.contains(palette.key),
                  onToggle: () => _hide(palette),
                  child: GradeIconButton(
                    key: ValueKey('palette-shown-${palette.key}'),
                    glyph: _hidden.contains(palette.key)
                        ? LumitIcons.hidden
                        : LumitIcons.visible,
                    tip: l10n.paletteShown,
                    onPressed: () => _hide(palette),
                  ),
                ),
                Builder(
                  builder: (anchor) => GradeIconButton(
                    key: ValueKey('palette-more-${palette.key}'),
                    glyph: LumitIcons.more,
                    tip: l10n.textMore,
                    onPressed: () {
                      final box = anchor.findRenderObject()! as RenderBox;
                      GradeMenu.show(
                          context,
                          box.localToGlobal(Offset(0, box.size.height)),
                          (close) => _menu(palette, close));
                    },
                  ),
                ),
              ]),
              const SizedBox(height: 4),
              Wrap(spacing: 4, runSpacing: 4, children: [
                for (var i = 0; i < palette.colours.length; i++)
                  _colour(t, palette, i),
                if (palette.colours.length < 64) _plus(t, palette),
              ]),
            ],
          ),
        ),
      );

  Widget _target(KeptPalette palette, int at, Widget child) =>
      DragTarget<BoardDrag>(
        onWillAcceptWithDetails: (d) =>
            d.data.from.key == palette.key
                ? d.data.index != at
                : palette.colours.length < 64,
        onAcceptWithDetails: (d) => _drop(d.data, palette, at),
        builder: (context, over, _) =>
            DropZone(lit: over.isNotEmpty, child: child),
      );

  Widget _colour(LumitTheme t, KeptPalette palette, int index) {
    final kept = palette.colours[index];
    final now = switch (_live) {
      (final key, final at, final colour)
          when key == palette.key && at == index =>
        colour,
      _ => PickedColour(kept.r, kept.g, kept.b),
    };
    final hex = '#${formatHex(now.clipped)}';
    return _target(
      palette,
      index,
      LiftDraggable<BoardDrag>(
        data: BoardDrag(palette, index),
        feedback: Container(
          width: _chip.width,
          height: _chip.height,
          decoration: BoxDecoration(
            color: now.clipped,
            borderRadius: BorderRadius.circular(t.tokens.rSm),
          ),
        ),
        child: LumitTooltip(
          message: kept.name.isEmpty ? hex : '${kept.name} $hex',
          child: GestureDetector(
            onSecondaryTapDown: (d) =>
                _colourMenu(palette, index, d.globalPosition),
            child: ColourSwatchButton(
              key: ValueKey('palette-colour-${palette.key}-$index'),
              picker: _opening == (palette.key, index) ? _opened : null,
              colour: now.clipped,
              initial: now,
              rowMenu: true,
              size: _chip,
              onPreview: (colour) =>
                  setState(() => _live = (palette.key, index, colour)),
              onPicked: (colour) => _setColour(palette, index, colour),
            ),
          ),
        ),
      ),
    );
  }

  Widget _plus(LumitTheme t, KeptPalette palette) => _target(
        palette,
        palette.colours.length,
        LumitTooltip(
          message: l10n.paletteAddColour,
          child: GestureDetector(
            key: ValueKey('palette-add-${palette.key}'),
            behavior: HitTestBehavior.opaque,
            onTap: () => _addColour(palette),
            child: HoverMark(
              swells: true,
              builder: (context, lit) => Container(
                width: _chip.width,
                height: _chip.height,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: t.surface0,
                  borderRadius: BorderRadius.circular(t.tokens.rSm),
                  border: Border.all(color: swatchEdge(t, lit)),
                ),
                child: Text('+',
                    style: t.small.copyWith(
                        color: Color.lerp(t.textMuted, t.textPrimary, lit))),
              ),
            ),
          ),
        ),
      );
}
