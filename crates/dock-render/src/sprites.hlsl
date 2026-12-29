// Icons, text and plain blocks, drawn over the glass. Colours are multiplied by
// alpha throughout. All lengths are screen pixels.

cbuffer Sprites : register(b0) {
    float2 pixel;     // 1 / width, 1 / height of the window
    float scale;      // 1 at 96 dpi
    float unused;
};

Texture2D sheet : register(t0);      // many pictures, with clear space around each
SamplerState smooth : register(s0);

struct Quad {
    float4 rect : RECT;       // left, top, right, bottom
    float4 clip : CLIP;
    float4 colour : COLOUR;
    float4 fine : FINE;       // where on the sheet the picture is at its exact size
    float4 soft : SOFT;       // and larger
    float4 more : MORE;       // kind, radius, how much of `large` or how full, alpha
    uint id : SV_VertexID;
};

struct Corner {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    nointerpolation float4 rect : RECT;
    nointerpolation float4 clip : CLIP;
    nointerpolation float4 colour : COLOUR;
    nointerpolation float4 fine : FINE;
    nointerpolation float4 soft : SOFT;
    nointerpolation float4 more : MORE;
};

static const float BLOCK = 0, ICON = 1, COVER = 3, VIAL = 4, FIELD = 5, HUES = 6, PLATE = 7, DROP = 8, RING = 9;

Corner sprite_corner(Quad q) {
    Corner c;
    // Room for soft edges, and for the shadow of an icon.
    float pad = q.more.x == ICON ? 5 * scale : q.more.x == 2 ? 0 : 1;
    float2 at = float2(q.id & 1, q.id >> 1);
    float2 p = lerp(q.rect.xy - pad, q.rect.zw + pad, at);
    c.pos = float4(p * pixel * float2(2, -2) + float2(-1, 1), 0, 1);
    c.uv = (p - q.rect.xy) / max(q.rect.zw - q.rect.xy, 1e-3);
    c.rect = q.rect;
    c.clip = q.clip;
    c.colour = q.colour;
    c.fine = q.fine;
    c.soft = q.soft;
    c.more = q.more;
    return c;
}

// The place `uv` of the picture at `on`, no more than `around` pixels outside of it.
float2 place(float2 uv, float4 on, float around) {
    float2 size;
    sheet.GetDimensions(size.x, size.y);
    return clamp(lerp(on.xy, on.zw, uv), on.xy - around / size, on.zw + around / size);
}

// How far `p` is outside of a box with round corners.
float outside(float2 p, float4 rect, float radius) {
    return box(p - (rect.xy + rect.zw) * 0.5, (rect.zw - rect.xy) * 0.5, radius);
}

// A little glass tube, `full` of a liquid of this colour. The light comes from the upper left,
// as on the bar.
float4 vial(float2 p, float4 rect, float4 liquid, float full) {
    float2 side = rect.zw - rect.xy;
    float radius = min(side.x, side.y) * 0.5;
    float d = outside(p, rect, radius);
    float inside = saturate(0.5 - d);
    float across = (p.x - rect.x) / side.x * 2 - 1;      // -1 at the left wall, 1 at the right one
    float4 colour = float4(0, 0, 0, 0.24);
    // The liquid leaves a thin wall of glass free, and climbs up on it a little.
    float wall = 1.6 * scale;
    float4 room = rect + float4(wall, wall, -wall, -wall);
    float level = lerp(room.w, room.y, full) - pow(abs(across), 3) * 1.3 * scale * saturate(full * 12);
    float wet = saturate(0.5 - outside(p, room, radius - wall)) * saturate(p.y - level + 0.5);
    float deep = saturate((p.y - level) / max(room.w - room.y, 1));
    float3 body = liquid.rgb * lerp(1.06, 0.62, deep) * lerp(1.08, 0.82, saturate(across * 0.5 + 0.5));
    // Light gathers under the surface.
    body += (1 - liquid.rgb) * 0.55 * exp(-max(p.y - level, 0) / (0.9 * scale));
    colour = lerp(colour, float4(saturate(body), 1), wet * liquid.a);
    // Two reflections: a long one on the left, a short one at the lower right.
    float2 at = (p - rect.xy) / side;
    float ends = smoothstep(0.10, 0.24, at.y) * smoothstep(0.92, 0.70, at.y);
    float glint = exp(-pow((across + 0.50) / 0.17, 2)) * ends * 0.42
                + exp(-pow((across - 0.56) / 0.13, 2)) * smoothstep(0.60, 0.74, at.y) * smoothstep(0.95, 0.84, at.y) * 0.26;
    float rim = saturate(1 - abs(d + 0.5 * scale) / (0.75 * scale)) * lerp(0.62, 0.22, saturate(at.y * 0.8 + at.x * 0.3));
    float light = saturate(glint + rim);
    colour.a = light + colour.a * (1 - light);
    colour.rgb = light + (wet * liquid.a * saturate(body)) * (1 - light);
    return colour * inside;
}

