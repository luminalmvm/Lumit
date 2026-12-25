import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/property_edit.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';

import '../l10n/strings.dart';
import 'app_state.dart';
import 'comp_model.dart';
import 'layer_edits.dart';
import 'preview_throttle.dart';

class PropertyScope {
  final LumitState app;
  final CompModel model;
  final int? revision;
  final bool Function(PropertyEdit, List<BridgeClipCurve>) stageCurves;

  PropertyScope(this.app, this.model, this.revision, this.stageCurves);
}

extension PropertyLayer on LayerReference {
  LayerReference get unbound => edit == null ? this : _withEdit(null);

  LayerReference _withEdit(PropertyEdit? change) => LayerReference(
      internalprojectId: internalprojectId,
      internalcompId: internalcompId,
      internallayerId: internallayerId,
      graphClip: graphClip,
      edit: change);
}

class PropertyPreview extends PreviewThrottle {
  PropertyEdit? _draft;
  (CompositionReference, int?)? _target;

  PropertyEdit? _take(CompositionReference comp, int? revision) {
    final last = _draft;
    _draft = null;
    final target = (comp, revision);
    if (_target == target) return last;
    last?.pending.dispose();
    _target = target;
    return null;
  }

  @override
  void cancel() {
    super.cancel();
    _draft?.pending.dispose();
    _draft = null;
    _target = null;
  }
}

class PropertyChanges {
  final PropertyEdit draft;

  PropertyChanges._(this.draft);

  final _onDiscard = <void Function()>[];

  void onDiscard(void Function() restore) => _onDiscard.add(restore);

  LayerReference bind(LayerReference live) => live._withEdit(draft);

  static Never refuse() => throw const _Refused();

  static bool run(LayerReference layer, bool Function(PropertyChanges) edit,
      {PropertyScope? scope,
      ({
        CompositionReference comp,
        int frame,
        double scale,
        PropertyPreview session
      })? preview}) {
    final app = scope?.app;
    final project = ProjectReference(internalid: layer.internalprojectId);
    try {
      final draft = preview?.session._take(preview.comp, scope?.revision) ??
          project.beginPropertyEdit(revision: scope?.revision);
      final changes = PropertyChanges._(draft);
      var published = false;
      try {
        if (!edit(changes)) {
          draft.cancel();
          return false;
        }
        if (preview != null) {
          draft.preview(
              comp: preview.comp, frame: preview.frame, scale: preview.scale);
          preview.session._draft = draft;
          return true;
        }
        published = draft.finish();
        if (published) scope?.model.refreshIfMoved();
        return published;
      } finally {
        if (!identical(preview?.session._draft, draft)) draft.pending.dispose();
        if (!published) {
          for (final restore in changes._onDiscard.reversed) {
            restore();
          }
        }
      }
    } on _Refused {
      if (preview == null) app?.postNotice(l10n.layerEditRefused);
      return false;
    } on BridgeError catch (error) {
      if (preview != null) return false;
      if (app == null) rethrow;
      reportEditFailure(app, error);
      return false;
    }
  }
}

class _Refused {
  const _Refused();
}
