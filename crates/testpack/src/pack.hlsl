// Stand-in shaders for tests without the game's own shader file: they show videos
// and the interface, and hide everything else.
float4 mvp[4] : register(c0);
float4 tm0[2] : register(c4);
float4 tm1[2] : register(c6);
float4 place(float2 p) { float4 v = float4(p, 0, 1);
  return float4(dot(v, mvp[0]), dot(v, mvp[1]), dot(v, mvp[2]), dot(v, mvp[3])); }

void vs_quad(float3 p : POSITION0, float2 t : TEXCOORD0,
  out float4 o : POSITION, out float2 ot : TEXCOORD0)
{ o = float4(p.xy, 0, 1); ot = t; }

void vs_strip(float4 p : POSITION0, out float4 o : POSITION, out float4 c : COLOR0,
  out float4 f : COLOR1, out float2 t0 : TEXCOORD0, out float2 t1 : TEXCOORD1)
{ float4 v = float4(p.xy, 0, 1); o = place(p.xy); c = 1; f = 1;
  t0 = float2(dot(v, tm0[0]), dot(v, tm0[1]));
  t1 = float2(dot(v, tm1[0]), dot(v, tm1[1])); }

void vs_glyph(float4 p : POSITION0, float2 t : TEXCOORD0, float4 col : COLOR0,
  out float4 o : POSITION, out float4 c : COLOR0, out float2 t0 : TEXCOORD0)
{ o = place(p.xy); c = col.zyxw; t0 = t; }              // bytes are B,G,R,A

void vs_c32(float4 p : POSITION0, float4 col : COLOR0,
  out float4 o : POSITION, out float4 c : COLOR0)
{ o = place(p.xy); c = col; }                           // bytes are R,G,B,A

void vs_cf32(float4 p : POSITION0, float4 col : COLOR0, float4 fac : COLOR1,
  out float4 o : POSITION, out float4 c : COLOR0, out float4 f : COLOR1,
  out float2 t0 : TEXCOORD0)
{ float4 v = float4(p.xy, 0, 1); o = place(p.xy); c = col; f = fac;
  t0 = float2(dot(v, tm0[0]), dot(v, tm0[1])); }

void vs_cf32t2(float4 p : POSITION0, float4 col : COLOR0, float4 fac : COLOR1,
  out float4 o : POSITION, out float4 c : COLOR0, out float4 f : COLOR1,
  out float2 t0 : TEXCOORD0, out float2 t1 : TEXCOORD1)
{ float4 v = float4(p.xy, 0, 1); o = place(p.xy); c = col; f = fac;
  t0 = float2(dot(v, tm0[0]), dot(v, tm0[1]));
  t1 = float2(dot(v, tm1[0]), dot(v, tm1[1])); }

void vs_hide(float4 p : POSITION0, out float4 o : POSITION)
{ o = float4(2, 2, 2, 1) + p * 0; }                     // draws nothing

sampler2D s0 : register(s0);  sampler2D s1 : register(s1);  sampler2D s2 : register(s2);
float4 ps_copy(float2 t : TEXCOORD0) : COLOR0 { return tex2D(s0, t); }
float4 ps_black() : COLOR0 { return float4(0, 0, 0, 1); }
float4 ps_none() : COLOR0 { clip(-1); return 0; }          // writes no pixel
float4 ps_movie(float2 t : TEXCOORD0) : COLOR0
{ float y = 1.164 * (tex2D(s0, t).x - 16.0 / 255.0);
  float cr = tex2D(s1, t).x - 0.5, cb = tex2D(s2, t).x - 0.5;
  return float4(y + 1.596 * cr, y - 0.813 * cr - 0.392 * cb, y + 2.017 * cb, 1); }

// Things in the stand-in level: no light and no texture, only sides of different
// brightness and squares of 2 x 2 on what lies flat.
float4 world[4] : register(c178);  float4 view[4] : register(c239);
void vs_world(float3 p : POSITION0, out float4 o : POSITION, out float3 t : TEXCOORD0)
{ float4 w = p.x * world[0] + p.y * world[1] + p.z * world[2] + world[3];
  o = w.x * view[0] + w.y * view[1] + w.z * view[2] + w.w * view[3]; t = p; }
float4 ps_world(float3 p : TEXCOORD0) : COLOR0
{ float3 n = abs(normalize(cross(ddx(p), ddy(p))));
  float2 q = floor(p.xz / 2); float square = n.y > 0.7 ? abs(fmod(q.x + q.y, 2)) : 1;
  return float4(float3(0.5, 0.6, 0.35) * (0.5 + 0.3 * n.y + 0.5 * n.x) * (0.6 + 0.4 * square), 1); }