// A groove around the middle, `full` of this colour from the top around to the right, with round ends.
float4 ring(float2 p, float4 rect, float4 body, float full, float thick) {
    float2 side = rect.zw - rect.xy, at = p - (rect.xy + rect.zw) * 0.5;
    float radius = (min(side.x, side.y) - thick) * 0.5;
    float d = abs(length(at) - radius);
    float turn = atan2(at.x, -at.y) / 6.2831853;
    turn += turn < 0 ? 1 : 0;
    float2 tip = float2(sin(full * 6.2831853), -cos(full * 6.2831853)) * radius;
    float along = turn <= full ? d : min(length(at - tip), length(at - float2(0, -radius)));
    float wet = saturate(0.5 + thick * 0.5 - along) * step(1e-3, full) * body.a;
    float groove = saturate(0.5 + thick * 0.5 - d) * 0.16;
    return lerp(groove, float4(body.rgb, 1), wet);
}

// The colour of the icon near `uv`, spread as frosted glass does, and never too dark to glow.
float3 own(float2 uv, float4 soft) {
    float4 sum = 0;
    for (int y = -2; y <= 2; y++)
        for (int x = -2; x <= 2; x++) {
            float2 at = clamp(lerp(0.5, uv, 0.55) + float2(x, y) * 0.17, 0.04, 0.96);
            sum += sheet.SampleLevel(smooth, lerp(soft.xy, soft.zw, at), 2);
        }
    float3 body = sum.rgb / max(sum.a, 1e-3);
    float grey = dot(body, float3(0.3, 0.59, 0.11));
    body = saturate(lerp(grey, body, 1.35));
    return saturate(body + max(0.34 - grey, 0));
}

// A clear sheet of glass whose edge glows in the colours of the icon on it. The light comes from
// the upper left, and gathers at the far side as in a drop. Of a sheet that lies behind another
// only what that one leaves free shows: `fine` says where that one lies and how far around it is clear.
float4 plate(float2 p, Corner c) {
    float2 mid = (c.rect.xy + c.rect.zw) * 0.5, half_size = (c.rect.zw - c.rect.xy) * 0.5;
    float d = box(p - mid, half_size, c.more.y);
    float2 n = outward(p - mid, half_size, c.more.y);
    float edge = pow(saturate(1 + d / (6.5 * scale)), 2);
    float lit = saturate(dot(n, float2(-0.51, -0.86))), far = saturate(dot(n, float2(0.6, 0.8)));
    float rim = saturate(1 - abs(d + 0.6 * scale) / (0.85 * scale)) * (0.22 + 0.68 * lit + 0.38 * far);
    float a = saturate((0.05 + 0.80 * edge) * c.more.z + 0.22 * far * edge);
    float4 colour = float4(lerp(own(saturate(c.uv), c.soft), 1, 0.12 * edge) * a, a);
    colour = colour * (1 - rim) + rim;
    float free = saturate(0.5 + outside(p - c.fine.xy, c.rect, c.more.y) - c.fine.z);
    return colour * saturate(0.5 - d) * free;
}

