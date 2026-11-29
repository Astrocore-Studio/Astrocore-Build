import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

// Покачивание снимка экрана у пьяного: три смещённых копии кадра смешиваются, смещения
// ходят по кругу со временем. Перенос шейдера `drunk.swsl` SS14 @ 2f4a2aad.
struct Drunk {
    // Сила, 0..1.
    booze_power: f32,
    // Скорость движения: 1 — обычная, 0 — без движения.
    time_scale: f32,
    // Начальная фаза движения.
    phase: f32,
    // Множитель смещения: 1 — обычный.
    distortion_scale: f32,
    // Время, с (`TIME`).
    time: f32,
};

@group(0) @binding(0) var screen_texture: texture_2d<f32>;
@group(0) @binding(1) var screen_sampler: sampler;
@group(0) @binding(2) var<uniform> drunk: Drunk;

fn sample(coord: vec2<f32>) -> vec4<f32> {
    return textureSample(screen_texture, screen_sampler, coord);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let amplitude = mix(0.0, drunk.distortion_scale * 0.01, drunk.booze_power);
    let coord = in.uv;
    let time = drunk.time * drunk.time_scale * 0.5 + drunk.phase;

    var offset = vec2<f32>(
        (amplitude * 1.5) * sin(time * 1.5),
        (amplitude * 2.0) * cos(time * 1.5 - 0.2),
    );
    var tex1 = sample(coord + offset);

    if drunk.booze_power > 0.25 {
        offset = vec2<f32>(
            (amplitude * 2.0) * sin(time * 0.333 - 0.2),
            (amplitude * 2.0) * cos(time * 0.333),
        );
        tex1 = mix(tex1, sample(coord + offset), mix(0.0, 0.3, drunk.booze_power * 2.0 - 0.5));
    }

    offset = vec2<f32>(amplitude * sin(time * 1.0 + 0.1), amplitude * cos(time * 1.0));
    return mix(tex1, sample(coord + offset), mix(0.0, 0.5, drunk.booze_power));
}
