// What a drag carries between panels.
//
// Each of these types is the *contract* between one panel that produces a drag
// and another that accepts it: nothing else produces a `FootageDragData`, and
// the Timeline's drop target accepts nothing else. Changing a payload therefore
// breaks a gesture silently — the drop simply stops matching — which is why they
// live here together rather than beside whichever panel happened to need one
// first.

import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show readEffectPreset;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:uuid/uuid.dart' show UuidValue;

/// Footage dragged from the Project panel onto the Timeline, or onto the New
/// composition button.
///
/// It carries the handles themselves, not ids to look them back up by: on frb the
/// reference *is* the identity, so the drop calls `addFootageLayer` with what it
/// was given and never has to search the project for it.
///
/// A *list*, because the Project panel selects more than one row: dragging any
/// row of a multi-selection brings the whole selection, which is what makes
/// "drop four clips on New composition" a single gesture. A single-item drag is
/// the same payload with one entry, so the drop targets have one path.
class FootageDragData {
  final List<FootageReference> footage;

  final String label;
  final List<ItemReference> items;
  final BridgeSourceDrag? sourceDrag;
  const FootageDragData(this.footage, this.label, {this.items = const [], this.sourceDrag});
}

/// A composition dragged from the Project panel onto another comp's Timeline,
/// where the drop nests it as a Precomp layer. [items] is the whole selection
/// it was dragged with, and each of those is placed too.
class CompDragData {
  final CompositionReference comp;

  final String label;
  final List<ItemReference> items;
  const CompDragData(this.comp, this.label, {this.items = const []});
}

class NodeGraphDragData extends CompDragData {
  const NodeGraphDragData(super.comp, super.label);
}

class SolidDragData {
  final SolidReference solid;

  final String label;
  final List<ItemReference> items;
  const SolidDragData(this.solid, this.label, {this.items = const []});
}

List<ItemReference>? droppedProjectItems(Object? data) => switch (data) {
      FootageDragData(:final items) ||
      CompDragData(:final items) ||
      SolidDragData(:final items)
          when items.isNotEmpty =>
        items,
      FootageDragData(:final footage) => [
          for (final f in footage) ItemReference.footage(f),
        ],
      CompDragData(:final comp) => [ItemReference.composition(comp)],
      SolidDragData(:final solid) => [ItemReference.solid(solid)],
      ProjectItemsDragData(:final items) => items,
      _ => null,
    };

class ProjectItemsDragData {
  final List<ItemReference> items;

  final String label;
  const ProjectItemsDragData(this.items, this.label);
}

class LibraryDragData {
  final List<String> paths;
  final List<String> ids;
  final String label;
  final double seconds;
  final BridgeSourceDrag? sourceDrag;
  const LibraryDragData(this.paths,this.ids,this.label,{this.seconds=0,this.sourceDrag});
}

BridgeSourceDrag? sourceDragOf(Object? data) => switch (data) {
  FootageDragData(:final sourceDrag) || LibraryDragData(:final sourceDrag) => sourceDrag,
  _ => null,
};

class TemplateDragData {
  final bool unpackable;
  final bool pictureInput;
  final String path;

  final String label;

  final double seconds;
  const TemplateDragData(this.path, this.label, {this.seconds = 0, this.unpackable = false, this.pictureInput = false});
}

class EffectDragData {
  /// The effect last put on a layer by name, by a drop, a menu or a panel:
  /// what Effect ▸ Apply last effect puts on next. Not written down.
  static String? last;

  /// The stable match name `addEffect` takes. Empty for a preset.
  final String name;
  final String label;

  final String? presetPath;
  final bool audio;
  bool get supportsAudio => audio || presetPath != null;

  const EffectDragData(this.name, this.label, {this.audio = false})
      : presetPath = null;
  const EffectDragData.preset(String path, this.label)
      : name = '',
        presetPath = path,
        audio = false;

  /// Put what was dragged onto [layer]'s stack, or with [clip] onto that
  /// clip's own. With [group] a preset goes onto that group's. A preset's keys start at the comp frame [atFrame]. Quiet when
  /// the engine refuses or the file has gone: the drop then simply did nothing.
  Future<void> landOn(LayerReference layer,
          {UuidValue? clip, UuidValue? group, required int atFrame}) =>
      landOnEach([layer], clip: clip, group: group, atFrame: atFrame);

  Future<void> landOnEach(List<LayerReference> layers,
      {UuidValue? clip, UuidValue? group, required int atFrame}) async {
    String? text;
    if (presetPath case final path?) {
      try {
        text = await readEffectPreset(path: path);
      } catch (_) {
        return;
      }
    }
    for (final layer in layers) {
      try {
        if (text != null) {
          if (clip != null || group != null) {
            layer.loadPreset(
                text: text, clip: clip, group: group, atFrame: atFrame);
          } else {
            layer.pasteEffects(text: text, atFrame: atFrame);
          }
        } else if (clip != null) {
          layer.addClipEffect(clip: clip, name: name);
          last = name;
        } else {
          layer.addEffect(name: name);
          last = name;
        }
      } catch (_) {}
    }
  }
}
