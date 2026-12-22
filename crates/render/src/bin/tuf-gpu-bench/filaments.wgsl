struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) frame: u32,
}

@vertex fn vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) frame: u32) -> Vertex {
    let corners = array(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return Vertex(vec4f(corners[i], 0, 1), frame);
}

@fragment fn shade(in: Vertex) -> @location(0) vec4f {
    let uv = (in.position.xy - vec2f(640, 360)) / 360.0;
    let phase = f32(in.frame % 1024u) * 0.006135923;
    let dir = normalize(vec3f(uv, 1.8));
    var ray = vec3f(0.0, 0.0, phase);
    var light = vec3f(0.0);
    for (var i = 0; i < 96; i++) {
        let warp = sin(ray.yzx * 3.0 + phase) * cos(ray.zxy * 2.0 - phase);
        let field = sin(ray * 5.0 + 1.4 * warp);
        let density = 0.0007 / (0.014 + abs(dot(field, field.yzx)));
        light += density * (0.55 + 0.45 * field);
        ray += 0.043 * dir + 0.003 * warp;
    }
    return vec4f(1.0 - exp(-light * vec3f(2.0, 2.8, 3.6)), f32(in.frame % 256u) / 255.0);
}
