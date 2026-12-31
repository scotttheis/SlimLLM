//! The GPU programs for the character. GLSL 330, which Windows, Linux and a Mac all take.

use crate::avatar_shader_light::LIGHTING;

const VERSION: &str = "#version 330 core\n";

/// Moving pictures, shared by both stages: turned around the middle, then slid.
const MOTION: &str = r"
uniform sampler2D motion_mask;
uniform vec4 motion_mask_move;
uniform vec3 motion;   // slid across, slid down, turned

vec2 put(vec2 uv, vec4 move) { return uv * move.zw + move.xy; }

vec2 moved(vec2 uv) {
    if (motion == vec3(0.0)) return uv;
    vec3 by = motion * textureLod(motion_mask, put(uv, motion_mask_move), 0.0).b;
    float c = cos(by.z), s = sin(by.z);
    return mat2(c, -s, s, c) * (uv - 0.5) + 0.5 + by.xy;
}
";

/// Places the points: the bones' matrices are in a picture, one row for each bone. With an
/// `outline` the figure is made that much fatter, and only its far side is drawn.
const BODY_VERTEX: &str = r"
layout(location = 0) in vec3 point;
layout(location = 1) in vec3 normal;
layout(location = 2) in vec2 uv;
layout(location = 3) in vec4 joints;
layout(location = 4) in vec4 weights;
layout(location = 5) in vec2 reddens;
// Skin that smooths itself (`slimllm_avatar::Held`): six bones, the first four in `joints`.
layout(location = 6) in vec4 shares[6];
layout(location = 12) in vec2 more_joints;
uniform bool supple;
uniform vec3 red;               // cheeks, whole face
uniform sampler2D bones;
uniform int first_bone;
uniform mat4 camera;
uniform float outline;          // metres, or parts of the picture's height
uniform bool outline_on_screen;
uniform float span;             // height of what is seen one metre away
uniform float pixel;            // height of a pixel, one metre away
uniform sampler2D outline_picture;
uniform vec4 outline_move;
out vec3 facing;
out vec3 at;
out vec2 place;
out float blood;

mat4 bone(float joint) {
    int row = first_bone + int(joint + 0.5);
    return mat4(
        texelFetch(bones, ivec2(0, row), 0),
        texelFetch(bones, ivec2(1, row), 0),
        texelFetch(bones, ivec2(2, row), 0),
        texelFetch(bones, ivec2(3, row), 0));
}

void main() {
    mat4 held;
    vec4 world;
    if (supple) {
        held = mat4(0.0);
        vec4 smoothed = vec4(0.0);
        vec3 rest = vec3(0.0);
        for (int i = 0; i < 6; i++) {
            if (shares[i].w <= 0.0) continue;
            mat4 one = bone(i < 4 ? joints[i] : more_joints[i - 4]);
            held += shares[i].w * one;
            smoothed += one * shares[i];
            rest += shares[i].xyz;
        }
        world = vec4(smoothed.xyz + mat3(held) * (point - rest), 1.0);
    } else {
        held = weights.x * bone(joints.x) + weights.y * bone(joints.y)
             + weights.z * bone(joints.z) + weights.w * bone(joints.w);
        world = held * vec4(point, 1.0);
    }
    facing = mat3(held) * normal;
    place = uv;
    blood = max(red.x * reddens.x, red.y * reddens.y);
    if (outline > 0.0) {
        float away = (camera * world).w;
        float wide = outline_on_screen ? outline * away * span : outline;
        // A line thinner than a pixel breaks up into dots.
        wide = max(wide, 0.8 * away * pixel);
        wide *= textureLod(outline_picture, put(moved(uv), outline_move), 0.0).g;
        world.xyz += facing / max(length(facing), 1e-6) * wide;
    }
    at = world.xyz;
    gl_Position = camera * world;
    // Behind the surface where the two touch.
    if (outline > 0.0) gl_Position.z += 1e-6 * gl_Position.w;
}
";

