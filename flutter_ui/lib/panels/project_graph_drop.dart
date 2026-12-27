import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import 'package:lumit_flutter/main.dart';
import 'template_place.dart';
import '../state/effect_target.dart';
import '../widgets/controls.dart';

class ProjectGraphDrop extends StatelessWidget {
  final EffectTarget target;
  final Widget child;

  const ProjectGraphDrop(
      {super.key, required this.target, required this.child});

  @override
  Widget build(BuildContext context) => DragTarget<Object>(
        onWillAcceptWithDetails: (d) =>
            graphEffectDrop(d.data) &&
            target.acceptsGraph(context.read<LumitUiState>()),
        onAcceptWithDetails: (d) => applyGraphDrop(context.read<LumitState>(),
            context.read<LumitUiState>(), target, d.data),
        builder: (context, candidate, _) => DropZone(
          weight: 1,
          wash: 0.06,
          lit: candidate.isNotEmpty &&
              target.acceptsGraph(context.read<LumitUiState>()),
          child: child,
        ),
      );
}
