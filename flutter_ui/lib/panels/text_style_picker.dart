part of 'effects_presets_panel_frb.dart';

void browseTextPresets(LumitUiState ui) {
  ui.presetCategoryRequest.value = PresetKind.text.name;
  ui.revealPanel(Panel.presets);
  ui.activePane.value = Panel.presets.pane();
  ui.panelsChanged();
}

class TextStylePicker extends StatefulWidget {
  final LumitUiState ui;
  final List<LibraryPreset> items;
  final String selected;
  final ValueChanged<LibraryPreset> onPick;
  final VoidCallback onBrowse;

  const TextStylePicker(
      {super.key,
      required this.ui,
      required this.items,
      required this.selected,
      required this.onPick,
      required this.onBrowse});

  @override
  State<TextStylePicker> createState() => _TextStylePickerState();
}

class _TextStylePickerState extends State<TextStylePicker> {
  late final _previews = PresetPreviews(widget.ui);

  @override
  void dispose() {
    _previews.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ws = widget.ui.workspace;
    return Column(mainAxisSize: MainAxisSize.min, children: [
      LayoutBuilder(builder: (_, box) {
        const gap = 6.0;
        final columns = ((box.maxWidth + gap) / 76).floor().clamp(1, 4);
        final width = (box.maxWidth + gap) / columns - gap;
        final extent = width * 9 / 16 + t.density.laneRow;
        final rows = (widget.items.length / columns).ceil().clamp(1, 3);
        return SizedBox(
            height: rows * (extent + gap) - gap,
            child: EdgeFade(
                axis: Axis.vertical,
                child: GridView.builder(
                    primary: false,
                    scrollCacheExtent: const ScrollCacheExtent.pixels(0),
                    padding: EdgeInsets.zero,
                    itemCount: widget.items.length,
                    gridDelegate: SliverGridDelegateWithFixedCrossAxisCount(
                        crossAxisCount: columns,
                        mainAxisExtent: extent,
                        mainAxisSpacing: gap,
                        crossAxisSpacing: gap),
                    itemBuilder: (_, i) {
                      final item = widget.items[i];
                      final picked = widget.selected == item.id;
                      return Semantics(
                          selected: picked,
                          button: true,
                          child: GestureDetector(
                              key: ValueKey('caption-style-${item.id}'),
                              behavior: HitTestBehavior.opaque,
                              onTap: () => widget.onPick(item),
                              child: Column(children: [
                                Expanded(
                                    child: _PresetPreview(
                                        key: ValueKey(item.id),
                                        panel: _previews,
                                        item: item,
                                        picked: picked,
                                        animate: ws.presetBrowser['preview'] !=
                                            false,
                                        compare: false)),
                                SizedBox(
                                    height: t.density.laneRow,
                                    child: Center(
                                        child: Text(item.name,
                                            textDirection:
                                                nameDirection(item.name),
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: t.small.copyWith(
                                                color: picked
                                                    ? t.textPrimary
                                                    : t.textSecondary)))),
                              ])));
                    })));
      }),
      const SizedBox(height: 6),
      Align(
        alignment: AlignmentDirectional.centerEnd,
        child: HouseButton(
          small: true,
          frameless: true,
          onPressed: widget.onBrowse,
          child: Text(l10n.presetBrowseText,
              maxLines: 1, overflow: TextOverflow.ellipsis),
        ),
      ),
    ]);
  }
}
