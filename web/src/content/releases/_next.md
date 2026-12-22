What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- A paint stroke with keyframes on Start or End now draws at each frame as you set it. It could stay stuck on one frame.
- A line of text mixing right-to-left words, such as Arabic or Hebrew, with left-to-right ones keeps each word in its own order, numbers in right-to-left text read left to right, and a right-to-left paragraph in a box wraps, where it ran past the box.
- Audio plugins now get the comp's tempo and position, from its beat grid, or 120 BPM in 4/4 without one, so a plugin that follows tempo can sound different.
- Accumulation motion blur on a Precomp layer now blurs the movement inside it, where it did nothing. If you left the effect on one, that layer now blurs and takes longer to render.
- Motion blur and Accumulation motion blur now draw at 8 and 32 bits per channel, where the frame came out black or its export failed.
- A Glow you add now blooms each light in its own colour, with a bright edge and a longer tail, where an orange light bloomed red. Glows already in a project keep their look. Set **Threshold on** to **Brightest channel** and raise **Core** to give one the new look.
- **Highlight boost** in Depth of field pro starts at 1, which adds nothing. Below 1 it darkened the highlights, so a project that set it lower has brighter highlights now.
