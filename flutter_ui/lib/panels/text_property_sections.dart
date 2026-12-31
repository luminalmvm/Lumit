import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';

import '../l10n/strings.dart';
import 'clip_artwork_binding.dart';
import 'fx_section.dart';
import 'paragraph_panel_frb.dart';
import 'text_animator_rows_frb.dart';
import 'text_panel_frb.dart';

({List<Widget> formatting, Widget animators}) textPropertySections({
  required LayerReference layer,
  required CompositionReference comp,
  required int playheadFrame,
  required ValueChanged<int> onSeek,
  required VoidCallback onChanged,
  required bool Function(String) isOpen,
  required ValueChanged<String> toggle,
  required bool showFormatting,
  bool solid = false,
  ClipArtworkBinding? artwork,
  String? scope,
}) =>
    (
      formatting: [
      if (showFormatting) TextPanelFrb(
        artwork: artwork,
        showClipWords: false,
        section: (rows) => FxSection(
          title: l10n.panelText,
          scope: scope == null ? null : '$scope/text',
          open: isOpen('text'),
          onToggle: () => toggle('text'),
          rows: rows,
        ),
      ),
      if (showFormatting) ParagraphPanelFrb(
        artwork: artwork,
        section: (rows) => FxSection(
          title: l10n.panelParagraph,
          scope: scope == null ? null : '$scope/paragraph',
          open: isOpen('paragraph'),
          onToggle: () => toggle('paragraph'),
          rows: rows,
        ),
      ),
      ],
      animators: TextAnimatorRowsFrb(
        sliver: artwork != null,
        key: artwork == null ? ValueKey('anim-card-${layer.internallayerId}') : null,
        layer: layer,
        comp: comp,
        artwork: artwork,
        solid: solid,
        playheadFrame: playheadFrame,
        onSeek: onSeek,
        onChanged: onChanged,
        open: isOpen('animators'),
        onToggle: () => toggle('animators'),
        renameScope: scope ?? 'properties',
      ),
    );
