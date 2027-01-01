import 'dart:async';

import '../src/rust/api/project.dart';
import 'preview_throttle.dart';

abstract final class StageFan {
  static void Function(void Function() edit)? current;

  static void within(
      void Function(void Function() edit) fan, void Function() body) {
    final outer = current;
    current = fan;
    try {
      body();
    } finally {
      current = outer;
    }
  }
}

class StagedEdit {
  static bool armed = false;

  final PreviewThrottle _throttle = PreviewThrottle();
  ProjectReference? _project;
  void Function()? _last;

  bool get active => _project != null;

  void tick(ProjectReference? project, void Function() edit) {
    if (project == null) return;
    final fan = StageFan.current;
    final whole = fan == null ? edit : () => fan(edit);
    _project = project;
    _last = whole;
    _throttle.request(() => _stage(project, whole));
  }

  void commit() {
    final project = _project, last = _last;
    _reset();
    if (project == null) return;
    try {
      if (last != null) {
        project.beginUndoGroup();
        try {
          last();
        } finally {
          project.endUndoGroup();
        }
      }
    } finally {
      _end(project);
    }
  }

  void cancel([void Function()? putBack]) {
    final project = _project;
    _reset();
    if (project == null) return;
    if (putBack != null) _stage(project, putBack);
    scheduleMicrotask(() => _end(project));
  }

  void _reset() {
    _throttle.cancel();
    _project = null;
    _last = null;
  }

  static void _stage(ProjectReference project, void Function() edit) {
    try {
      project.stageArm();
    } catch (_) {
      return;
    }
    armed = true;
    try {
      edit();
    } catch (_) {
      // A refused tick shows nothing; the release still commits or refuses.
    } finally {
      armed = false;
      try {
        project.stageDisarm();
      } catch (_) {
        // The worker has gone; the release still commits.
      }
    }
  }

  static void _end(ProjectReference project) {
    try {
      project.stageEnd();
    } catch (_) {
      // Nothing was staged on a project that has gone.
    }
  }
}
