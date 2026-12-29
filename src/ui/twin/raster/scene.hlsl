// Rust computes each rotor's sin and cos once per frame.
struct Spin {
    float4 centerSin;
    float4 axisDelta;
};
cbuffer Camera : register(b0) {
    float4 horizontal, vertical, eye; // eye.w = PCB inspection light
    float4 projection; // centre in pixels, scale, eye distance
    float4 canvas;     // raster size, samples per axis, selected part
    float4 mode;       // perspective, part separation, ground opacity, reserved
    float4 viewport;   // logical size, zoom, highlight strength
    float4 delta[16]; // translation and hidden flag, shared with the CPU renderer
    Spin spins[11];
    float4 tints[14];
};

struct Vertex {
    float3 position : POSITION;
    float3 normal : NORMAL;
    uint color : COLOR;
    uint part : PART;
    uint rotor : ROTOR;
    uint zoneOrWire : ZONE;
};
struct Fragment {
    float4 position : SV_Position;
    float3 local : TEXCOORD;
    noperspective float4 color : COLOR;
    nointerpolation uint wire : TEXCOORD1;
};

float3 rotateBlade(float3 v, Spin s) {
    float3 axis = s.axisDelta.xyz;
    return v + cross(axis, v) * s.centerSin.w + (v - axis * dot(axis, v)) * s.axisDelta.w;
}

Fragment geometry(Vertex v) {
    Fragment f;
    if (v.rotor) {
        Spin s = spins[v.rotor - 1];
        v.position = s.centerSin.xyz + rotateBlade(v.position - s.centerSin.xyz, s);
        v.normal = rotateBlade(v.normal, s);
    }
    float3 p = v.position + delta[v.part].xyz;
    float z = dot(p, eye.xyz) / projection.w;
    float w = 1 - mode.x * z;
    float2 origin = (2 * projection.xy / canvas.xy - 1) * float2(1, -1);
    float2 xy = float2(dot(p, horizontal.xyz), dot(p, vertical.xyz));
    f.position = float4(origin * w + xy * (2 * projection.z / canvas.xy),
                        0.5 * (1 + (1 - mode.x) * z), w);
    if (delta[v.part].w) f.position = float4(-2, -2, 0, 1);
    f.local = v.position;

    uint a = v.color >> 24;
    float3 rgb = float3(v.color >> 16 & 255, v.color >> 8 & 255, v.color & 255);
    if (a == 0) {
        float3 n = v.normal;
        if (dot(n, eye.xyz * projection.w - p * mode.x) < 0) n = -n;
        float key = max(0, dot(n, float3(-0.4, 0.75, 0.52)));
        float side = max(0, dot(n, float3(0.73, 0.38, -0.55)));
        float rim = saturate(1 - abs(dot(n, eye.xyz)));
        float facing = abs(dot(n, eye.xyz));
        float fill = (0.31 - 0.18 * n.z) * eye.w * facing * facing * facing;
        // A broad studio reflection follows the normals on rolled edges,
        // tubing and impellers. Avoid clipping the whites into a flat band.
        float spec = saturate(dot(n, normalize(eye.xyz + float3(-0.4, 0.75, 0.52))));
        spec *= spec; spec *= spec; spec *= spec; spec *= spec;
        float3 lit = rgb * (0.48 + 0.87 * key + 0.17 * side + fill + float3(0.028, 0.046, 0.052))
                    + rim * rim * rim * float3(22, 28, 31) + spec * float3(14, 16, 17);
        float3 peak = max(0, lit - 219);
        rgb = min(219, lit) + peak * 36 / (36 + peak);
    }
    f.wire = v.zoneOrWire > 255u ? v.zoneOrWire : 0;
    uint zone = f.wire ? 0 : v.zoneOrWire;
    float4 tint = zone ? tints[zone - 1] : 0.0;
    if (tint.w && !a) {
        float amount = (zone >= 3 ? 78 : 22) + rgb.g * (68.0 / 255) + (v.part == (uint)canvas.w ? 35 * viewport.w : 0);
        rgb = lerp(rgb, tint.rgb, amount / 256);
    }
    else if (v.part == (uint)canvas.w) rgb = lerp(rgb, float3(0, 212, 180), viewport.w * 100.0 / 256);
    else if (canvas.w && !a) rgb = lerp(rgb, float3(193, 207, 214), viewport.w * 67.0 / 256);
    // Opaque pixels store a part ID in alpha. Glass only writes RGB.
    f.color = float4(rgb, (a == 0 || a == 255) ? v.part : a) / 255;
    return f;
}

