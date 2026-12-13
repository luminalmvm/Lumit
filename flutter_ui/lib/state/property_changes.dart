import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/property_edit.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';

import '../l10n/strings.dart';
import 'app_state.dart';
import 'comp_model.dart';
import 'layer_edits.dart';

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
      edit: change);
}

class PropertyChanges {
  final PropertyEdit draft;

  PropertyChanges._(this.draft);

  final _onDiscard = <void Function()>[];

  void onDiscard(void Function() restore) => _onDiscard.add(restore);

  LayerReference bind(LayerReference live) => live._withEdit(draft);

  static Never refuse() => throw const _Refused();

  static bool run(LayerReference layer, bool Function(PropertyChanges) edit,
      {PropertyScope? scope}) {
    final app = scope?.app;
    final project = ProjectReference(internalid: layer.internalprojectId);
    try {
      final draft = project.beginPropertyEdit(revision: scope?.revision);
      final changes = PropertyChanges._(draft);
      var published = false;
      try {
        if (!edit(changes)) {
          draft.cancel();
          return false;
        }
        published = draft.finish();
        if (published) scope?.model.refreshIfMoved();
        return published;
      } finally {
        draft.pending.dispose();
        if (!published) {
          for (final restore in changes._onDiscard.reversed) {
            restore();
          }
        }
      }
    } on _Refused {
      app?.postNotice(l10n.layerEditRefused);
      return false;
    } on BridgeError catch (error) {
      if (app == null) rethrow;
      reportEditFailure(app, error);
      return false;
    }
  }
}

class _Refused {
  const _Refused();
}
