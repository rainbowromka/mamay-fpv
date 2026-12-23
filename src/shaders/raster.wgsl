struct FrameUniforms {
    mvp: mat4x4<f32>,
    light_direction: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

@group(1) @binding(0)
var raster_texture: texture_2d<f32>;

@group(1) @binding(1)
var raster_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = frame.mvp * vec4<f32>(input.position, 1.0);
    output.uv = input.uv;
    output.color = input.color;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Текстура в формате sRGB: преобразование в линейное пространство
    // выполняет GPU. Альфа слоя задаётся цветом вершин (непрозрачностью слоя).
    let texel = textureSample(raster_texture, raster_sampler, input.uv);
    return vec4<f32>(texel.rgb, texel.a) * input.color;
}
