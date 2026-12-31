struct FrameUniforms {
    mvp: mat4x4<f32>,
    light_direction: vec4<f32>,
    surface_params: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    var output: VertexOutput;
    output.clip_position = frame.mvp * vec4<f32>(input.position, 1.0);
    // Модель единичная: мировая нормаль совпадает с нормалью вершины.
    output.normal = input.normal;
    return output;
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    // Исходная поверхность — плоская и белая (условный снег), альфа — непрозрачность заливки.
    let base_color = vec3<f32>(1.0, 1.0, 1.0);
    let ambient = 0.3;
    // light_direction указывает НА источник света.
    let diffuse = max(dot(normalize(input.normal), normalize(frame.light_direction.xyz)), 0.0);
    let color = base_color * (ambient + diffuse);
    return vec4<f32>(color, clamp(frame.surface_params.x, 0.0, 1.0));
}
