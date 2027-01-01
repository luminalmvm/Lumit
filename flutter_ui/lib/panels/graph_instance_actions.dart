import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/strings.dart';
import '../state/effect_target.dart';

bool detachGraph(BuildContext context, CompositionReference comp,
    LayerReference? layer, UuidValue effect) {
  final app = context.read<LumitState>();
  final ui = context.read<LumitUiState>();
  if ((layer == null ? ui.nodeSubject : ui.selectedComp) != comp) return false;
  try {
    comp.makeGraphIndependent(layer: layer, effect: effect);
  } catch (error) {
    app.postNotice(l10n.portfolioCopyFailed, error: true, cause: error);
    return false;
  }
  app.notifyDocumentChanged();
  ui.model.refresh();
  return true;
}

class GraphInstanceActions {
  final BuildContext context;
  final CompositionReference comp;
  final LayerReference? layer;
  final UuidValue effect;
  final Offset at;
  final ValueChanged<List<UuidValue>> select;

  const GraphInstanceActions(
      this.context, this.comp, this.effect, this.at, this.select,
      {this.layer});

  void detach() {
    if (!context.mounted) return;
    if (detachGraph(context, comp, layer, effect) && context.mounted) {
      select([effect]);
    }
  }

  void expand() => _expand(grouped: true);
  void ungroup() => _expand(grouped: false);

  void _expand({required bool grouped}) {
    if (!context.mounted) return;
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    if (ui.nodeSubject != comp || layer != null && ui.graphLayer != layer) {
      return;
    }
    final List<UuidValue> ids;
    try {
      ids = comp.expandGraphInstance(
          layer: layer, effect: effect, grouped: grouped, x: at.dx, y: at.dy);
    } catch (_) {
      app.postNotice(l10n.graphInlineRefused, error: true);
      return;
    }
    app.notifyDocumentChanged();
    ui.model.refresh();
    if (context.mounted) select(ids);
  }
}
