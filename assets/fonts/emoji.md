# Emoji fonts

Lumit embeds the following files in the text renderer. The desktop bundle includes their notices under `flutter_assets/assets/licenses`.

| File | Source | Licence |
| --- | --- | --- |
| NotoColorEmoji.ttf | [Noto Emoji 2.051](https://github.com/googlefonts/noto-emoji/tree/v2.051/fonts) | SIL OFL 1.1 |
| NotoEmoji.ttf | [Google Fonts, Noto Emoji variable weight](https://github.com/google/fonts/tree/main/ofl/notoemoji) | SIL OFL 1.1 |
| FluentEmojiFlat.ttf | [Fluent Emoji Webfont](https://github.com/tetunori/fluent-emoji-webfont/tree/b7fc5ad4ceb3c7d665087040073d4b64490af96f) from [Microsoft Fluent Emoji](https://github.com/microsoft/fluentui-emoji) | MIT |

Fluent Emoji Flat retains its bitmap strike. Remove the redundant `SVG `, `COLR` and `CPAL` tables with fontTools when updating that file. Keep the colour bitmaps, shaping tables and both MIT notices. Check mixed text, joined sequences and flags with the text renderer before changing versions.

Apple Color Emoji is provided locally by the system or library.