// Integral of a periodic wire cross-section. Differencing the endpoints
// gives fractional area even when a tilted pixel spans several 8 mm cells.
float2 wireIntegral(float2 t, float duty) {
    return floor(t) * duty + min(frac(t), duty);
}

float4 surface(Fragment f) : SV_Target {
    float3 c = f.color.rgb;
    // Keep the same metal finish when a drag starts and ends.
    float strength = smoothstep(55, 85, c.g * 255) * (1 - smoothstep(226, 254, c.g * 255));
    if (strength > 0) {
        float key = dot(f.local, float3(1, 0.31, 0.32)) * 0.006;
        float2 stripes = saturate(1 - abs(key + float2(0.52, -0.63)) * float2(1.5, 5));
        float white = dot(stripes * stripes, float2(79, 71)) * (c.g * 255 / 180);
        c = lerp(c, float3(245, 254, 255) / 255, strength * white / 256);
        float shade = clamp((120 - f.local.z) * 0.22 + (240 - f.local.y) * 0.039, 0, 64);
        c = lerp(c, float3(15, 35, 49) / 255, strength * shade / 256);
    }
    [branch] if (f.wire != 0) {
        bool roof = abs(f.local.y - 240) < 1;
        float2 uv = roof ? f.local.xz : float2(f.local.z, f.local.y - 29);
        float duty = (roof ? 1.26 : 1.10) / 8;
        float2 t = uv / 8 + duty * 0.5;
        float2 span = max(fwidth(t), 0.0001);
        float2 area = saturate((wireIntegral(t + span * 0.5, duty)
                              - wireIntegral(t - span * 0.5, duty)) / span);
        // No extra wire along the border where the panel meets the frame.
        float2 last = roof ? float2(17, 12) : float2(12, 25);
        area *= saturate((last + 0.5 - abs(uv / 8)) / span + 0.5);
        float2 opacity = area * ((f.wire >> 24) / 255.0);
        float a = 1 - (1 - opacity.x) * (1 - opacity.y);
        float3 wire = float3(f.wire >> 16 & 255, f.wire >> 8 & 255, f.wire & 255) / 255;
        float total = a + f.color.a * (1 - a);
        return float4(lerp(c, wire, a / total), total);
    }
    return float4(c, f.color.a);
}

// One full-screen triangle, with no vertex buffer fetches.
float4 screen(uint i : SV_VertexID) : SV_Position {
    return float4(i == 1u ? 3 : -1, i == 2u ? 3 : -1, 0, 1);
}

float4 studio(float4 pos : SV_Position) : SV_Target {
    float2 px = floor(pos.xy);
    float2 xy = px * viewport.xy / canvas.xy;
    float2 d = (px - projection.xy) * viewport.xy / canvas.xy;
    float2 r = d / float2(481, 412);
    float3 c = lerp(255, float3(227, 242, 241), saturate(1 - dot(r, r)) * (220.0 / 256));
    if (xy.y < 460) {
        float2 points = abs(frac((xy + float2(16, 0)) / 32) * 32 - 16);
        if (max(points.x, points.y) < 0.94) c = lerp(c, float3(122, 171, 169), 68.0 / 256);
    } else {
        float t = (xy.y - 460) / (viewport.y - 460);
        float2 grid = float2(d.x / (22 + 70 * t), 38 / (1 + 2.8 * t));
        float2 dist = abs(grid - round(grid));
        float strength = max(0, 0.029 - min(dist.x, dist.y * 0.5)) * 1700 * t * (1-t) * 3;
        c = lerp(c, float3(130, 173, 169), strength / 256);
    }
    if (mode.z) {
        float2 g = (d / viewport.z - float2(0, 267 - mode.y * 18)) / float2(258, 45);
        float shadow = saturate(1 - dot(g, g));
        c = lerp(c, float3(75, 114, 121), shadow * shadow * mode.z * (117.0 / 256));
    }
    return float4(c / 255, 0);
}

