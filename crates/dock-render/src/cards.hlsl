// A window as a card in the air, turned any way. The chosen one lies on a plate of glass, whose
// rim bends the picture and catches the light as the dock's does.
//
// Colours are multiplied by alpha. All lengths are pixels of the card.

cbuffer Card : register(b0) {
    float4 across;    // takes a point of the card to x, y and w of the target
    float4 down;
    float4 away;
    float2 half_size;
    float2 pixel;     // 1 / width, 1 / height of the target
    float corner;
    float rim;        // how far the glass reaches out
    float alpha;
    float dark;
    float scale;      // 1 at 96 dpi
    float around;     // the shadow ends this far from the card
    float there;      // whether there is a picture
    float wet;        // how much it is a drop of water
    float mirror;     // 1: what the floor shows of it
    float head;       // so high is the line with its name, above the picture
    float start;      // where the name begins, from the middle of the card, and where it ends
    float end;
    float2 name_at;   // where it is on the picture of all names, how large that is, how high a
    float2 name_size; // line there, and how long this one
    float name_tall;
    float long_;
    float layer;      // what has more of it lies above
    float unused;
};

Texture2D picture : register(t0);
Texture2D names : register(t1);
SamplerState smooth : register(s0);

struct Point {
    float4 pos : SV_Position;
    float2 at : AT;
};

Point card_corner(uint id : SV_VertexID) {
    Point o;
    o.at = (float2(id & 1, id >> 1) * 2 - 1) * (half_size + around);
    if (mirror > 0) o.at = (float2(id & 1, id >> 1) * 2 - 1) * half_size;
    // The floor is right below the card.
    float3 p = float3(o.at.x, o.at.y + mirror * (half_size.y * 2 + 10 * scale), 1);
    float x = dot(across.xyz, p), y = dot(down.xyz, p), w = dot(away.xyz, p);
    o.pos = float4(x * pixel.x * 2 - w, w - y * pixel.y * 2, layer * w, w);
    return o;
}

// The line with the icon and the name: glass in the colour of the window. `fine`: a pixel on the card.
float3 title(float2 at, float fine) {
    float high = at.y + half_size.y;
    float3 c = float3(0.05, 0.065, 0.075);
    if (there > 0) c += picture.SampleLevel(smooth, float2(at.x / half_size.x * 0.5 + 0.5, 0.05), 6).rgb * 0.30;
    c += 0.05 * saturate(1 - high / head);
    float2 on = float2(at.x - start, high) * name_tall / head;
    float2 to = (name_at + on) / name_size;
    float level = max(log2(fine * name_tall / head), 0);
    // It fades away where there is no room for all of it.
    float full = start + long_ * head / name_tall <= end ? 1 : saturate((end - at.x) / (head * 0.6));
    if (on.x < -1 || on.x > long_ + 1 || at.x > end || end <= start) return c;
    float4 name = names.SampleLevel(smooth, to, level) * full;
    return c * (1 - name.a) + name.rgb;
}

