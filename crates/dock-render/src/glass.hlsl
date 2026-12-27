// The glass, in two stages.
//
// 1. `copy`, then `blur` across and down: soften the picture behind the bar. Runs only when
//    that picture changes, once for the bar and once, finer, for the drop.
// 2. `glass`: bend and light it. Runs for every frame in which something moves
//    and reads the softened pictures only.
//
// All lengths are screen pixels. The look comes from mockups/dock.html.

cbuffer Blur : register(b0) {
    float2 step_uv;     // one source texel along the blur
    float total;        // one over the sum of all weights
    int reads;          // how many of `taps` are used
    float4 taps[12];    // x: distance in texels, y: weight
};

cbuffer Glass : register(b0) {
    float4 bar;       // left, top, right, bottom, in the window
    float4 drop;      // same, for the drop of glass under the pointer
    float4 region;    // where the picture lies in the window: left, top, 1 / width, 1 / height
    float drop_alpha;
    float bar_radius;
    float drop_radius;
    float scale;      // display scale, 1 at 96 dpi
    float4 bubble;    // same as bar, for the bubble that flows out of it
    float bubble_radius;
    float melt;       // how near the two run into each other; 0 without a bubble
    float shadow_of;  // of the skin, where 1 is usual, like the next one and `bend_of`
    float rim_of;
    float3 tint;      // the glass's own colour
    float depth_of;   // how much of it covers the picture
    float bend_of;
    float3 unused;
    float4 stain;     // a colour for all of it, and how strong
    float4 cuts;      // left and right of both gaps between pieces of the bar
};

Texture2D picture : register(t0);
Texture2D fine : register(t1);
SamplerState smooth : register(s0);

struct Vertex {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};

// One triangle that covers the target; needs no vertex buffer.
Vertex cover(uint id : SV_VertexID) {
    Vertex v;
    v.uv = float2((id << 1) & 2, id & 2);
    v.pos = float4(v.uv * float2(2, -2) + float2(-1, 1), 0, 1);
    return v;
}

float4 copy(Vertex v) : SV_Target {
    return float4(picture.Sample(smooth, v.uv).rgb, 1);
}

float4 blur(Vertex v) : SV_Target {
    float3 sum = picture.Sample(smooth, v.uv).rgb;
    [loop] for (int i = 0; i < reads; i++) {
        float2 off = step_uv * taps[i].x;
        sum += (picture.SampleLevel(smooth, v.uv + off, 0).rgb + picture.SampleLevel(smooth, v.uv - off, 0).rgb) * taps[i].y;
    }
    return float4(sum * total, 1);
}

// The same for a box given by its edges, whose corners are never rounder than it is large.
float box(float2 p, float4 r, float radius) {
    float2 half_size = (r.zw - r.xy) * 0.5;
    return box(p - (r.xy + r.zw) * 0.5, half_size, min(radius, min(half_size.x, half_size.y)));
}

float2 outward(float2 p, float4 r, float radius) {
    float2 half_size = (r.zw - r.xy) * 0.5;
    return outward(p - (r.xy + r.zw) * 0.5, half_size, min(radius, min(half_size.x, half_size.y)));
}

// The piece of the bar that is nearest.
float4 piece(float x) {
    float4 r = bar;
    if (x > (cuts.x + cuts.y) * 0.5) r.x = cuts.y; else r.z = min(r.z, cuts.x);
    if (x > (cuts.z + cuts.w) * 0.5) r.x = cuts.w; else r.z = min(r.z, cuts.z);
    return r;
}

float2 at(float2 p) {
    return (p - region.xy) * region.zw;
}

// Distance to the bar and the bubble as one body that parts like water, and to each of them.
float3 body(float2 p) {
    float a = box(p, piece(p.x), bar_radius), b = 1e4, both = a;
    [branch] if (melt > 0) {
        b = box(p, bubble, bubble_radius);
        float h = max(melt - abs(a - b), 0) / melt;
        both = min(a, b) - h * h * melt * 0.25;
    }
    return float3(both, a, b);
}

