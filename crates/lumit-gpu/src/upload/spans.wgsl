struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) colour: vec4<f32>,
}

@vertex
fn span(@builtin(vertex_index) corner: u32, @location(0) ends: vec2<u32>,
        @location(1) row: u32, @location(2) size: vec2<u32>, @location(3) colour: vec4<f32>) -> Vertex {
    let edge = vec2<f32>(vec2<u32>(ends[corner & 1u], row + (corner >> 1u)));
    let xy = edge / vec2<f32>(size) * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return Vertex(vec4<f32>(xy, 0.0, 1.0), colour);
}

@fragment
fn paint(in: Vertex) -> @location(0) vec4<f32> {
    return in.colour;
}