// A drop of coloured glass. What lies below shines through; the colour gathers where the glass is
// steep, and the light, which comes from the upper left, once more at the far side.
float4 dew(float2 p, Corner c) {
    float2 mid = (c.rect.xy + c.rect.zw) * 0.5, half_size = (c.rect.zw - c.rect.xy) * 0.5;
    float radius = min(c.more.y, min(half_size.x, half_size.y));
    float d = box(p - mid, half_size, radius);
    float2 n = outward(p - mid, half_size, radius);
    float lit = saturate(dot(n, float2(-0.51, -0.86))), far = saturate(dot(n, float2(0.6, 0.8)));
    float steep = pow(saturate(1 + d / (9 * scale)), 2.4);
    float strong = c.colour.a;
    float a = saturate(strong * (0.80 + 0.55 * steep) + 0.10 * steep);
    float3 body = c.colour.rgb * lerp(1.0, 0.74, saturate(c.uv.y)) + c.colour.rgb * far * steep * 0.55;
    float4 colour = float4(saturate(body) * a, a);
    // The window it reflects: a soft band under the upper edge, which only small drops show whole.
    float small = saturate(1.6 - half_size.y / (40 * scale));
    float ends = smoothstep(0, radius * 1.1, min(p.x - c.rect.x, c.rect.z - p.x));
    float glint = exp(-pow((p.y - c.rect.y - 4.6 * scale) / (2.6 * scale), 2)) * ends * 0.30 * small;
    float rim = saturate(1 - abs(d + 0.6 * scale) / (0.85 * scale)) * (0.20 + 0.66 * lit * lit + 0.42 * pow(far, 3));
    float light = saturate(glint + rim + 0.10 * steep * lit);
    colour = colour * (1 - light) + light;
    return colour * saturate(0.5 - d);
}

float4 sprite(Corner c) : SV_Target {
    float2 p = c.pos.xy;
    float2 grain = float2(ddx(c.uv.x), ddy(c.uv.y));
    float2 side = c.rect.zw - c.rect.xy;

    float4 colour;
    if (c.more.x == BLOCK) {
        colour = c.colour * saturate(0.5 - outside(p, c.rect, min(c.more.y, min(side.x, side.y) * 0.5)));
    } else if (c.more.x == PLATE) {
        // A sheet of glass with an edge of light, brightest at the top. Of one that lies behind
        // another only what that one leaves free shows: `fine` says where it lies and how far around it is clear.
        colour = plate(p, c);
    } else if (c.more.x == DROP) {
        colour = dew(p, c);
    } else if (c.more.x == VIAL) {
        colour = vial(p, c.rect, c.colour, c.more.z);
    } else if (c.more.x == RING) {
        colour = ring(p, c.rect, c.colour, c.more.z, c.more.y);
    } else if (c.more.x == FIELD || c.more.x == HUES) {
        // Every colour of one hue, stronger to the right and brighter to the top, or all hues.
        float2 at = saturate(c.uv);
        float3 all = saturate(abs(at.x * 6 - float3(3, 2, 4)) * float3(1, -1, -1) + float3(-1, 2, 2));
        float3 body = c.more.x == HUES ? all : lerp(1, c.colour.rgb, at.x) * (1 - at.y);
        // The screen has fewer steps than there are colours: noise lies between them.
        body = saturate(body + noise(p) / 255);
        colour = float4(body, 1) * saturate(0.5 - outside(p, c.rect, min(c.more.y, min(side.x, side.y) * 0.5)));
    } else if (c.more.x == COVER) {
        float2 size;
        sheet.GetDimensions(size.x, size.y);
        float dense = log2(max(abs(grain.x) * (c.soft.z - c.soft.x) * size.x, 1e-3));
        colour = sheet.SampleLevel(smooth, place(c.uv, c.soft, -0.5), max(dense - 0.3, 0));
        float d = outside(p, c.rect, min(c.more.y, min(side.x, side.y) * 0.5));
        // A thin edge of light, as a sheet of glass over the picture has.
        float edge = saturate(1 - abs(d + 0.5 * scale) / (0.8 * scale)) * 0.20;
        colour = (colour * (1 - edge) + edge) * saturate(0.5 - d);
    } else if (c.more.x == ICON) {
        float4 fine = sheet.SampleLevel(smooth, place(c.uv, c.fine, 0.5), 0);
        // How many pixels of the picture come to one on the screen.
        float2 size;
        sheet.GetDimensions(size.x, size.y);
        float dense = log2(max(abs(grain.x) * (c.soft.z - c.soft.x) * size.x, 1e-3));
        float4 soft = sheet.SampleLevel(smooth, place(c.uv, c.soft, 4), max(dense - 0.6, 0));
        colour = lerp(fine, soft, c.more.z);
        // A faint shadow, so that light icons stand out from light glass.
        float shade = sheet.SampleLevel(smooth, place(c.uv - float2(0, 1.5 * scale / side.y), c.soft, 4), dense + 1.4).a * 0.28;
        colour.a += shade * (1 - colour.a);
    } else {
        colour = sheet.SampleLevel(smooth, place(c.uv, c.fine, 0.5), 0);
    }
    float2 in_clip = saturate(min(p - c.clip.xy, c.clip.zw - p) + 0.5);
    return colour * c.more.w * in_clip.x * in_clip.y;
}
