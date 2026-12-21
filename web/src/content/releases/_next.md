What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- Area lights now reflect as rectangles on glossy 3D models. Highlights can change shape and brightness in existing projects.
- A line of text mixing right-to-left words, such as Arabic or Hebrew, with left-to-right ones keeps each word in its own order, numbers in right-to-left text read left to right, and a right-to-left paragraph in a box wraps, where it ran past the box.
- Audio plugins now get the comp's tempo and position, from its beat grid, or 120 BPM in 4/4 without one, so a plugin that follows tempo can sound different.
- EXR footage is read with its values exactly as stored, where anything brighter than white was cut back to white, so highlights in EXR footage can look brighter.
- Audio spectrum now lines up with the path on a Shape layer. It also draws at the right height when an effect above it extends the picture past the layer's edges.
- Gradients in 16-bit PNG and TIFF files and 10-bit and 12-bit video can show less banding. Lumit used to read them at 8 bits.
- Accumulation motion blur on float footage now averages the colour values, so blurred highlights can look different.
- Extract channels reads a channel kept in another part of a multi-part OpenEXR file of the same size, where it read black, so those layers can show the pass they were set to.
- A Stroke layer style no longer leaves a faint line at the layer's edge, runs along the edge of a layer that fills its picture when set to Inside or Centre, and keeps a partly transparent layer's transparency inside it, so stroked layers can look different.
- A track matte now includes its matte layer's layer styles and what its effects and styles draw past the layer's edge, and a Precomp matte layer's own effects and styles, so those mattes can change. A layer named in an effect's Matte row is read with its layer styles too.