/// Worked out in linear light, written as sRGB. The anime part is MToon 1.0 as its
/// specification has it.
const BODY_FRAGMENT: &str = r"
in vec3 facing;
in vec3 at;
in vec2 place;
in float blood;
uniform sampler2D color_picture;
uniform sampler2D glow_picture;
uniform sampler2D detail_picture;
uniform sampler2D shade_picture;
uniform sampler2D shift_picture;
uniform sampler2D matcap_picture;
uniform sampler2D rim_picture;
uniform vec4 color_move;
uniform vec4 glow_move;
uniform vec4 detail_move;
uniform vec4 shade_move;
uniform vec4 shift_move;
uniform vec4 rim_move;
uniform vec4 color;
uniform vec3 glow;
uniform float detail;           // 0 without a normal map
uniform int kind;               // 0 soft, 1 unlit, 2 anime
uniform int solid;              // 0 see-through, 1 solid, 2 cut out at `cutoff`
uniform float cutoff;
uniform vec3 eye;
uniform vec3 light;             // from the character towards it
uniform vec3 light_color;
uniform vec3 shade;
uniform vec3 shift;             // of the edge, of its picture, and how hard the edge is
uniform vec3 matcap;
uniform vec3 rim;
uniform vec3 rim_shape;         // power, lift, how much it follows the light
uniform float outline;
uniform vec4 outline_color;     // and how much it follows the surface
out vec4 result;

vec3 to_srgb(vec3 c) {
    c = clamp(c, 0.0, 1.0);
    return mix(12.92 * c, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, step(0.0031308, c));
}

// The file has no tangents for us, so they come from how the picture lies on the screen.
vec3 with_detail(vec3 up, vec2 uv, float side) {
    vec3 far_x = dFdx(at), far_y = dFdy(at);
    vec2 uv_x = dFdx(uv), uv_y = dFdy(uv);
    vec3 across = cross(far_y, up), along = cross(up, far_x);
    vec3 t = across * uv_x.x + along * uv_y.x;
    vec3 b = across * uv_x.y + along * uv_y.y;
    float size = max(dot(t, t), dot(b, b));
    if (size <= 0.0) return up;
    vec3 bump = texture(detail_picture, uv).xyz * 2.0 - 1.0;
    // Green points up in the picture, and v points down.
    bump.xy *= vec2(detail, -detail) * side * inversesqrt(size);
    vec3 turned = t * bump.x + b * bump.y + up * bump.z;
    return dot(turned, turned) > 0.0 ? normalize(turned) : up;
}

// A real surface: a main light, a weaker one from the sky, and a soft sheen. Skin, hair and
// cloth let light through, so their shadows get richer in colour, not grey. The lit side
// stays at the painted colour: anything brighter, or a white sheen, washes it out.
vec3 real(vec3 own, vec3 up, float falls) {
    vec3 view = normalize(eye - at);
    float lit = smoothstep(-0.35, 1.0, falls);
    vec3 deep = pow(max(own, vec3(0.0)), vec3(1.0, 1.14, 1.18));
    vec3 seen = mix(deep * vec3(0.34, 0.27, 0.28), own * vec3(1.03, 1.0, 0.98), lit);
    seen += own * vec3(0.02, 0.025, 0.035) * (up.y * 0.5 + 0.5);
    float across = 1.0 - clamp(dot(up, view), 0.0, 1.0);
    seen *= 1.0 - 0.25 * across * across;
    float shine = pow(max(dot(up, normalize(light + view)), 0.0), 28.0);
    seen += (0.004 + 0.025 * own) * shine * lit;
    float grey = dot(seen, vec3(0.2126, 0.7152, 0.0722));
    seen = max(mix(vec3(grey), seen, 1.14), vec3(0.0));
    // Bright cloth keeps its folds, and its colour: all three are turned down together.
    float top = max(seen.r, max(seen.g, seen.b));
    float over = max(top - 0.75, 0.0);
    return seen * ((min(top, 0.75) + 0.25 * over / (over + 0.25)) / max(top, 1e-4));
}

