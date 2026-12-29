import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/film_path.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../state/film_draw.dart';
import '../widgets/controls.dart';

const newPathParam = 'new_path';
const _draw = 'draw';

String _nameOf(BridgeNewPath? path) => switch (path) {
      BridgeNewPath.wave => l10n.newPathWave,
      BridgeNewPath.flyThrough => l10n.newPathFlyThrough,
      BridgeNewPath.coil => l10n.newPathCoil,
      BridgeNewPath.loop => l10n.newPathLoop,
      BridgeNewPath.loopTheLoop => l10n.newPathLoopTheLoop,
      null => l10n.newPathDraw,
    };

class NewPathDropdown extends StatelessWidget {
  final ValueChanged<String>? onPressed;

  const NewPathDropdown({super.key, required this.onPressed});

  @override
  Widget build(BuildContext context) => BareDropdown<String>(
        value: '',
        options: [for (final path in BridgeNewPath.values) path.name, _draw],
        label: (name) => name.isEmpty
            ? l10n.newPathChoose
            : _nameOf(BridgeNewPath.values.asNameMap()[name]),
        onChanged: onPressed == null
            ? null
            : (name) => onPressed!('$newPathParam/$name'),
      );
}

bool pressNewPath(BuildContext context, LayerReference layer, UuidValue effect,
    String param) {
  if (!param.startsWith('$newPathParam/')) return false;
  final app = Provider.of<LumitState>(context, listen: false);
  final ui = Provider.of<LumitUiState>(context, listen: false);
  ui.filmDraw.value?.abandon();
  final path = BridgeNewPath.values
      .asNameMap()[param.substring(newPathParam.length + 1)];
  if (path == null) {
    FilmDraw.start(app, ui, layer, effect);
    return true;
  }
  try {
    layer.layFilm(strip: effect, path: path);
  } on BridgeError catch (error) {
    reportPathFailure(app, error);
  }
  ui.model.refresh();
  return true;
}
