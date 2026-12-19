import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../state/drag_payloads.dart';
import '../state/effect_target.dart';
import '../state/ui_state.dart';
import '../widgets/controls.dart';

class ProjectGraphDrop extends StatelessWidget {
  final EffectTarget target;
  final Widget child;

  const ProjectGraphDrop(
      {super.key, required this.target, required this.child});

  @override
  Widget build(BuildContext context) => DragTarget<NodeGraphDragData>(
        onAcceptWithDetails: (details) => context
            .read<LumitUiState>()
            .applySavedGraph(target, details.data.comp),
        builder: (context, candidate, _) => DropZone(
          weight: 1,
          wash: 0.06,
          lit: candidate.isNotEmpty &&
              target.acceptsGraph(context.read<LumitUiState>()),
          child: child,
        ),
      );
}