float4 glass(Vertex v) : SV_Target {
    float2 p = v.pos.xy;
    float s = scale;
    float3 near = body(p);
    float d = near.x;

    // The shadow, let out to nothing before the window ends. Nobody sees it under the glass.
    float shadow = 0;
    [branch] if (d > -0.75) {
        float away = max(body(p - float2(0, 7 * s)).x, 0);
        shadow = 0.42 * shadow_of * exp(-away / (15 * s)) * smoothstep(33 * s, 12 * s, away);
    }
    float inside = smoothstep(0.75, -0.75, d);
    if (inside <= 0) return float4(0, 0, 0, shadow);

    float depth = max(-d, 0);
    float2 n = 0;
    // So deep inside, neither the slope nor the light on it reaches the eye.
    [branch] if (depth < 100 * s) {
        // Follows the slope of `body`: that of the nearer one, and of both where they meet.
        bool ours = near.y < near.z;
        float4 own = piece(p.x);
        n = outward(p, ours ? own : bubble, ours ? bar_radius : bubble_radius);
        float other = (melt - abs(near.y - near.z)) * 0.5;
        [branch] if (other > 0) {
            float2 m = outward(p, ours ? bubble : own, ours ? bubble_radius : bar_radius);
            n = ours ? lerp(n, m, other / melt) : lerp(m, n, 1 - other / melt);
            n /= max(length(n), 1e-4);
        }
    }
    float in_bubble = smoothstep(8 * s, -8 * s, near.z - near.y);
    float2 off = n * bend(depth, 20 * s) * 46 * bend_of * s;

    float dd = 1000, on = 0, curve = 0;
    float2 dn = float2(0, 1);
    [branch] if (drop_alpha > 0.002 && all(p > drop.xy - 2 * s) && all(p < drop.zw + 2 * s)) {
        dd = box(p, drop, drop_radius);
        on = drop_alpha * smoothstep(0.8, -0.8, dd);
        dn = outward(p, drop, drop_radius);
        curve = bend(max(-dd, 0), 13 * s);
        off -= dn * curve * 24 * bend_of * s * on;
    }

    // Red bends a little less than blue, as in real glass.
    float2 r = at(p + off * 0.93), g = at(p + off), b = at(p + off * 1.07);
    float3 c = picture.SampleLevel(smooth, g, 0).rgb;
    // Far from any edge nothing is bent.
    [branch] if (depth < 20 * s || on > 0) {
        c.r = picture.SampleLevel(smooth, r, 0).r;
        c.b = picture.SampleLevel(smooth, b, 0).b;
    }
    [branch] if (on > 0) {
        float3 clear = float3(fine.SampleLevel(smooth, r, 0).r, fine.SampleLevel(smooth, g, 0).g, fine.SampleLevel(smooth, b, 0).b);
        c = lerp(c, clear, on);
    }

    float luma = dot(c, float3(0.2126, 0.7152, 0.0722));
    c = lerp(luma.xxx, c, 1.18);
    c = lerp(c, tint, saturate(depth_of + 0.12 * in_bubble + 0.12 * smoothstep(0.35, 0.9, luma)));
    // Coloured glass: what shines through it keeps its light and shade, and takes on the colour.
    [branch] if (stain.a > 0) {
        float shine = dot(c, float3(0.2126, 0.7152, 0.0722));
        c = lerp(c, stain.rgb * (0.5 + 1.1 * shine), stain.a);
    }
    c += float3(0.105, 0.115, 0.11) * on * (1 - 0.35 * curve);

    // Light from the upper left, caught by the rim.
    float2 light = normalize(float2(-0.55, -0.84));
    [branch] if (depth < 100 * s) {
        float facing = dot(n, light);
        [branch] if (depth < 1.7 * s) {
            float rim = smoothstep(1.7 * s, 0.2 * s, depth) * rim_of;
            c += rim * (0.12 + 0.62 * pow(max(facing, 0), 2) + 0.34 * pow(max(-facing, 0), 3));
        }
        c += 0.07 * rim_of * exp(-depth / (7 * s)) * max(facing, 0);
    }
    [branch] if (dd < 2 * s) {
        float drop_facing = dot(dn, light);
        float drop_rim = smoothstep(1.5 * s, 0, abs(dd + 0.6 * s)) * drop_alpha * rim_of;
        c += drop_rim * (0.07 + 0.4 * pow(max(drop_facing, 0), 2) + 0.22 * pow(max(-drop_facing, 0), 3));
    }

    // Half a step of noise keeps soft gradients from showing bands.
    c = saturate(c + noise(p) / 255);
    float alpha = lerp(shadow, 1, inside);
    return float4(c * inside, alpha);
}
