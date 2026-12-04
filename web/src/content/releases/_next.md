What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- Inside a dissolve, a clip with Echo, Motion blur, Denoise, or Datamosh now has the effect on that clip alone, reading that clip's own frames. It was on both clips mixed.
- Effects that read other frames on a Sequence layer showing a clip that plays a composition now see the next clip across a cut, a fading clip faded, and both clips inside a dissolve, where they saw nothing.
- A clip that plays a composition now shows as a matte or as an effect's layer input, where it showed nothing.
- Accumulation motion blur on a clip that uses Flow now flows its in-between moments, where it crossfaded them.
- A dissolve into a float picture, such as an OpenEXR, keeps the other clip when the two are different sizes, where it dropped it.
- Flow now makes its in-between frames on every slowed clip in a Sequence layer. It stayed off on most clips after the first on a row.
- A 3D model that was left out when Lumit's video memory budget was full now draws.
- A shape or text layer wider or taller than the graphics card's largest texture now draws, where it was left out.
- Text with depth now follows a Character offset animator, where it drew the letters as typed.
