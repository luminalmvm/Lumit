import 'dart:async';
import 'dart:math';

import 'package:desktop_drop/desktop_drop.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../main.dart';
import '../shell/lottie_import_frb.dart';
import '../shell/run_script_frb.dart' show isScriptFile;
import '../src/rust/api.dart' show BridgeError;
import '../src/rust/api/composition.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/place.dart';
import '../src/rust/api/project_item.dart';
import '../state/drag_payloads.dart';
import '../state/file_dialogs.dart'
    show droppedPaths, footageExtensions, itemsIn;
import '../state/media_library.dart';
import '../widgets/file_drop.dart';
import 'project_panel_frb.dart' show importDroppedPaths;

class TimelineFiles extends FootageDragData {
  TimelineFiles(this.paths, {this.library})
      : super(const [], library?.label ?? _label(paths),
            sourceDrag: library?.sourceDrag);

  final List<String> paths;
  final LibraryDragData? library;
  BridgeTimelineMedia? media;
  late final ready = _prepare();

  static String _label(List<String> paths) => paths.isEmpty
      ? ''
      : paths.length > 1
          ? l10n.projectItemCount(paths.length)
          : paths.first.split(RegExp(r'[/\\]')).last;

  Future<void> _prepare() async {
    if (paths.isEmpty ||
        !paths.every((path) {
          final ext = path.split('.').last.toLowerCase();
          return footageExtensions.contains(ext) && ext != 'psd' && ext != 'ai';
        })) {
      return;
    }
    try {
      media = await prepareTimelineMedia(paths: paths, sources: [
        for (final path in paths)
          sourceDrag ??
              BridgeSourceDrag(
                streams: BridgeSourceStreams.all,
                trim: (library == null
                        ? null
                        : MediaLibrary.current.marks[path]) ??
                    const BridgeFootageTrim(),
              )
      ]);
    } on BridgeError {
      return;
    }
  }

  Future<void> place(
      BuildContext context,
      CompositionReference comp,
      bool Function(List<FootageReference> files) place,
      FutureOr<void> Function(List<ItemReference> items) other) async {
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    final project = app.project;
    if (project == null || paths.isEmpty) return;
    final revision = comp.documentRevision();
    await ready;
    if (!context.mounted || app.project != project || ui.selectedComp != comp) {
      return;
    }
    if (revision != comp.documentRevision()) return;
    final prepared = media;
    if (prepared == null) {
      await asOneImport(app, () async {
        Object? idOf(ItemReference item) => switch (item) {
              ItemReference_Footage(:final field0) => field0.internalid,
              ItemReference_Composition(:final field0) => field0.internalid,
              _ => null,
            };
        final known = itemsIn(project.getItems()).map(idOf).toSet();
        final rest = await importLottieFrb(
            context, app, paths.where((p) => !isScriptFile(p)).toList(),
            front: false);
        if (rest.isNotEmpty && app.project == project) {
          await importDroppedPaths(app, rest);
        }
        if (!context.mounted ||
            app.project != project ||
            ui.selectedComp != comp) {
          return false;
        }
        final parts = {
          for (final item in itemsIn(project.getItems()))
            if (item is ItemReference_Composition &&
                !known.contains(idOf(item)))
              '${item.name()} layers',
        };
        final fresh = [
          for (final item in itemsIn(project.getItems(), except: parts))
            if (idOf(item) case final id?
                when !known.contains(id) && !item.isUsed())
              item,
        ];
        if (fresh.isNotEmpty) await other(fresh);
        return fresh.isNotEmpty;
      });
      return;
    }
    final release = app.holdHistory();
    var placed = false;
    try {
      final files = project.beginTimelineDrop(pending: prepared.pending);
      try {
        placed = place(files);
      } finally {
        if (placed) {
          project.endUndoGroup();
        } else {
          project.abandonUndoGroup();
          ui.model.refresh();
        }
        app.notifyDocumentChanged();
      }
    } on BridgeError {
      app.postNotice(l10n.assetsProblem, error: true);
    } finally {
      release();
    }
    final ids = library?.ids;
    if (placed && ids != null && ids.isNotEmpty) {
      unawaited(MediaLibrary.current.used(ids).catchError((Object _) {}));
    }
  }
}

List<BridgeSourceDrag>? timelineSources(Object? data) {
  if (data is TimelineFiles) return data.media?.sources;
  final source = sourceDragOf(data);
  return source == null ? null : [source];
}