float4 card(Point i) : SV_Target {
    // The picture is what is left below the line with the name.
    float2 size = half_size * 2 - float2(0, head), uv = (i.at - float2(0, head * 0.5)) / size + 0.5;
    [branch] if (mirror > 0) {
        float there_ = 0.40 * pow(saturate(1 - uv.y / 0.42), 1.5) * alpha;
        float edge = saturate(0.5 - box(i.at, half_size, corner) / max(length(ddx(i.at)), 1e-3));
        float3 seen = there > 0 ? picture.SampleLevel(smooth, float2(uv.x, 1 - uv.y), 1.5 + uv.y * 6).rgb : float3(0.17, 0.22, 0.27);
        return float4(seen * (1 - dark), 1) * there_ * edge;
    }
    float2 dx = ddx(uv), dy = ddy(uv);
    float near = saturate(rim / (4 * scale));
    // The size of a pixel of the target on the card.
    float fine = max(length(float2(length(ddx(i.at)), length(ddy(i.at)))) * 0.7071, 1e-3);
    float d = box(i.at, half_size, corner);
    // Most of a card is its middle, where neither rim nor shadow nor light is: only the picture.
    [branch] if (there > 0 && wet <= 0 && d < -max(1.5 * scale, fine) && i.at.y + half_size.y > head + fine) {
        float3 seen = picture.SampleGrad(smooth, uv, dx, dy).rgb * (1 - dark);
        return float4(saturate(seen + noise(i.pos.xy) / 255), 1) * alpha;
    }
    float2 whole = half_size + rim;
    float radius = corner + rim;
    float out_there = box(i.at, whole, radius);

    float below = max(box(i.at - float2(0, 14 * scale), whole, radius), 0);
    float shadow = 0.42 * exp(-below / (20 * scale)) * smoothstep(around - rim, around * 0.3, below);
    float inside = saturate(0.5 - d / fine), plate = saturate(0.5 - out_there / fine);
    if (plate <= 0) return float4(0, 0, 0, shadow * alpha);

    float4 c = float4(0.17, 0.22, 0.27, 0.86);
    [branch] if (there > 0 && inside > 0) c = float4(picture.SampleGrad(smooth, uv, dx, dy).rgb, 1);
    float drop = wet;
    [branch] if (head > 0 && inside > 0) {
        float on = saturate((head - half_size.y - i.at.y) / fine + 0.5);
        [branch] if (on > 0) c = lerp(c, float4(title(i.at, fine), 1), on);
        // The light on a drop would hide the name.
        drop *= 1 - 0.75 * on;
    }
    c.rgb *= 1 - dark;
    // The edge of a sheet of glass, which every card has.
    float2 light = normalize(float2(-0.55, -0.84));
    float facing = dot(outward(i.at, half_size, corner), light);
    float line_ = smoothstep(1.5 * scale, 0, -d) * (0.10 + 0.30 * pow(max(facing, 0), 2)) * (1 - dark);
    c.rgb += line_ * (1 - c.rgb);
    [branch] if (drop > 0) {
        // Light runs around the edge of a drop, and lies on it where it bulges.
        float high = i.at.y / half_size.y;
        float ring = smoothstep(5 * scale, 1 * scale, -d) * (0.45 + 0.4 * saturate(-high));
        float soft_ = pow(smoothstep(half_size.y * 0.42, 0, -d), 2);
        float spot = pow(saturate(1 - length((i.at - half_size * float2(-0.5, -0.86)) / (half_size * float2(0.75, 0.5)))), 1.5);
        c.rgb += drop * (ring + spot * 0.55 + soft_ * 0.35 * saturate(0.4 - high)) * (1 - c.rgb);
        c.rgb += drop * soft_ * 0.42 * saturate(high + 0.3) * float3(0.50, 0.91, 1) * (1 - c.rgb);
    }

    float4 glass = 0;
    [branch] if (inside < 1) {
        float depth = max(-out_there, 0);
        float2 n = outward(i.at, whole, radius);
        float curve = bend(depth, max(rim, 1));
        // It mirrors what lies on it, softly.
        float3 seen = there > 0 ? picture.SampleLevel(smooth, uv - n * curve * rim * 1.6 / size, 4.5).rgb : c.rgb;
        float turned = dot(n, light);
        float shine = smoothstep(1.8 * scale, 0.2 * scale, depth)
            * (0.42 + 0.58 * pow(max(turned, 0), 2) + 0.45 * pow(max(-turned, 0), 3));
        shine += 0.20 * curve + 0.10;
        float body = saturate(0.58 + 0.34 * curve + shine * 0.5);
        glass = float4(saturate(seen * 0.62 + 0.10 + shine) * body, body) * near;
    }
    float4 all = lerp(glass, float4(c.rgb * c.a, c.a), inside);
    all.rgb = saturate(all.rgb + noise(i.pos.xy) / 255 * all.a);
    // What is not covered by the plate shows the shadow.
    all *= plate;
    all.a += (1 - all.a) * shadow * (1 - plate);
    return all * alpha;
}
