//! The ways of lighting: those taken from Blender 4.5, and the staged ones (`staged`). The lamp values are the ones it starts with;
//! the forest is its `forest.exr`, summed up as nine colours.

pub const LIGHTING: &str = r"
uniform int lighting;           // see `avatar_lighting::Lighting::number`
uniform vec3 view_right;
uniform vec3 view_up;
uniform vec3 view_back;         // from the character towards the viewer
uniform vec3 lamp;
uniform mat4 lamp_view;
uniform float roughness;
uniform sampler2D lamp_depth;

// Solid view: four studio lamps, placed as seen by the viewer (workbench_world_light).
vec3 solid_light(vec3 own, vec3 up, vec3 view) {
    const vec3 to[4] = vec3[4](vec3(-0.3525, 0.1709, -0.9201), vec3(-0.4082, 0.3469, 0.8444),
                               vec3(0.5217, 0.8261, 0.2130), vec3(0.6245, -0.5621, -0.5423));
    const vec3 lit[4] = vec3[4](vec3(0.0331), vec3(0.5211, 0.5382, 0.5382),
                                vec3(0.0384, 0.0344, 0.0495), vec3(0.0908, 0.0821, 0.0723));
    const vec3 gleam[4] = vec3[4](vec3(0.2668), vec3(0.5990),
                                  vec3(0.1061, 0.1260, 0.1585), vec3(0.1065, 0.0848, 0.0661));
    const float wrap[4] = float[4](0.5266, 0.0, 0.4783, 0.2);
    float rough = roughness;
    vec3 n = vec3(dot(up, view_right), dot(up, view_up), dot(up, view_back));
    vec3 i = vec3(dot(view, view_right), dot(view, view_up), dot(view, view_back));
    vec3 r = -reflect(i, n);
    vec3 diffuse = vec3(0.0), specular = vec3(0.0);
    for (int k = 0; k < 4; k++) {
        float w = wrap[k], far = (w + 1.0) * (w + 1.0);
        diffuse += lit[k] * clamp((dot(to[k], n) + w) / far, 0.0, 1.0);
        float shininess = exp2(10.0 * (1.0 - rough) * (1.0 - w) + 1.0);
        float angle = clamp(dot(normalize(to[k] + i), n), 0.0, 1.0);
        float sharp = pow(angle, shininess) * clamp(dot(to[k], n), 0.0, 1.0)
                    * (shininess * 0.125 + 1.0);
        float soft = mix(w, 1.0, rough);
        float around = clamp((dot(to[k], r) + soft) / ((soft + 1.0) * (soft + 1.0)), 0.0, 1.0);
        specular += gleam[k] * mix(sharp, around, w * w);
    }
    float fresnel = exp2(-8.35 * clamp(dot(n, i), 0.0, 1.0)) * (1.0 - rough);
    return own * diffuse + specular * mix(vec3(0.05), vec3(1.0), fresnel);
}

// The forest's light on a surface facing `n`.
vec3 forest(vec3 n) {
    vec3 sum = vec3(2.68385, 2.74650, 2.88151) * 0.282095
             + vec3(1.26614, 1.43146, 1.75753) * 0.488603 * n.y
             + vec3(0.96473, 0.92137, 0.99127) * 0.488603 * n.z
             + vec3(0.84475, 0.70138, 0.50676) * 0.488603 * n.x
             + vec3(0.27173, 0.23511, 0.18882) * 1.092548 * n.x * n.y
             + vec3(0.40437, 0.40299, 0.47344) * 1.092548 * n.y * n.z
             + vec3(-0.09629, -0.10391, -0.12206) * 0.315392 * (3.0 * n.z * n.z - 1.0)
             + vec3(0.29321, 0.23631, 0.12988) * 1.092548 * n.x * n.z
             + vec3(0.10655, 0.03893, -0.11431) * 0.546274 * (n.x * n.x - n.y * n.y);
    return max(sum, vec3(0.0));
}

// The share of the lamp that reaches this place.
float unshaded(vec3 place, vec3 up) {
    vec4 p = lamp_view * vec4(place + up * 0.006, 1.0);
    vec3 q = p.xyz / p.w * 0.5 + 0.5;
    if (any(lessThan(q, vec3(0.0))) || any(greaterThan(q, vec3(1.0)))) return 1.0;
    vec2 texel = 1.0 / vec2(textureSize(lamp_depth, 0));
    float sum = 0.0;
    for (int x = -2; x <= 2; x++) {
        for (int y = -2; y <= 2; y++) {
            float near = texture(lamp_depth, q.xy + vec2(x, y) * texel * 1.5).r;
            sum += q.z - 0.0012 <= near ? 1.0 : 0.0;
        }
    }
    return sum / 25.0;
}

// Blender's AgX view transform (a close fit), giving linear light again.
vec3 agx(vec3 c) {
    const mat3 into = mat3(0.842479062253094, 0.0423282422610123, 0.0423756549057051,
                           0.0784335999999992, 0.878468636469772, 0.0784336,
                           0.0792237451477643, 0.0791661274605434, 0.879142973793104);
    const mat3 out_of = mat3(1.19687900512017, -0.0528968517574562, -0.0529716355144438,
                             -0.0980208811401368, 1.15190312639708, -0.0980434501171241,
                             -0.0990297440797205, -0.0989611768448433, 1.15107367264116);
    vec3 x = clamp(log2(max(into * c, vec3(1e-10))), -12.47393, 4.026069);
    x = (x + 12.47393) / 16.5;
    vec3 x2 = x * x, x4 = x2 * x2;
    x = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x
      + 0.4298 * x2 + 0.1191 * x - 0.00232;
    return pow(clamp(out_of * x, 0.0, 1.0), vec3(2.2));
}