int footageDragFrames(LumitUiState ui, FootageDragData drag, {int? fill}) {
  final fps = ui.model.fps;
  final still = (5 * fps).round();
  final stacked = HardwareKeyboard.instance.isShiftPressed;
  final media = drag is TimelineFiles ? drag.media : null;
  final count = media?.seconds.length ?? drag.footage.length;
  final fallback = (count == 1 || stacked) ? fill ?? still : still;
  var length = 0;
  for (var i = 0; i < count; i++) {
    final frames = media == null
        ? ui.footageFramesHere(drag.footage[i], sourceDrag: drag.sourceDrag) ??
            fallback
        : media.seconds[i] > 0
            ? max(1, (media.seconds[i] * fps).round())
            : fallback;
    length = stacked ? max(length, frames) : length + frames;
  }
  return length;
}

class TimelineDropTarget extends StatefulWidget {
  const TimelineDropTarget(
      {super.key,
      required this.onWillAcceptWithDetails,
      required this.onMove,
      required this.onAcceptWithDetails,
      required this.onLeave,
      required this.builder,
      this.files = true});

  final bool files;
  final bool Function(DragTargetDetails<Object>) onWillAcceptWithDetails;
  final ValueChanged<DragTargetDetails<Object>> onMove;
  final ValueChanged<DragTargetDetails<Object>> onAcceptWithDetails;
  final ValueChanged<Object?> onLeave;
  final DragTargetBuilder<Object> builder;

  @override
  State<TimelineDropTarget> createState() => _TimelineDropTargetState();
}

class _TimelineDropTargetState extends State<TimelineDropTarget> {
  TimelineFiles? _files;
  Offset _position = Offset.zero;

  void _move(Object data) {
    widget.onMove(DragTargetDetails(data: data, offset: _position));
  }

  void _start(TimelineFiles drag) {
    _files = drag;
    _move(drag);
    drag.ready.then((_) {
      if (mounted && _files == drag && drag.media != null) _move(drag);
    });
  }

  Future<void> _enter(DropEventDetails details) async {
    _position = details.globalPosition;
    final initial = TimelineFiles(const []);
    setState(() => _files = initial);
    _move(initial);
    if (kIsWeb) return;
    try {
      final channel = defaultTargetPlatform == TargetPlatform.macOS
          ? 'lumit/window'
          : 'desktop_drop';
      final paths =
          await MethodChannel(channel).invokeListMethod<String>('dragPaths');
      if (mounted && _files == initial && paths != null && paths.isNotEmpty) {
        _start(TimelineFiles(paths));
      }
    } on MissingPluginException {
      return;
    } on PlatformException {
      return;
    }
  }

  void _over(DropEventDetails details) {
    final drag = _files;
    _position = details.globalPosition;
    if (!dropLandsOn(context, _position)) {
      if (drag != null) _exit(drag);
    } else if (drag == null) {
      _enter(details);
    } else {
      _move(drag);
    }
  }

  void _exit(TimelineFiles drag) {
    if (!mounted || _files != drag) return;
    setState(() => _files = null);
    widget.onLeave(drag);
  }

  void _accept(Object data, Offset position) {
    setState(() => _files = null);
    widget.onAcceptWithDetails(DragTargetDetails(data: data, offset: position));
  }

  @override
  Widget build(BuildContext context) => DropTarget(
        enable: widget.files,
        onDragEntered: _over,
        onDragUpdated: _over,
        onDragExited: (_) {
          if (_files case final drag?) scheduleMicrotask(() => _exit(drag));
        },
        onDragDone: (d) async {
          if (!dropLandsOn(context, d.globalPosition)) return;
          final drag = _files;
          final paths = kIsWeb
              ? await droppedPaths(d.files)
              : [for (final file in d.files) file.path];
          if (!mounted) return;
          _accept(
              drag != null && listEquals(drag.paths, paths)
                  ? drag
                  : TimelineFiles(paths),
              d.globalPosition);
        },
        child: DragTarget<Object>(
          onWillAcceptWithDetails: widget.onWillAcceptWithDetails,
          onMove: (d) {
            _position = d.offset;
            if (d.data case final LibraryDragData library when widget.files) {
              final current = _files;
              if (current == null || current.library != library) {
                _start(TimelineFiles(library.paths, library: library));
              } else {
                _move(current);
              }
            } else {
              widget.onMove(d);
            }
          },
          onLeave: (data) {
            _files = null;
            widget.onLeave(data);
          },
          onAcceptWithDetails: (d) {
            final data = d.data;
            _accept(
                data is LibraryDragData
                    ? _files ?? TimelineFiles(data.paths, library: data)
                    : data,
                d.offset);
          },
          builder: (context, candidates, rejected) => widget.builder(
              context,
              [
                ...candidates,
                if (_files case final drag? when drag.library == null) drag
              ],
              rejected),
        ),
      );
}
