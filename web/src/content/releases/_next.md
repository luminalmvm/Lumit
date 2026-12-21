What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- A matte layer now takes its own matte into account. A picture gated by a chain of mattes can change.

- Area lights now reflect as rectangles on glossy 3D models. Highlights can change shape and brightness in existing projects.
- With Collapse and motion blur on, layers inside a Precomp layer now blur as the Precomp layer or camera moves. If you added Accumulation motion blur for this, turn one of the two off to avoid blurring the movement twice.
- A moving 3D layer with its motion blur switch on keeps its own depth for Depth of field pro and other effects that read the scene's depth, where it read as far away and was blurred out of focus.
- A line of text mixing right-to-left words, such as Arabic or Hebrew, with left-to-right ones keeps each word in its own order, numbers in right-to-left text read left to right, and a right-to-left paragraph in a box wraps, where it ran past the box.
- Audio plugins now get the comp's tempo and position, from its beat grid, or 120 BPM in 4/4 without one, so a plugin that follows tempo can sound different.
- EXR footage is read with its values exactly as stored, where anything brighter than white was cut back to white, so highlights in EXR footage can look brighter.
- Audio spectrum now lines up with the path on a Shape layer. It also draws at the right height when an effect above it extends the picture past the layer's edges.
- Gradients in 16-bit PNG and TIFF files and 10-bit and 12-bit video can show less banding. Lumit used to read them at 8 bits.
- Accumulation motion blur on float footage now averages the colour values, so blurred highlights can look different.
- Shape layers are drawn with smoother curves and exact edges, and outlines at their full width, where they came out about half a pixel thin. A Shape layer shown very large now stays sharp. Shape edges and outlines can look slightly different.
- Extract channels reads a channel kept in another part of a multi-part OpenEXR file of the same size, where it read black, so those layers can show the pass they were set to.
