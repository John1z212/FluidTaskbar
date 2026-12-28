// A window on its way into its icon. One picture, drawn in one of two ways.
//
// `drop`: the picture becomes a drop of glass. Its rim bends the picture and catches the
//   light as the dock's does, and the smaller it gets the clearer it is.
// `cloth`: the picture hangs on rows that narrow like a funnel.
//
// Colours are multiplied by alpha. All lengths are screen pixels.

cbuffer Flight : register(b0) {
    float4 rect;      // left, top, right, bottom of the shape, in the target
    float4 window;    // same, of the window it began as
    float2 pixel;     // 1 / width, 1 / height of the target
    float corner;     // radius of the window's own corners
    float round;      // from those corners to a circle
    float glass;
    float alpha;
    float scale;      // 1 at 96 dpi
    float unused;
    float4 rows[65];  // left, right, height, and how far down the picture
};

Texture2D picture : register(t0);
SamplerState smooth : register(s0);

static const float MARGIN = 40;

float4 place(float2 p) {
    return float4(p * pixel * float2(2, -2) + float2(-1, 1), 0, 1);
}

float4 drop_corner(uint id : SV_VertexID) : SV_Position {
    float2 at = float2(id & 1, id >> 1);
    return place(lerp(rect.xy - MARGIN * scale, rect.zw + MARGIN * scale, at));
}

float4 drop(float4 pos : SV_Position) : SV_Target {
    float2 size = max(rect.zw - rect.xy, 1), half_size = size * 0.5;
    float2 p = pos.xy - (rect.xy + rect.zw) * 0.5;
    float small = min(half_size.x, half_size.y);
    float radius = lerp(min(corner, small), small, round);
    float d = box(p, half_size, radius);

    // The nearer to the dock, the less it stands out from what is behind it.
    float shadow = 0;
    [branch] if (d > -0.75) {
        float away = max(box(p - float2(0, 7 * scale), half_size, radius), 0);
        shadow = 0.34 * exp(-away / (14 * scale)) * smoothstep(33 * scale, 12 * scale, away);
    }
    float inside = smoothstep(0.75, -0.75, d);
    if (inside <= 0) return float4(0, 0, 0, shadow * alpha);

    float depth = max(-d, 0);
    float2 q = p / half_size;
    float2 n = outward(p, half_size, radius);
    float width = lerp(16 * scale, clamp(small * 0.8, 6 * scale, 90 * scale), glass);
    float curve = bend(depth, width) * smoothstep(0, 0.35, glass);

    // A drop makes what is in its middle larger, and folds the rest into its rim.
    float2 uv = 0.5 + q * 0.5 * (1 - 0.26 * glass * (1 - saturate(dot(q, q) * 0.5)));
    float2 off = n * curve * width * 1.1 / size;
    uint wide, high, levels;
    picture.GetDimensions(0, wide, high, levels);
    float level = log2(max(max(wide / size.x, high / size.y), 1));
    // Softer the more it is glass, as if seen through its depth.
    level += (1.1 + 1.6 * curve) * glass;
    float3 c = picture.SampleLevel(smooth, uv + off, level).rgb;
    // Only the rim bends, and most of a large window is not rim.
    [branch] if (curve > 0) {
        c.r = picture.SampleLevel(smooth, uv + off * 0.93, level).r;
        c.b = picture.SampleLevel(smooth, uv + off * 1.07, level).b;
    }

    float luma = dot(c, float3(0.2126, 0.7152, 0.0722));
    c = lerp(c, lerp(luma.xxx, c, 1.25), glass);
    c += float3(0.085, 0.1, 0.1) * glass * (1 - 0.4 * curve);

    // Light from the upper left, caught by the rim, and by the far side from within.
    float2 light = normalize(float2(-0.55, -0.84));
    float facing = dot(n, light);
    float rim = smoothstep(1.9 * scale, 0.2 * scale, depth);
    float shine = rim * (0.16 + 0.68 * pow(max(facing, 0), 2) + 0.40 * pow(max(-facing, 0), 3));
    shine += 0.16 * curve * pow(max(-facing, 0), 2);
    // The window in the room, on the drop's shoulder.
    float2 h = (q - float2(-0.30, -0.52)) * float2(1.5, 2.9);
    shine += 0.34 * smoothstep(1, 0.1, length(h)) * smoothstep(0.35, 0.9, glass);
    c += shine * smoothstep(0, 0.25, glass);

    // Clear in the middle, dense where the glass is thick.
    float body = lerp(1, saturate(0.62 + 0.38 * curve + shine), smoothstep(0.55, 1, glass));
    c = saturate(c + noise(pos.xy) / 255);
    float cover = lerp(shadow, max(body, shadow), inside);
    return float4(c * inside * body, cover) * alpha;
}

struct Thread {
    float4 pos : SV_Position;
    float2 side : SIDE;      // left and right end of this row
    float down : DOWN;
};

Thread cloth_corner(uint id : SV_VertexID) {
    float4 row = rows[id >> 1];
    Thread t;
    t.pos = place(float2((id & 1) ? row.y + 1 : row.x - 1, row.z));
    t.side = row.xy;
    t.down = row.w;
    return t;
}

float4 cloth(Thread t) : SV_Target {
    float2 size = window.zw - window.xy;
    float2 uv = float2((t.pos.x - t.side.x) / max(t.side.y - t.side.x, 1), t.down);
    float3 c = picture.Sample(smooth, uv).rgb;
    // The window's own outline, wherever it was pulled to.
    float d = box((uv - 0.5) * size, size * 0.5, corner);
    float edge = saturate(0.5 - d / max(length(float2(ddx(d), ddy(d))), 1e-3));
    // Where it narrows it turns away from the light a little.
    float narrow = 1 - saturate((t.side.y - t.side.x) / size.x);
    c *= 1 - 0.20 * narrow * abs(uv.x * 2 - 1) * abs(uv.x * 2 - 1);
    return float4(c, 1) * edge * alpha;
}
