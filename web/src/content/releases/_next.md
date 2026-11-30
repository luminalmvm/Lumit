What the next release has to say before anybody updates to it. A change that alters what a
project or a setting does adds its line here. Each nightly's GitHub release carries the
section below, and when the release note is written the lines move into it.

## Before you update

- Sprite flare's light now runs to white where it is brighter than full, because **Burn** starts at 100. Set **Burn** to 0 to keep a flare as it was.
- Depth of field pro no longer lets what is under the layer show through where its highlights are.
- Flow now makes its in-between frames on a layer whose Retime has an expression, such as `loopOut`. It stayed off there.
- An adjustment layer now uses its blend mode, where it was always drawn as Normal. A project with a mode other than Normal on an adjustment layer will look different.
- An expression on an effect's colour that reads its layer or comp now draws the colour its swatch shows, where it used to run without them.
- A Precomp layer scaled up, under a scaled parent or close to the camera now draws its composition at that size, so text and shapes inside it are sharp where they were soft. Footage inside it can look sharper too.
- Accumulation motion blur now blurs the footage in a clip on a Sequence layer and inside a Precomp layer, where it held the frame still. A project with either under the effect will look different.
- Echo, Datamosh and the other effects that read other frames now see the footage inside a clip that plays a composition move, where it was held.
- A clip that plays a composition or a solid now fades before its layer's effects, as a footage clip does. A Glow or a Drop shadow on the layer fades with the clip.
- Video footage is up to 3 codes brighter in its darks, where it was read too dark before. Anything matched by eye to dark footage may look slightly different.
- A picture or video with an odd height is now read at its full height, where it was squeezed by a row. It is very slightly sharper.
- Particulate in Sprite mode now holds the Sprite layer's last frame after that layer ends, and its first before it starts, where it used to draw discs.
- A layer with both Drop shadow and Outer glow no longer casts a shadow from its glow, so the shadow is smaller and lighter than before.
- A puppet on footage now cuts its mesh from the frame the first pin was placed on, where it was cut afresh from every frame. A puppet on moving footage will bend differently, and what moves off that mesh is no longer drawn while a pin is moved.
- Inside a dissolve each clip's effects are now drawn on that clip alone, where both clips' effects ran on the mixed picture. A dissolve between clips with effects will look different part way through.
- A layer with no effects is no longer dimmed twice where it is part clear and the comp's lights, its shadows or the camera's depth of field reach it. Soft edges in those comps are a little brighter than before.
- Four or more Smooth drivers wired one into the next now all smooth, where those past the third did nothing. Whatever such a chain drives will move more calmly.
- Audio level, Beat trigger, Audio spectrum and a duck now hear a retimed layer, Precomp or clip, which they read as silence. Whatever they drive will now follow that sound.
- A graphics template copy whose Volume or audio effect control is keyed, or runs an expression, now plays it moving, where it held its first value. Its sound will change over the copy.
- A 3D model with a normal map and no tangents of its own now shades correctly along mirrored and split uvs, so those seams may look different.
- On an adjustment layer, Motion blur now works beside Datamosh or Denoise on the frames at a cut, where it did nothing, and Denoise beside Datamosh no longer averages in the shot before.
- Footage in a node graph read or nested by another graph, or applied by a Node graph effect, now moves under Echo and the other effects that read other frames, where it held still.
