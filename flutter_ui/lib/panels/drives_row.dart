import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../widgets/controls.dart';
import 'drive_chain.dart';
import 'fx_section.dart';

class DriverPick implements SectionPick {
  DriverPick(this._ui, this._driver)
      : selection = Listenable.merge([_ui.graphNode, _ui.pickedEffects]);

  final LumitUiState _ui;
  final UuidValue _driver;

  @override
  final Listenable selection;

  @override
  bool get picked => _ui.pickedDriver == _driver;
}

class DrivesRow extends StatelessWidget {
  const DrivesRow({
    super.key,
    required this.layer,
    required this.comp,
    required this.driver,
    required this.end,
    required this.hiddenRows,
    required this.onChanged,
  });

  final LayerReference layer;
  final CompositionReference comp;
  final UuidValue driver;
  final DriverEnd? end;
  final Set<String> Function() hiddenRows;
  final VoidCallback onChanged;

  Future<void> _open(BuildContext context) async {
    final wire = end?.wire;
    final settle = keepFocusNear(context);
    final List<DriverTarget> targets;
    try {
      targets = driverTargets(layer.getGraph(), driver, wire, hiddenRows());
    } catch (_) {
      return;
    }
    await BareDropdown<DriverTarget?>(
      value: targets.where((t) => t.to == wire?.to).firstOrNull,
      options: [null, ...targets],
      label: (t) => t?.row ?? l10n.none,
      group: (t) => t?.box,
      words: targets.length > 12 ? (t) => t?.box ?? '' : null,
      aside: (t) => t?.driven ?? false ? l10n.graphDriven : null,
      onChanged: (t) {
        if (!context.mounted || t?.to == wire?.to) return;
        final now =
            timeOfFrame(comp, context.read<LumitUiState>().playheadFrame.value);
        if (!driveTo(
          layer: layer,
          driver: driver,
          wire: wire,
          to: t?.to,
          read: (scalar) => sampledScalar(scalar, now),
        )) {
          return sayDriveRefused(context);
        }
        onChanged();
        settle();
      },
    ).open(context);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return fxTwoColumnRow(
      context: context,
      name: Text(t.propertyCase(l10n.fxDrives),
          style: t.body, overflow: TextOverflow.ellipsis),
      control: SizedBox(
        width: 200,
        child: Builder(
          builder: (context) => dropdownButton(
            t: t,
            dense: false,
            onPressed: () => _open(context),
            face: dropdownFace(t, end?.label ?? l10n.none),
          ),
        ),
      ),
    );
  }
}
