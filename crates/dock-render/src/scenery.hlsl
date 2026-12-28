// What there is around the cards, see `dock_core::scenery`: ropes, waves, stars.
//
// Colours are multiplied by alpha only here.

cbuffer Scenery : register(b0) {
    float2 origin;    // of the target on the screen
    float2 pixel;     // 1 / width, 1 / height of what it shows
};

struct Paint {
    float4 pos : SV_Position;
    float2 across : ACROSS;
    nointerpolation float fill : FILL;
    float4 colour : COLOUR;
};

Paint paint_corner(float2 at : AT, float2 across : ACROSS, float fill : FILL, float4 colour : COLOUR) {
    Paint o;
    float2 p = (at - origin) * pixel;
    o.pos = float4(p.x * 2 - 1, 1 - p.y * 2, 0, 1);
    o.across = across;
    o.fill = fill;
    o.colour = colour;
    return o;
}

float4 paint(Paint i) : SV_Target {
    float side = abs(i.across.x), far = length(i.across);
    float fine_side = max(fwidth(i.across.x), 1e-5), fine_far = max(fwidth(far), 1e-5);
    float there = 1;
    float3 c = i.colour.rgb;
    if (i.fill > 3.5) {
        // Bright where one looks along the glass, and at its very edge.
        float edge = smoothstep(1 - 5 * fine_side, 1 - 2 * fine_side, side);
        there = 0.20 + 0.42 * side * side + 0.75 * edge;
        there *= saturate((1 - side) / fine_side);
        c = lerp(c, 1, saturate(edge + 0.5 * (1 - side)));
    } else if (i.fill > 2.5) {
        float t = saturate(1 - far);
        there = t * t * (3 - 2 * t);
    } else if (i.fill > 1.5) {
        there = saturate((1 - far) / fine_far + 0.5);
    } else if (i.fill > 0.5) {
        there = saturate((1 - side) / fine_side);
    }
    float a = saturate(i.colour.a * there);
    c = saturate(c * a + noise(i.pos.xy) / 255 * a);
    return float4(c, a);
}
