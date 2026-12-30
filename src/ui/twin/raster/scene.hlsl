// Rust computes each rotor's sin and cos once per frame.
struct Spin {
    float4 centerSin;
    float4 axisDelta;
};
cbuffer Camera : register(b0) {
    float4 horizontal, vertical, eye; // eye.w = PCB inspection light
    float4 projection; // centre in pixels, scale, eye distance
    float4 canvas;     // raster size, samples per axis, selected part
    float4 mode;       // perspective, part separation, ground opacity, quality (eco=0, high=2)
    float4 viewport;   // logical size, zoom, highlight strength
    float4 delta[16]; // translation and hidden flag, shared with the CPU renderer
    Spin spins[11];
    float4 tints[14];
};

struct Vertex {
    float3 position : POSITION;
    float3 normal : NORMAL;
    uint color : COLOR;
    uint material : SURFACE;
    uint rotor : ROTOR;
    uint zoneOrWire : ZONE;
};
struct Fragment {
    float4 position : SV_Position;
    float3 local : TEXCOORD;
    noperspective float4 color : COLOR;
    nointerpolation uint wire : TEXCOORD1;
    nointerpolation float gloss : TEXCOORD2;
};

float3 rotateBlade(float3 v, Spin s) {
    float3 axis = s.axisDelta.xyz;
    return v + cross(axis, v) * s.centerSin.w + (v - axis * dot(axis, v)) * s.axisDelta.w;
}

// Octahedral HDR studio maps. The last layer is irradiance / pi.
// Sample texel centres over [0, 47] to avoid bleeding between layers.
Texture2D<float4> probe : register(t2);
SamplerState linearClamp : register(s0);
float3 environment(float3 d, uint layer) {
    float2 st = d.xy / dot(abs(d), 1.0.xxx);
    if (d.z < 0)
        st = (1 - abs(st.yx)) * float2(st.x < 0 ? -1 : 1, st.y < 0 ? -1 : 1);
    float2 uv = (st * 0.5 + 0.5) * 47 + float2(0.5, 0.5 + layer * 48);
    return probe.SampleLevel(linearClamp, uv / float2(48,288), 0).rgb * 6;
}

float3 illuminate(float3 rgb, float3 n, float3 view, float metal, uint layer) {
    float ndv = saturate(dot(n, view));
    float3 irradiance = environment(n, 5);
    float3 reflection = environment(2 * ndv * n - view, layer);
    float nl = saturate(dot(n, float3(-0.40,0.75,0.52)));
    float3 fill = irradiance * 0.78 + 0.17 + 0.44 * nl
                + eye.w * ndv * ndv * (0.22 - 0.12 * n.z);
    // Approximate gamma 2 transfer and roughness-aware Schlick Fresnel.
    float3 base = (rgb / 255) * (rgb / 255);
    float rough = 0.18 + 0.16 * layer;
    float3 f0 = lerp(0.04, base, metal);
    float grazing = 1 - ndv;
    float g2 = grazing * grazing;
    float3 spec = f0 + max(0, 1 - rough - f0) * g2 * g2 * grazing;
    float3 lit = base * fill * (1 - spec) * (1 - metal)
               + spec * reflection * ((1 - 0.46 * rough) * (0.44 + 0.56 * metal));
    // White enamel should retain gradations under the softbox.
    float3 high = max(0, lit - 0.78);
    return 255 * sqrt(min(lit, 0.78) + high * 0.22 / (0.22 + high));
}

Fragment geometry(Vertex v) {
    uint part = v.material & 255;
    float metal = ((v.material >> 8) & 255) / 255.0;
    uint layer = (v.material >> 16) & 255;
    float heat = (v.material >> 24) / 255.0;
    Fragment f;
    if (v.rotor) {
        Spin s = spins[v.rotor - 1];
        v.position = s.centerSin.xyz + rotateBlade(v.position - s.centerSin.xyz, s);
        v.normal = rotateBlade(v.normal, s);
    }
    float3 p = v.position + delta[part].xyz;
    float z = dot(p, eye.xyz) / projection.w;
    float w = 1 - mode.x * z;
    float2 origin = (2 * projection.xy / canvas.xy - 1) * float2(1, -1);
    float2 xy = float2(dot(p, horizontal.xyz), dot(p, vertical.xyz));
    f.position = float4(origin * w + xy * (2 * projection.z / canvas.xy),
                        0.5 * (1 + (1 - mode.x) * z), w);
    if (delta[part].w) f.position = float4(-2, -2, 0, 1);
    f.local = v.position;

    uint a = v.color >> 24;
    float3 rgb = float3(v.color >> 16 & 255, v.color >> 8 & 255, v.color & 255);
    f.gloss = a ? 0 : metal * (1 - layer * 0.16);
    if (a == 0) {
        float3 view = normalize(eye.xyz * projection.w - p * mode.x);
        float3 n = dot(v.normal, view) < 0 ? -v.normal : v.normal;
        rgb = illuminate(rgb, n, view, metal, layer);
    }
    if (v.color == 0x0bb7d8deu) {
        // Front glass alone. Wire mesh remains a separate coverage integral.
        f.gloss = -1;
    }
    f.wire = v.zoneOrWire > 255u ? v.zoneOrWire : 0;
    uint zone = f.wire ? 0 : v.zoneOrWire;
    float4 tint = zone ? tints[zone - 1] : 0.0;
    if (tint.w && !a && heat > 0) {
        rgb = lerp(rgb, tint.rgb, heat * (0.73 + rgb.g / 765));
    }
    else if (part == (uint)canvas.w) rgb = lerp(rgb, float3(0, 212, 180), viewport.w * 100.0 / 256);
    else if (canvas.w && !a) rgb = lerp(rgb, float3(193, 207, 214), viewport.w * 67.0 / 256);
    // Opaque pixels store a part ID in alpha. Glass only writes RGB.
    f.color = float4(rgb, (a == 0 || a == 255) ? part : a) / 255;
    return f;
}

