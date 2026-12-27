// What the glass, the sprites and the flights share. Stands before each of them.

// Distance to a box with round corners in the middle of the plane: negative inside.
float box(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    return length(max(q, 0)) + min(max(q.x, q.y), 0) - radius;
}

// Direction out of the box, exact and without extra distance reads.
float2 outward(float2 p, float2 half_size, float radius) {
    float2 q = abs(p) - half_size + radius;
    float2 side = float2(p.x < 0 ? -1 : 1, p.y < 0 ? -1 : 1);
    if (q.x > 0 && q.y > 0) return side * normalize(q);
    // Blend where the nearest side changes, or a crease shows along the diagonal.
    float t = smoothstep(-6, 6, q.x - q.y);
    return side * normalize(float2(t, 1 - t) + 1e-4);
}

// How far a round edge of `width` bends the picture, `depth` inside it.
float bend(float depth, float width) {
    float t = saturate(1 - depth / width);
    return 1 - sqrt(max(1 - t * t, 0));
}

float noise(float2 p) {
    return frac(52.9829189 * frac(dot(p, float2(0.06711056, 0.00583715)))) - 0.5;
}

