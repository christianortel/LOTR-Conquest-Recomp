// Smooths the edges in the finished picture ("antialiasing = fast"): finds where the brightness
// jumps, follows the edge both ways to its ends, and mixes in as much of the other side as the
// slope of the edge asks for. The compiled code is in smooth_code.rs: shader.sh.
sampler2D picture : register(s0);
float4 size : register(c0); // 1 / width, 1 / height

float light(float3 c) { return sqrt(dot(c, float3(0.299, 0.587, 0.114))); }
float at(float2 p) { return light(tex2Dlod(picture, float4(p, 0, 0)).rgb); }

float4 smooth(float2 p : TEXCOORD0) : COLOR0 {
    float4 here = tex2Dlod(picture, float4(p, 0, 0));
    float2 s = size.xy;
    float m = light(here.rgb);
    float n = at(p + float2(0, -s.y)), o = at(p + float2(0, s.y)), w = at(p + float2(-s.x, 0)), e = at(p + float2(s.x, 0));
    float low = min(m, min(min(n, o), min(w, e))), high = max(m, max(max(n, o), max(w, e)));
    float range = high - low;
    if (range < max(0.0312, high * 0.125)) return here;
    float nw = at(p - s), se = at(p + s), ne = at(p + float2(s.x, -s.y)), sw = at(p + float2(-s.x, s.y));
    float across = abs(nw + sw - 2 * w) + 2 * abs(n + o - 2 * m) + abs(ne + se - 2 * e);
    float down = abs(nw + ne - 2 * n) + 2 * abs(w + e - 2 * m) + abs(sw + se - 2 * o);
    bool flat = across >= down; // the edge runs from left to right
    float a = flat ? n : w, b = flat ? o : e;
    float ga = abs(a - m), gb = abs(b - m);
    float step = flat ? s.y : s.x;
    if (ga >= gb) step = -step;
    float mean = 0.5 * (m + (ga >= gb ? a : b)), jump = 0.25 * max(ga, gb);
    float2 q = p + (flat ? float2(0, step * 0.5) : float2(step * 0.5, 0));
    float2 along = flat ? float2(s.x, 0) : float2(0, s.y);
    float2 q1 = q - along, q2 = q + along;
    float d1 = at(q1) - mean, d2 = at(q2) - mean;
    bool end1 = abs(d1) >= jump, end2 = abs(d2) >= jump;
    float far = 1;
    [unroll] for (int i = 0; i < 10; i++) {
        far = i < 4 ? 1 : i < 7 ? 2 : 4;
        if (!end1) { q1 -= along * far; d1 = at(q1) - mean; end1 = abs(d1) >= jump; }
        if (!end2) { q2 += along * far; d2 = at(q2) - mean; end2 = abs(d2) >= jump; }
    }
    float l1 = flat ? p.x - q1.x : p.y - q1.y, l2 = flat ? q2.x - p.x : q2.y - p.y;
    bool near1 = l1 < l2;
    bool good = ((near1 ? d1 : d2) < 0) != (m - mean < 0);
    float move = good ? 0.5 - min(l1, l2) / (l1 + l2) : 0;
    // Single bright or dark points.
    float mid = (2 * (n + o + w + e) + nw + ne + sw + se) / 12;
    float point1 = saturate(abs(mid - m) / range);
    point1 = (3 - 2 * point1) * point1 * point1;
    move = max(move, point1 * point1 * 0.5);
    float2 r = p + (flat ? float2(0, step * move) : float2(step * move, 0));
    return float4(tex2Dlod(picture, float4(r, 0, 0)).rgb, here.a);
}

void corners(float4 at : POSITION, float2 p : TEXCOORD0, out float4 o : POSITION, out float2 q : TEXCOORD0) { o = at; q = p; }