// Integral of a periodic wire cross-section. Differencing the endpoints
// gives fractional area even when a tilted pixel spans several 8 mm cells.
float2 wireIntegral(float2 t, float duty) {
    return floor(t) * duty + min(frac(t), duty);
}

float4 surface(Fragment f) : SV_Target {
    float3 c = f.color.rgb;
    if (f.gloss < 0) {
        // A continuous reflection across both triangles of the pane.
        // A straight-on look through the window stays almost clear, while
        // grazing angles pick up the reflected strip light and bevel.
        float3 v = normalize(eye.xyz * projection.w -
                             (f.local + delta[1].xyz) * mode.x);
        float q = saturate(1 - abs(v.z));
        float rim = q*q*q*q*q;
        float slant = (f.local.x+22) - 0.34*(f.local.y-29) + 236*eye.x + 48*eye.y;
        float beam = 1 - smoothstep(4, 62, abs(slant));
        beam += 0.42*(1 - smoothstep(0, 10, abs(slant+69)));
        float2 border = float2(118,206) - abs(f.local.xy - float2(-22,29));
        float edge = 1 - smoothstep(0, 1.8, min(border.x,border.y));
        float light = (0.032 + 0.075*q)*beam + 0.11*edge;
        float alpha = f.color.a * 0.67 + 0.26*rim + light;
        float3 glass = lerp(c, float3(0.94,0.99,1), saturate(beam + 0.7*edge + rim));
        return float4(glass, alpha);
    }
    if (f.gloss > 0) {
        float t = dot(f.local, float3(1, 0.31, 0.32)) * 0.006;
        float2 bands = saturate(1 - abs(t + float2(0.52,-0.63) + eye.x * 0.46) * float2(1.5,5));
        c = lerp(c, float3(0.96, 0.99, 1), dot(bands*bands,float2(0.22,0.13)) * f.gloss);
    }
    // Enamel picks up a softer gradient than the narrow highlights on metal.
    float broad = saturate(0.5 + (f.local.x * 0.75 - f.local.y * 0.45) / 370);
    float shade = clamp((110 - f.local.z) * 0.27 + (180 - f.local.y) * 0.032, 0, 60)
                + 16 * broad * saturate((c.g - 0.52) * 2.5);
    c = lerp(c, float3(0.05,0.08,0.115), shade / 256);
    [branch] if (f.wire != 0) {
        bool roof = abs(f.local.y - 240) < 1;
        float2 uv = roof ? f.local.xz : float2(f.local.z, f.local.y - 29);
        float duty = (roof ? 1.26 : 1.10) / 8;
        float2 t = uv / 8 + duty * 0.5;
        float2 span = max(fwidth(t), 0.0001);
        float2 area = saturate((wireIntegral(t + span * 0.5, duty)
                              - wireIntegral(t - span * 0.5, duty)) / span);
        // Keep the mean transmission of the screen as cells approach
        // the Nyquist limit of the final image. Filter each axis separately.
        area = lerp(area, duty, smoothstep(0.37, 1.10, span * canvas.z));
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

// Intersect the view ray with the actual plane of the four pads.
// Fade out on approach to a disassembled or isolated component view.
float floorContact(float2 px) {
    float2 uv = (px - projection.xy) * float2(1,-1) / projection.z;
    float3 q = uv.x * horizontal.xyz + uv.y * vertical.xyz;
    float3 ray = eye.xyz - q * (mode.x / projection.w);
    if (ray.y <= 0.001) return 0;
    float2 pos = abs(q.xz - ray.xz * ((q.y + 243) / ray.y));
    float2 b = max(pos - float2(106,72),0);
    float2 foot = max(abs(pos - float2(128.5,96.5)) - float2(15.5,12),0);
    float penumbra = saturate(1 - dot(b,b) / (118*118));
    float contact = saturate(1 - dot(foot,foot) / (16*16));
    float fade = mode.z * (1 - saturate(mode.y * 3)) * saturate(eye.y * 12);
    return fade * (0.31 * penumbra * penumbra + 0.45 * contact * contact);
}

float4 studio(float4 pos : SV_Position) : SV_Target {
    float2 px = floor(pos.xy);
    float2 xy = px * viewport.xy / canvas.xy;
    float2 d = (px - projection.xy) * viewport.xy / canvas.xy;
    float2 r = d / float2(481, 412);
    float3 c = lerp(255, float3(224, 238, 240), saturate(1 - dot(r, r)) * (220.0 / 256));
    if (xy.y < 460) {
        float2 points = abs(frac((xy + float2(16, 0)) / 32) * 32 - 16);
        if (max(points.x, points.y) < 0.94) c = lerp(c, float3(122, 171, 169), 35.0 / 256);
    } else {
        float t = (xy.y - 460) / (viewport.y - 460);
        float2 grid = float2(d.x / (22 + 70 * t), 38 / (1 + 2.8 * t));
        float2 dist = abs(grid - round(grid));
        float strength = max(0, 0.029 - min(dist.x, dist.y * 0.5)) * 840 * t * (1-t) * 3;
        c = lerp(c, float3(130, 173, 169), strength / 256);
    }
    if (mode.z && eye.y > 0 && (d.y > 0 || eye.y > 0.65))
        c = lerp(c, float3(32, 50, 62), floorContact(px));
    return float4(c / 255, 0);
}

Texture2D<float4> colors : register(t0);
Texture2D<float> depths : register(t1);

// A pair of opposite depth samples distinguishes a recess from a
// tilted surface. On a flat plane the opposing slopes cancel. Reject
// distant layers so blades cast local shadows, not halos across the case.
float occlusion(int2 p, int2 o, float z) {
    float2 d = 2 * (float2(depths[p-o], depths[p+o]) - z);
    float2 delta = saturate((d - 0.00085) * 430) * saturate((0.055 - d) * 40);
    float crease = saturate((d.x + d.y) * 680 + 0.10);
    float silhouette = saturate(-min(d.x,d.y) * 20);
    return (delta.x + delta.y) * max(crease, 0.38*silhouette);
}

float3 shaded(int2 p, int ss) {
    float4 c = colors[p];
    if (c.a == 0) return c.rgb;
    int r = max(2, (int)(canvas.y / 200.0));
    // All taps fit in Sweep::guard including the extra reconstruction texel.
    if (any(p < 2*r) || any(p + 2*r >= canvas.xy)) return c.rgb;
    float shade = 0;
    [branch] if (mode.w > 0) {
        float z = depths[p];
        int h = (r + 1) >> 1;
        // Complementary pairs within a 2x2 footprint. No temporal jitter
        // or frame history, so animation and partial redraws are identical.
        bool diagonal = ss == 2 && ((p.x ^ p.y) & 1);
        int2 a = diagonal ? int2(r,h) : int2(r,0);
        int2 b = diagonal ? int2(-h,r) : int2(0,r);
        float near = occlusion(p,a,z) + occlusion(p,b,z);
        [branch] if (mode.w > 1) {
            near += occlusion(p,int2(h,h),z) + occlusion(p,int2(h,-h),z);
            float wide = occlusion(p,int2(2*r,h),z) + occlusion(p,int2(-h,2*r),z)
                       + occlusion(p,int2(r,2*r),z) + occlusion(p,int2(2*r,-r),z);
            shade = near * 21 + wide * 11;
        } else {
            shade = near * 33;
        }
    }
    if (round(c.a * 255) == canvas.w) {
        int2 x = int2(ss, 0), y = int2(0, ss);
        if (any(float4(colors[p-x].a, colors[p+x].a, colors[p-y].a, colors[p+y].a) != c.a))
            return lerp(c.rgb, float3(0, 167, 142) / 255, viewport.w);
    }
    return lerp(c.rgb, float3(15, 35, 49) / 255, min(shade / 256, 0.45));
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
uint2 resolve(float4 pos : SV_Position) : SV_Target {
    int ss = (int)canvas.z;
    int2 p = int2(pos.xy) * ss;
    float3 c = resolveColor(p, ss);
    uint4 b = (uint4)round(saturate(float4(c, colors[p].a)) * 255);
    // The LED plane flag stays in the packed word, even without airflow.
    float depth = depths[p] * 2;
    if (b.a == 11u) {
        float2 uv = (p + 0.5 - projection.xy) * float2(1, -1) / projection.z;
        float z = depth - 1;
        float localZ = (dot(uv, float2(horizontal.z, vertical.z)) + eye.z*z*projection.w)
                     / (1 + mode.x*z) - delta[11].z;
        if (abs(localZ - 111.8) <= 0.18) b.a |= 16u;
    }
    uint packed = (b.a << 24) | (b.r << 16) | (b.g << 8) | b.b;
    // R32_UINT drops the second word. RG32_UINT returns it alongside the
    // pick sample for airflow occlusion in software depth units (sky = 0).
    return uint2(packed, asuint(depth));
}