void main() {
    vec2 uv = moved(place);
    vec4 base = color * texture(color_picture, put(uv, color_move));
    base.rgb *= mix(vec3(1.0), vec3(1.06, 0.4, 0.42), clamp(blood, 0.0, 1.0));
    float alpha = base.a;
    if (solid == 1) alpha = 1.0;
    // The share of the pixel inside the cut, so cut edges are smooth too.
    if (solid == 2) alpha = clamp((alpha - cutoff) / max(fwidth(alpha), 1e-4) + 0.5, 0.0, 1.0);
    if (alpha < 1.0 / 512.0) discard;

    float size = length(facing);
    vec3 up = size > 0.0 ? facing / size : vec3(0.0, 1.0, 0.0);
    // An outline is the far side of a bigger figure, lit like the near side.
    float side = gl_FrontFacing || outline > 0.0 ? 1.0 : -1.0;
    up *= side;
    if (detail > 0.0) up = with_detail(up, put(uv, detail_move), side);

    vec3 seen = base.rgb;
    float falls = dot(up, light);
    if (lighting > 0 && kind != 1) {
        seen = as_in_blender(base.rgb, up, normalize(eye - at), at);
    } else if (kind == 0) {
        seen = real(base.rgb, up, falls) * light_color;
    } else if (kind == 2) {
        vec3 dark = shade * texture(shade_picture, put(uv, shade_move)).rgb;
        float lit = falls + shift.x + shift.y * texture(shift_picture, put(uv, shift_move)).r;
        float soft = max(1.0 - shift.z, 1e-4);
        lit = clamp((lit + soft) / (2.0 * soft), 0.0, 1.0);
        seen = mix(dark, base.rgb, lit) * light_color;

        vec3 view = normalize(eye - at);
        vec3 x = normalize(vec3(view.z, 0.0, -view.x));
        vec3 y = cross(view, x);
        vec2 ball = vec2(dot(x, up), -dot(y, up)) * 0.495 + 0.5;
        vec3 edge = matcap * texture(matcap_picture, ball).rgb;
        float near_edge = clamp(1.0 - dot(up, view) + rim_shape.y, 0.0, 1.0);
        edge += rim * pow(near_edge, max(rim_shape.x, 1e-5));
        edge *= texture(rim_picture, put(uv, rim_move)).rgb;
        seen += edge * mix(vec3(1.0), light_color, rim_shape.z);
    }
    seen += glow * texture(glow_picture, put(uv, glow_move)).rgb;
    if (outline > 0.0) seen = outline_color.rgb * mix(vec3(1.0), seen, outline_color.a);
    // A cut-out's alpha only chooses how much of the pixel is covered.
    result = vec4(to_srgb(seen) * (solid == 0 ? alpha : 1.0), alpha);
}
";

pub fn body_vertex() -> String {
    [VERSION, MOTION, BODY_VERTEX].concat()
}

pub fn body_fragment() -> String {
    [VERSION, MOTION, LIGHTING, BODY_FRAGMENT].concat()
}

/// One triangle that covers everything.
pub const COVER_VERTEX: &str = r"#version 330 core
out vec2 place;
void main() {
    vec2 corner = vec2(float((gl_VertexID & 1) << 2), float((gl_VertexID & 2) << 1));
    place = corner * 0.5;
    gl_Position = vec4(corner - 1.0, 0.0, 1.0);
}
";

/// A soft glow behind the character that ends in the window's own colour.
pub const BACK_FRAGMENT: &str = r"#version 330 core
in vec2 place;
uniform vec3 edge;
uniform vec3 middle;
uniform int pictures;
uniform sampler2D first;
uniform sampler2D second;
uniform vec4 first_box;
uniform vec4 second_box;
uniform float came;
out vec4 result;
vec3 shown(sampler2D picture, vec4 box, vec3 under) {
    // The picture's top row is first.
    vec2 at = (vec2(place.x, 1.0 - place.y) - 0.5) * box.xy + 0.5 + box.zw;
    vec4 found = texture(picture, at);
    return mix(under, found.rgb, found.a);
}
void main() {
    float away = length((place - vec2(0.5, 0.52)) / vec2(0.5, 0.48));
    vec3 color = mix(middle, edge, smoothstep(0.0, 1.0, away));
    // Less than one step of colour, or the glow shows rings.
    float grain = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    color += (grain - 0.5) / 255.0;
    if (pictures == 1) color = shown(first, first_box, color);
    if (pictures == 2) color = mix(shown(first, first_box, color), shown(second, second_box, color), came);
    result = vec4(color, 1.0);
}
";

/// Puts the finished picture in the window.
pub const SHOW_FRAGMENT: &str = r"#version 330 core
in vec2 place;
uniform sampler2D picture;
out vec4 result;
void main() { result = vec4(texture(picture, place).rgb, 1.0); }
";
