import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/composition/layer_edit.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:uuid/uuid.dart';

import '../widgets/escape_ladder.dart';
import 'layer_edits.dart';

typedef PathPoint = (double, double, double);

class FilmDraw extends ChangeNotifier {
  FilmDraw._(this._app, this._ui, this._project, this.layer, this.strip);

  final LumitState _app;
  final LumitUiState _ui;
  final ProjectReference _project;
  final LayerReference layer;
  final UuidValue strip;
  final points = <PathPoint>[];

  late final VoidCallback _releaseEscape;
  bool _over = false;

  static void start(
      LumitState app, LumitUiState ui, LayerReference layer, UuidValue strip) {
    ui.filmDraw.value?.finish();
    final project = app.project;
    if (project == null) return;
    app.settleHistory();
    final draw = FilmDraw._(app, ui, project, layer, strip);
    if (!draw._open()) return draw._put();
    draw._releaseEscape =
        EscapeLadder.register(EscapeRung.gesture, draw._escape);
    ui.penKeys.add(draw._takesKey);
    app.undoFirst = draw._undo;
    ui.model.addListener(draw._check);
    ui.selectedLayers.addListener(draw.finish);
    app.historyMoving.addListener(draw.finish);
    ui.filmDraw.value = draw;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!draw._over) FocusManager.instance.primaryFocus?.unfocus();
    });
  }

  bool get canFinish => points.length >= 2;
  bool get canClose => points.length > 2;

  void add(PathPoint point) {
    points.add(point);
    if (canFinish) _lay(points);
    notifyListeners();
  }

  void close() {
    _lay([...points, points.first]);
    finish();
  }

  void back() {
    if (points.isEmpty) return abandon();
    points.removeLast();
    if (canFinish) {
      _lay(points);
    } else {
      _drop();
      if (!_open()) return abandon();
    }
    notifyListeners();
  }

  void finish() {
    if (_over) return;
    if (!canFinish) return abandon();
    _end();
    _project.endUndoGroup();
  }

  void abandon() {
    if (_over) return;
    _end();
    _put();
  }

  bool _open() {
    _project.beginUndoGroup();
    return _lay(const []);
  }

  void _drop() {
    try {
      _project.abandonUndoGroup();
    } catch (_) {
      _project.endUndoGroup();
    }
  }

  void _put() {
    _drop();
    _ui.model.refresh();
  }

  bool _lay(List<PathPoint> through) {
    try {
      layer.layDrawnFilm(strip: strip, points: [
        for (final (x, y, z) in through) ...[x, y, z],
      ]);
    } on BridgeError catch (error) {
      reportPathFailure(_app, error);
      return false;
    }
    _ui.model.refresh();
    return true;
  }

  void _check() {
    final strips = _ui.model
        .byId(layer.internallayerId)
        ?.info
        .effects
        .where((fx) => fx.id == strip);
    if (strips == null || !strips.any(filmFollows)) finish();
  }

  bool _escape() {
    abandon();
    return true;
  }

  bool _undo() {
    back();
    return true;
  }

  bool _takesKey(KeyEvent event) {
    if (event is KeyUpEvent) return false;
    switch (event.logicalKey) {
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.numpadEnter:
        finish();
      case LogicalKeyboardKey.backspace || LogicalKeyboardKey.delete:
        back();
      default:
        return false;
    }
    return true;
  }

  void _end() {
    _over = true;
    _releaseEscape();
    _ui.penKeys.remove(_takesKey);
    _app.undoFirst = null;
    _ui.model.removeListener(_check);
    _ui.selectedLayers.removeListener(finish);
    _app.historyMoving.removeListener(finish);
    _ui.filmDraw.value = null;
  }
}

void reportPathFailure(LumitState app, BridgeError error) =>
    error.editFailure() == BridgeEditFailure.invalid
        ? app.postNotice(l10n.filmPathNoRoom)
        : reportEditFailure(app, error);

bool filmFollows(BridgeEffectInstanceInfo effect) =>
    effect.name == 'film_strip' &&
    effect.enabled &&
    effect.values.any((v) =>
        v.id == 'follow' && v.value == const BridgeEffectValue.choice(1));
