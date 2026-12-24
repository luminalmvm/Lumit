What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- A matte layer now takes its own matte into account. A picture gated by a chain of mattes can change.

- Area lights now reflect as rectangles on glossy 3D models. Highlights can change shape and brightness in existing projects.
- With Collapse and motion blur on, layers inside a Precomp layer now blur as the Precomp layer or camera moves. If you added Accumulation motion blur for this, turn one of the two off to avoid blurring the movement twice.
- A moving 3D layer with its motion blur switch on keeps its own depth for Depth of field pro and other effects that read the scene's depth, where it read as far away and was blurred out of focus.
- EXR footage is read with its values exactly as stored, where anything brighter than white was cut back to white, so highlights in EXR footage can look brighter.
- Audio spectrum now lines up with the path on a Shape layer. It also draws at the right height when an effect above it extends the picture past the layer's edges.
- Gradients in 16-bit PNG and TIFF files and 10-bit and 12-bit video can show less banding. Lumit used to read them at 8 bits.
- Accumulation motion blur on float footage now averages the colour values, so blurred highlights can look different.
- Shape layers are drawn with smoother curves and exact edges, and outlines at their full width, where they came out about half a pixel thin. A Shape layer shown very large now stays sharp. Shape edges and outlines can look slightly different.
- Text and Shape layers shown very large stay sharp with colour effects, blurs, glows, shadows and most layer styles on them. A layer that is only moved or scaled is drawn on the frame's own pixels, so small text and icons are crisper, and dark gradients and very dim colours no longer show steps. Tapered outlines are drawn at their full width too. Text edges can look slightly different.
- Letters turned by a text animator turn clockwise, as layers do, and are scaled and skewed before they turn. They turned anticlockwise. Letters on a path lean with the curve, where they leaned against it.
- Accumulation motion blur and Posterize time now see the layers below them through the camera and lights above them. A Shape layer close to that camera stays sharp under the shutter, and layers below can be lit and focused as they are without it.
- Extract channels reads a channel kept in another part of a multi-part OpenEXR file of the same size, where it read black, so those layers can show the pass they were set to.
- Steep fades and crossfades can sound slightly different as Lumit now follows the curve at every sample.
- Audio level and Beat trigger now hear a single layer or clip before the master fader. If you've adjusted the master, the animation can change. This comp still follows the master.
- The camera's depth of field blurs a small 3D layer as far as a large one at the same distance, where it stopped at about the layer's own size, so a small layer well out of focus is softer.
- Depth of field pro keeps an out-of-focus point where it is. Away from the middle of the frame its blur landed farther out, by up to about half the blur.
- A text layer with no Style named is drawn in its family's Regular, as the Text panel already showed it, where some families drew in another face such as Medium.
- `Delete` with a layer group's header selected removes the group and everything in it, where it removed only the group's layers.
- Changing a nested composition's size, or cropping it to its region of interest, now moves the Anchor point of the layers that nest it, and their masks and the layers parented to them with it, so its picture stays where it was there.
- Particulate's Physical particles that give off light now glow and turn white where they are brightest, and the composition's lights no longer dim or tint them, so fire and sparks can look brighter. Set **Glow** and **White-hot cores** to 0 for the look they had.
- With Depth of field on **Camera**, Physical particles take the iris of the camera's lens, and with **Composition camera** on they blur when the camera or their layer moves while the shutter is open.
- Lens flare's modern lenses have a different coating on each element, so ghosts come in several colours, and the light's starburst follows the iris more closely.
- Lens flare draws a large bright area as one smooth flare in that area's own shape, where a grid could show through it, and draws faster with only a few lights. A flare from a **Matte**, and Sprite flare's, also keeps its brightness as its light moves and in smaller previews, so existing flares can look brighter or dimmer.
- Lens dirt lights its specks from the picture close by and gives each disc the colour of that light. With **Ignore camera lens** off, its discs also take the number of blades, roundness and rotation of the lens. Its look changes in existing projects.
- Glass mirrors what lies around it in its rounded edge, so its edges look different.
- Depth of field pro spreads its samples differently, so grain in a strong blur can move.
- Blurs fade all the way out, where the blur of a very bright light ended in a faint square edge. Anything that blurs, such as Blur, Drop shadow, Shadow/highlight and Colour correction, can look slightly softer round bright lights.
- Glow is even at the edge of the frame at every Radius, where a light touching the edge could glow brighter or dimmer there as Radius changed. A very wide halo with **Falloff** on, and Energy line's, no longer gathers extra light in the corners.
- Radial blur's Spin follows a true circle, where a large Amount bent outwards, so large spins look different.
- Mosaic's blocks are the average of every pixel in them, where they were taken from a few, so their colours can change slightly.
- Motion blur, Datamosh and Optical flow slow motion follow the edges of moving things more closely, so they can look slightly different.
- Smoke and fire is rebuilt. Fire and smoke are far more detailed and draw much faster, fires throw off embers, the camera's depth of field blurs them, the effect has more than twice as many controls and 18 presets, and existing smoke and fire looks different. Bake any baked simulation again.
- Smoke and fire goes round the layers its Collision rows name, where it passed through them.
- Particulate and Smoke and fire with **All 3D layers** on now hit built-in 3D shapes, extruded text and extruded Shape layers, where they passed through them. Particles light those shapes and Model layers too. Particulate's **Floor** gives way to a level layer it hits below it.
- Glowing particles in front of Smoke and fire no longer leave dark dots and gaps in the flames.
- Flow points follows its field in finer steps when it moves many points, so they can land in slightly different places.
- Holographic foil's Glitter and Sparkle colours are more accurate, so those foils can change slightly.
- Minimax with a **Radius** over 64 stops at that Radius along its **Angle**, where it reached further, so its long streaks get shorter.
- JavaScript expressions now read a light's options, a camera's Focus distance, Aperture and Blur level, and a Model layer's part rows. An expression that asked for one of these failed and kept the property's own value, so it can now give a different value.
- A Stroke layer style no longer leaves a faint line at the layer's edge, runs along the edge of a layer that fills its picture when set to Inside or Centre, and keeps a partly transparent layer's transparency inside it, so stroked layers can look different.
- A track matte now includes its matte layer's layer styles and what its effects and styles draw past the layer's edge, and a Precomp matte layer's own effects and styles, so those mattes can change. A layer named in an effect's Matte row is read with its layer styles too.
- Particulate on a Null layer now draws its particles, where it drew nothing. A Null with Particulate, Smoke and fire or Cloud on it goes by that name in the Timeline.
- Cloud turns the 3D switch on when it is added to a 2D layer, where it drew nothing until the switch was turned on.
- A text expression in Rhai now runs as several statements, so one that sets a value with `let` shows its result, where the layer showed its typed words.
- Cloud draws rounder, less repetitive clouds, and blurs under its own layer's motion blur switch and the camera's depth of field, so clouds in existing projects look different.
- Video marked as full range, as many phones and screen recorders save it, is read at its full range, where its shadows and highlights could be cut off.
- Glow set to show only its halo has a see-through background that follows the halo's brightness, so it can blend differently over the layers below.
- On a Lens flare with Squeeze, the starburst is stretched along the frame's width whichever way it's turned, so it can change shape.
- Trimming or extending the start of a clip keeps its keys at the same moment in the footage, where they moved with the clip's start.
- A Precomp layer used as a matte, or picked in an effect's Layer row, is now cut to its own masks, so those pictures can change. As a matte it shows its own paint too.
- In a group with Retime, counters, captions, text animators and expressions now follow the group's time, where they read the composition's. So do Clone to points' time offsets, Time loop, Particulate's sprites, parents and motion blur, so those layers can look different.
- Warps such as Twirl, Ripple, Polar coordinates, Warp, Corner pin, Displacement map and Turbulent displace stay smooth where they shrink the picture, where fine detail broke up and shimmered. Transform does the same when it scales a picture down.
- A long Motion blur is a smooth streak, where it could show separate copies of a fast edge.
- Halftone averages the picture under each cell and its marks join as they grow, so it flickers less. Dark areas and very small cells can look darker.
- Voronoi, Stripes, Woodgrain, Wave pattern, Bend, Sphere, Cylinder and the gradient textures have smooth edges, where they were jagged.
- Lighting's long shadows are smooth. Inner shadow at a large Size reaches in from every edge of a layer that fills the frame, where it missed the top and bottom.
- Hatch, Contours and DisplaceX draw properly in an 8-bit project, where their lines and edges broke up.
- A Precomp layer with a mask and motion blur moves its mask with it, where the mask stayed still while the layer blurred.
- Shapes and text in a composition that Time loop draws at another moment stay sharp when it's shown larger than its own size.
- A new Particulate is drawn flat on its layer, where it started in the composition's 3D space. For particles in a scene, choose **Layer ▸ New ▸ Particles**. Switching **Composition camera** on hides the layer's own picture, and **Composite on original** shows it again.
- A quick start opens Lumit straight away, without the splash. The splash still shows while Lumit takes longer, such as when it scans new plugins.
- In an 8-bit or 32-bit project, Type fill draws its words, where they were missing. Label points, Roto brush mattes, depth passes and OpenFX plugins now work at the project's depth there too, so those layers can look different.
