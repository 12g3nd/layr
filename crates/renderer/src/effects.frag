#version 300 es
precision highp float;
precision highp int;
uniform highp sampler2D source_plane, backdrop;
uniform highp sampler2D warp_field, warp_mask;
uniform vec2 warp_origin, warp_x, warp_y;
uniform float warp_step;
uniform vec4 adjustments;
uniform int operation, radius, mode;
uniform bool grayscale, present;
uniform float opacity;
out vec4 output_color;

// Every intermediate attachment stores straight RGBA8. Texel centers in these
// framebuffer passes use the engine's row order, including the top scanline.
vec4 source_at(ivec2 p) {
    return texelFetch(source_plane, clamp(p, ivec2(0), textureSize(source_plane, 0) - 1), 0);
}
vec3 byte_color(vec3 c) { return floor(clamp(c, 0., 1.) * 255. + .5) / 255.; }
float byte_value(float c) { return floor(clamp(c, 0., 1.) * 255. + .5) / 255.; }

vec2 displacement(ivec2 p) {
    ivec4 bytes = ivec4(texelFetch(warp_field, clamp(p, ivec2(0), textureSize(warp_field, 0)-1), 0) * 255. + .5);
    ivec2 signed_value = (bytes.rb + bytes.ga * 256 + 32768) % 65536 - 32768;
    return vec2(signed_value) / 32.;
}

vec4 associated(ivec2 p) {
    vec4 c = source_at(p);
    return vec4(c.rgb * c.a, c.a);
}

float coverage(ivec2 p) {
    return texelFetch(warp_mask, clamp(p, ivec2(0), textureSize(warp_mask, 0)-1), 0).r;
}

vec4 warp() {
    vec2 local = warp_origin + gl_FragCoord.x * warp_x + gl_FragCoord.y * warp_y;
    vec2 dims = vec2(textureSize(source_plane, 0));
    if (any(lessThan(local, vec2(0.))) || any(greaterThanEqual(local, dims))) return vec4(0.);
    vec2 grid = local / warp_step;
    ivec2 i = ivec2(floor(grid));
    vec2 f = fract(grid);
    ivec2 dx = ivec2(1,0), dy = ivec2(0,1);
    vec2 offset = mix(mix(displacement(i), displacement(i+dx), f.x),
                      mix(displacement(i+dy), displacement(i+dx+dy),f.x),f.y);
    vec2 displaced = local + offset;
    if (any(lessThan(displaced, vec2(0.))) || any(greaterThanEqual(displaced, dims))) return vec4(0.);
    vec2 sample_pos = clamp(displaced - .5, vec2(0.), dims-1.);
    i = ivec2(floor(sample_pos)); f = fract(sample_pos);
    vec4 s = mix(mix(associated(i),associated(i+dx),f.x),mix(associated(i+dy),associated(i+dx+dy),f.x),f.y);
    vec2 mask_pos = local - .5;
    i = ivec2(floor(mask_pos)); f = fract(mask_pos);
    float a = mix(mix(coverage(i),coverage(i+dx),f.x), mix(coverage(i+dy),coverage(i+dx+dy),f.x),f.y);
    return vec4(s.a > 0. ? byte_color(s.rgb/s.a) : vec3(0.), byte_value(byte_value(s.a)*byte_value(a)));
}

void main() {
    ivec2 p = ivec2(gl_FragCoord.xy);
    if (operation == 4) { output_color = warp(); return; }
    if (operation < 2) {
        ivec2 axis = operation == 0 ? ivec2(1, 0) : ivec2(0, 1);
        vec4 sum = vec4(0.);
        for (int i = -radius; i <= radius; ++i) {
            vec4 v = source_at(p + axis * i);
            sum += vec4(v.rgb * v.a, v.a);
        }
        output_color = vec4(sum.a > 0. ? byte_color(sum.rgb / sum.a) : vec3(0.),
                            byte_value(sum.a / float(2 * radius + 1)));
        return;
    }
    vec4 s = source_at(p);
    if (operation == 2) {
        vec3 c = s.rgb * exp2(adjustments.x);
        c += adjustments.w * vec3(.1, 0., -.1);
        c = (c - .5) * exp2(2. * adjustments.y) + .5;
        float luma = dot(c, vec3(.2126, .7152, .0722));
        s.rgb = byte_color(mix(vec3(luma), c, grayscale ? 0. : 1. + adjustments.z));
    }
    vec4 d = texelFetch(backdrop, min(p, textureSize(backdrop, 0) - 1), 0);
    s.a = byte_value(s.a * opacity);
    vec3 blend = s.rgb;
    if (mode == 1) blend = d.rgb * s.rgb;
    else if (mode == 2) blend = 1. - (1. - d.rgb) * (1. - s.rgb);
    else if (mode == 3)
        blend = mix(2. * d.rgb * s.rgb, 1. - 2. * (1. - d.rgb) * (1. - s.rgb), greaterThan(d.rgb, vec3(.5)));
    float alpha = s.a + d.a * (1. - s.a);
    vec3 associated = d.rgb * d.a * (1. - s.a) + s.rgb * s.a * (1. - d.a) + byte_color(blend) * s.a * d.a;
    vec3 rgb = alpha > 0. ? byte_color(associated / alpha) : vec3(0.);
    float a = byte_value(alpha);
    output_color = vec4(present ? byte_color(rgb * a) : rgb, a);
}
