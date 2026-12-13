import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import 'clip_artwork_binding.dart';
import 'fx_section.dart';
import 'paragraph_panel_frb.dart';
import 'text_panel_frb.dart';

List<Widget> textPropertySections({
  required bool Function(String) isOpen,
  required ValueChanged<String> toggle,
  ClipArtworkBinding? artwork,
  String? scope,
}) =>
    [
      TextPanelFrb(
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
      ParagraphPanelFrb(
        artwork: artwork,
        section: (rows) => FxSection(
          title: l10n.panelParagraph,
          scope: scope == null ? null : '$scope/paragraph',
          open: isOpen('paragraph'),
          onToggle: () => toggle('paragraph'),
          rows: rows,
        ),
      ),
    ];
