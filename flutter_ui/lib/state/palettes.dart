import 'dart:typed_data';

import 'package:uuid/uuid.dart';

import '../src/rust/api/palettes.dart';
import '../src/rust/api/project.dart';
import '../src/rust/api/state.dart';
import 'workspace.dart';

class KeptPalette {
  final BridgePalette palette;
  final String? path;

  const KeptPalette.project(this.palette) : path = null;
  KeptPalette.library(BridgeLibraryPalette kept)
      : palette = kept.palette,
        path = kept.path;

  bool get inLibrary => path != null;
  String get key => path ?? palette.id.toString();
  String get name => palette.name;
  List<BridgeSwatch> get colours => palette.colours;
}

BridgePalette freshPalette(String name, List<BridgeSwatch> colours,
        [List<BridgeBoardRow> board = const []]) =>
    BridgePalette(
        id: UuidValue.fromString(const Uuid().v4()),
        name: name,
        colours: colours,
        board: board);

enum SamePalette { replace, keepBoth }

KeptPalette? paletteNamed(String name, List<KeptPalette> among) {
  final wanted = name.trim().toLowerCase();
  return among
      .where((p) => p.name.trim().toLowerCase() == wanted)
      .firstOrNull;
}

String nameBeside(String name, List<KeptPalette> among) {
  final base = name.trim().replaceFirst(RegExp(r' \d+$'), '');
  var number = 2;
  while (paletteNamed('$base $number', among) != null) {
    number++;
  }
  return '$base $number';
}

extension PaletteEdits on BridgePalette {
  BridgePalette named(String name) =>
      BridgePalette(id: id, name: name, colours: colours, board: board);

  BridgePalette laidOut(List<BridgeBoardRow> board) =>
      BridgePalette(id: id, name: name, colours: colours, board: board);

  BridgePalette holding(List<BridgeSwatch> colours) {
    final added = colours.length - this.colours.length;
    final last = board.lastOrNull;
    return BridgePalette(
        id: id,
        name: name,
        colours: colours,
        board: added == 0 || last == null || last.widths.isEmpty
            ? board
            : added < 0
                ? const []
                : [
                    ...board.take(board.length - 1),
                    BridgeBoardRow(
                        height: last.height,
                        widths: Float64List.fromList([
                          ...last.widths,
                          for (var i = 0; i < added; i++)
                            last.widths.reduce((a, b) => a + b) /
                                last.widths.length
                        ]))
                  ]);
  }

  BridgePalette without(int index) {
    var at = 0;
    return BridgePalette(
        id: id,
        name: name,
        colours: [...colours]..removeAt(index),
        board: [
          for (final row in board)
            if ([
              for (final width in row.widths)
                if (at++ != index) width
            ]
                case final widths when widths.isNotEmpty)
              BridgeBoardRow(
                  height: row.height, widths: Float64List.fromList(widths))
        ]);
  }

  BridgePalette replacedBy(List<BridgeSwatch> colours,
          [List<BridgeBoardRow> board = const []]) =>
      BridgePalette(
          id: id,
          name: name,
          colours: [
            for (var i = 0; i < colours.length; i++)
              colours[i].tagged(this.colours.elementAtOrNull(i)?.id)
          ],
          board: board);
}

extension SwatchEdits on BridgeSwatch {
  BridgeSwatch named(String name) =>
      BridgeSwatch(r: r, g: g, b: b, a: a, name: name, id: id);

  BridgeSwatch tagged(UuidValue? id) =>
      BridgeSwatch(r: r, g: g, b: b, a: a, name: name, id: id);
}

List<KeptPalette> palettesIn(ProjectReference? project) {
  if (project == null) return const [];
  try {
    return [
      for (final palette in project.projectPalettes())
        KeptPalette.project(palette)
    ];
  } catch (_) {
    return const [];
  }
}

Future<List<KeptPalette>> palettesInLibrary() async {
  try {
    return [
      for (final kept in await listLibraryPalettes()) KeptPalette.library(kept)
    ];
  } catch (_) {
    return const [];
  }
}

class PaletteChoice {
  final List<KeptPalette> project;
  final Future<List<KeptPalette>> library;
  final String? chosen;
  final void Function(String key) choose;

  const PaletteChoice(
      {required this.project,
      required this.library,
      required this.choose,
      this.chosen});

  static PaletteChoice? open(Workspace? workspace) {
    try {
      return PaletteChoice(
          project: palettesIn(LumitBridgeState.getCurrentProject()),
          library: palettesInLibrary(),
          chosen: workspace?.pickerPalette,
          choose: (key) => workspace?.pickerPalette = key);
    } catch (_) {
      return null;
    }
  }
}

extension PaletteSettings on Workspace {
  String? get pickerPalette => presetBrowser['palette'] as String?;
  set pickerPalette(String? key) {
    presetBrowser['palette'] = key;
    save();
  }

  bool get paletteLibrary => presetBrowser['paletteLibrary'] == true;
  set paletteLibrary(bool on) {
    presetBrowser['paletteLibrary'] = on;
    save();
  }

  bool get paletteUse => presetBrowser['paletteUse'] == true;
  set paletteUse(bool on) {
    presetBrowser['paletteUse'] = on;
    save();
  }

  Set<String> get hiddenPalettes =>
      {...?(presetBrowser['hiddenPalettes'] as List?)?.whereType<String>()};
  set hiddenPalettes(Set<String> keys) {
    presetBrowser['hiddenPalettes'] = keys.toList();
    save();
  }

  int get frameColours =>
      ((presetBrowser['frameColours'] as num?)?.toInt() ?? 5).clamp(2, 16);
  set frameColours(int count) {
    presetBrowser['frameColours'] = count;
    save();
  }
}