Texture2D<float4> colors : register(t0);
Texture2D<float> depths : register(t1);

float3 shaded(int2 p, int ss) {
    float4 c = colors[p];
    if (c.a == 0) return c.rgb;
    int r = max(2, (int)(canvas.y / 200.0));
    if (any(p < 2*r) || any(p + 2*r >= canvas.xy)) return c.rgb;
    int2 offsets[4] = { int2(1,0), int2(0,1), int2(2,2), int2(-2,2) };
    float z = depths[p];
    float shade = 0;
    [unroll] for (int i = 0; i < 4; ++i) {
        int2 o = offsets[i] * r;
        float2 d = 2 * (float2(depths[p-o], depths[p+o]) - z);
        // Gradual depth rejection prevents a dark pixel popping in and
        // out as a blade passes over a fin or the user rotates the case.
        float2 contact = saturate((d - 0.0018) * 340) * saturate((0.065 - d) * 46);
        shade += 19 * (contact.x + contact.y);
    }
    if (round(c.a * 255) == canvas.w) {
        int2 x = int2(ss, 0), y = int2(0, ss);
        if (any(float4(colors[p-x].a, colors[p+x].a, colors[p-y].a, colors[p+y].a) != c.a))
            return lerp(c.rgb, float3(0, 167, 142) / 255, viewport.w);
    }
    return lerp(c.rgb, float3(15, 35, 49) / 255, shade / 256);
}

// A narrow reconstruction filter extends one subpixel beyond the central
// 2x2 footprint. Only sample the outer ring in colour, keeping contact
// shadows local. Four inner weights of 3/16 and eight outer weights of
// 1/32 sum to one. Flat regions and the native GDI text stay sharp.
float3 resolveColor(int2 p, int ss) {
    float3 c = shaded(p, ss);
    if (ss == 2) {
        c += shaded(p + int2(1,0), ss);
        c += shaded(p + int2(0,1), ss);
        c += shaded(p + int2(1,1), ss);
        c *= 0.25;
    }
    if (all(p >= 1) && all(p + ss < canvas.xy)) {
        if (ss == 2) {
            float3 center = colors[p].rgb + colors[p + int2(1,0)].rgb
                          + colors[p + int2(0,1)].rgb + colors[p + int2(1,1)].rgb;
            float3 ring = colors[p + int2(-1,0)].rgb + colors[p + int2(-1,1)].rgb
                        + colors[p + int2(2,0)].rgb + colors[p + int2(2,1)].rgb
                        + colors[p + int2(0,-1)].rgb + colors[p + int2(1,-1)].rgb
                        + colors[p + int2(0,2)].rgb + colors[p + int2(1,2)].rgb;
            c += (ring - 2 * center) * (1.0 / 32);
        } else {
            // Native-resolution fallback for very large windows or limited VRAM.
            float3 laplacian = colors[p + int2(-1,0)].rgb + colors[p + int2(1,0)].rgb
                             + colors[p + int2(0,-1)].rgb + colors[p + int2(0,1)].rgb
                             - 4 * colors[p].rgb;
            c += laplacian * (1.0 / 12);
        }
    }
    return c;
}

// Exactly one depth and ID sample feeds both LED projection and picking.
// Averaging either value across silhouettes would invent hits.
uint resolve(float4 pos : SV_Position) : SV_Target {
    int ss = (int)canvas.z;
    int2 p = int2(pos.xy) * ss;
    float3 c = resolveColor(p, ss);
    uint4 b = (uint4)round(saturate(float4(c, colors[p].a)) * 255);
    // Only the front of the LED strip needs depth on the host. Encode a
    // plane flag with the picking ID instead of reading a second 32-bit image.
    if (b.a == 11u) {
        float2 uv = (p + 0.5 - projection.xy) * float2(1, -1) / projection.z;
        float z = depths[p] * 2 - 1;
        float localZ = (dot(uv, float2(horizontal.z, vertical.z)) + eye.z*z*projection.w)
                     / (1 + mode.x*z) - delta[11].z;
        if (abs(localZ - 111.8) <= 0.18) b.a |= 16u;
    }
    return (b.a << 24) | (b.r << 16) | (b.g << 8) | b.b;
}
