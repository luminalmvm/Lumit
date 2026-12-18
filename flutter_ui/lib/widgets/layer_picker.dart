import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:uuid/uuid.dart';

import '../theme/theme.dart';
import 'controls.dart';

TextStyle layerNumberStyle(LumitTheme t, double? size) =>
    t.mono.copyWith(fontSize: size, color: t.textMuted);

String numberedLayer(int number, String name) => '$number. $name';

/// Where [layer] stands in [layers], counted from 1, or null when it isn't
/// there.
int? layerNumber(List<BridgeLayerEntry> layers, UuidValue? layer) {
  if (layer == null) return null;
  final at = layers.indexWhere((e) => e.layer.internallayerId == layer);
  return at < 0 ? null : at + 1;
}

/// A dropdown that picks one of a composition's layers, or none.
///
/// The closed face and every row of the list lead with the layer's number, so
/// a layer can be found by the number its Timeline row carries and two layers
/// with one name stay apart.
class LayerPicker extends StatelessWidget {
  /// Every layer in the composition, top of the stack first. The numbers are
  /// counted from this list, so it has to be the whole composition and not
  /// only the rows on screen.
  final List<BridgeLayerEntry> layers;

  final UuidValue? value;

  final String empty;

  final String missing;

  /// Whether a layer is on offer. Asked when the list opens and never while
  /// drawing, so it may cross the bridge.
  final bool Function(BridgeLayerEntry) offered;

  final String Function(BridgeLayerEntry)? name;
  final ValueChanged<UuidValue?> onChanged;

  /// The in-row face: 16 tall with a 10px label, for a picker that sits inside
  /// a Timeline row.
  final bool dense;

  final bool plain;
  final bool Function(BridgeLayerEntry)? clips;

  String? _clipLabel() {
    if (clips == null || value == null) return null;
    for (final layer in layers) {
      for (final clip in layer.info.clips) {
        if (clip.id == value) {
          return '${clip.sourceName} \u00b7 ${clip.startFrame}';
        }
      }
    }
    return null;
  }

  const LayerPicker({
    super.key,
    required this.layers,
    required this.value,
    required this.empty,
    required this.missing,
    required this.offered,
    required this.onChanged,
    this.name,
    this.dense = false,
    this.plain = false,
    this.clips,
  });

  String _name(BridgeLayerEntry entry) => name?.call(entry) ?? entry.info.name;

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final number = layerNumber(layers, value);
    final label = value == null
        ? empty
        : number == null
            ? _clipLabel() ?? missing
            : _name(layers[number - 1]);
    if (clips case final include?) {
      return BareLazyDropdown<UuidValue?>(
        value: value,
        label: label,
        dense: dense,
        plain: plain,
        options: () => [
          (null, empty),
          for (final layer in layers)
            if (offered(layer)) ...[
              (layer.layer.internallayerId, _name(layer)),
              if (include(layer))
                for (final clip in layer.info.clips)
                  (clip.id, '    ${clip.sourceName} \u00b7 ${clip.startFrame}'),
            ],
        ],
        onChanged: onChanged,
      );
    }
    return dropdownButton(
      t: t,
      dense: dense,
      plain: plain,
      onPressed: () => _open(context),
      face: dropdownFace(
        t,
        label,
        plain: plain,
        face: number == null
            ? null
            : Flexible(
                child: Builder(
                  builder: (context) => Text.rich(
                    TextSpan(children: [
                      TextSpan(
                        text: '$number',
                        style: layerNumberStyle(
                            t, DefaultTextStyle.of(context).style.fontSize),
                      ),
                      TextSpan(text: ' $label'),
                    ]),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ),
      ),
    );
  }

  Future<void> _open(BuildContext context) async {
    final box = context.findRenderObject()! as RenderBox;
    final origin = box.localToGlobal(Offset.zero);
    final rows = [
      for (var i = 0; i < layers.length; i++)
        if (offered(layers[i])) i,
    ];
    final digits = rows.isEmpty ? 0 : '${rows.last + 1}'.length;
    final current = GlobalKey();
    // Boxed in a record, so picking the empty choice isn't read as the list
    // being dismissed.
    final picking = showLumitPopup<(UuidValue?,)>(
      context: context,
      position: origin + Offset(0, box.size.height + 2),
      builder: (close) => FloatSurface(
        child: Builder(builder: (context) {
          final t = ThemeScope.of(context).theme;
          return IntrinsicWidth(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                MenuRow(
                  selected: value == null,
                  onPressed: () => close((null,)),
                  child: Text(empty),
                ),
                for (final i in rows)
                  MenuRow(
                    key: layers[i].layer.internallayerId == value
                        ? current
                        : null,
                    selected: layers[i].layer.internallayerId == value,
                    onPressed: () => close((layers[i].layer.internallayerId,)),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.baseline,
                      textBaseline: TextBaseline.alphabetic,
                      children: [
                        Text('${i + 1}'.padLeft(digits),
                            style: layerNumberStyle(t, t.small.fontSize)),
                        const SizedBox(width: 8),
                        Text(_name(layers[i])),
                      ],
                    ),
                  ),
              ],
            ),
          );
        }),
      ),
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final row = current.currentContext;
      if (row != null) Scrollable.ensureVisible(row, alignment: 0.5);
    });
    final picked = await picking;
    if (picked != null) onChanged(picked.$1);
  }
}