// Bright parts keep their colour and folds: all three are turned down together.
vec3 held_in(vec3 c) {
    float top = max(c.r, max(c.g, c.b));
    float over = max(top - 0.75, 0.0);
    return c * ((min(top, 0.75) + 0.25 * over / (over + 0.25)) / max(top, 1e-4));
}

// A big soft lamp: light reaches `wrap` past the edge of the shadow.
float soft_lamp(vec3 n, vec3 to, float wrap) {
    return clamp((dot(n, normalize(to)) + wrap) / (1.0 + wrap), 0.0, 1.0);
}

// The light of portraits, films and cartoons. `lamp` stays in the room and casts shadows;
// the other lamps, in `n`, go around with the viewer: right, up, towards the viewer.
vec3 staged(vec3 own, vec3 up, vec3 view, vec3 place) {
    vec3 n = vec3(dot(up, view_right), dot(up, view_up), dot(up, view_back));
    float across = 1.0 - clamp(dot(up, view), 0.0, 1.0);
    float edge = across * across * across;
    float sky = n.y * 0.5 + 0.5;
    float grey = dot(own, vec3(0.2126, 0.7152, 0.0722));
    if (lighting == 7) {        // Rim
        float behind = 0.3 + 0.7 * smoothstep(0.1, 0.9, abs(n.x) + max(n.y, 0.0) * 0.5);
        float glow = across * across * behind;
        return held_in(own * (0.07 + 1.6 * glow) + vec3(0.30, 0.34, 0.40) * edge * behind);
    }
    if (lighting == 10) {       // Neon
        vec3 lit = vec3(1.10, 0.10, 0.62) * soft_lamp(n, vec3(-0.9, 0.15, 0.4), 0.25)
                 + vec3(0.06, 0.55, 1.15) * soft_lamp(n, vec3(0.9, 0.15, 0.4), 0.25)
                 + vec3(0.07, 0.05, 0.12);
        return held_in((own * 0.85 + 0.08) * lit + 0.18 * edge * lit);
    }
    if (lighting == 12) {       // Toon
        float lit = dot(n, normalize(vec3(-0.35, 0.55, 0.75)));
        float steps = 0.5 + 0.25 * smoothstep(0.08, 0.11, lit) + 0.27 * smoothstep(0.5, 0.53, lit);
        vec3 seen = own * mix(vec3(0.80, 0.84, 1.05), vec3(1.0), steps) * steps;
        return seen * mix(1.0, 0.25, smoothstep(0.76, 0.82, across));
    }
    if (lighting == 13) {       // Clay
        vec3 clay = vec3(0.52, 0.29, 0.20);
        float key = soft_lamp(n, vec3(-0.5, 0.65, 0.6), 0.15);
        float fill = soft_lamp(n, vec3(0.8, 0.1, 0.4), 0.4);
        return held_in(clay * (0.95 * key * key + 0.22 * fill + 0.10 * sky) + 0.06 * edge);
    }
    float sun = max(dot(up, lamp), 0.0) * unshaded(place, up);
    if (lighting == 6)          // Rembrandt
        return held_in(own * (vec3(1.20, 1.02, 0.82) * sun + vec3(0.085, 0.065, 0.055)));
    if (lighting == 8)          // Sunset
        return held_in(own * (vec3(1.45, 0.80, 0.38) * sun + vec3(0.17, 0.16, 0.27) * sky + 0.05)
                       + vec3(0.30, 0.13, 0.04) * edge);
    if (lighting == 9)          // Moonlight
        return held_in(mix(vec3(grey), own, 0.55) * (vec3(0.42, 0.56, 0.92) * sun
                       + vec3(0.045, 0.065, 0.14)) + vec3(0.03, 0.05, 0.10) * edge);
    if (lighting == 11)         // Noir
        return held_in(vec3(grey * (1.45 * sun + 0.025) + 0.10 * edge));
    // Studio
    float fill = soft_lamp(n, vec3(-0.8, 0.1, 0.6), 0.5);
    float back = smoothstep(0.0, 0.7, 0.5 * n.y - n.x) * edge;
    return held_in(own * (vec3(0.92, 0.89, 0.85) * sun + vec3(0.30, 0.32, 0.36) * fill + 0.10)
                   + 0.35 * back);
}

// `own` is the painted colour, linear.
vec3 as_in_blender(vec3 own, vec3 up, vec3 view, vec3 place) {
    if (lighting == 1) return own;
    if (lighting == 2) return solid_light(own, up, view);
    vec3 half_dir = normalize(lamp + view);
    float gloss = 1.0 - roughness;
    float shine = pow(max(dot(up, half_dir), 0.0), exp2(8.0 * gloss + 1.0));
    if (lighting > 4) return staged(own, up, view, place);
    if (lighting == 3) return agx(own * forest(up) + 0.04 * gloss * forest(reflect(-view, up)));
    // 1000 W at Blender's distance, and its grey world.
    float falls = max(dot(up, lamp), 0.0) * unshaded(place, up);
    return agx(own * (0.64 * falls + 0.0509) + 0.12 * gloss * shine * falls);
}
";
