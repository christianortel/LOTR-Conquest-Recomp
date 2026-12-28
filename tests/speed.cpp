// Times typical game work, to compare the translation with the original.
#include <windows.h>
#include <algorithm>
#include <map>
#include <math.h>
#include <stdio.h>
#include <string.h>
#include <vector>
#include <xmmintrin.h>

static double now() { LARGE_INTEGER c, f; QueryPerformanceCounter(&c); QueryPerformanceFrequency(&f); return c.QuadPart * 1000.0 / f.QuadPart; }
template <class F> __declspec(noinline) void time(const char* name, F work) {
    double best = 1e9; unsigned r = 0;
    for (int i = 0; i < 5; i++) { double t = now(); r = work(); best = min(best, now() - t); }
    printf("%-10s %8.2f ms  %08x\n", name, best, r);
}
struct Node { virtual int visit(int d) = 0; Node* next; int v; };
struct A : Node { __declspec(noinline) int visit(int d) override { return v + d; } };
struct B : Node { __declspec(noinline) int visit(int d) override { return v ^ d; } };
__declspec(noinline) void multiply(const __m128* a, const __m128* b, __m128* o) {
    for (int i = 0; i < 4; i++) { __m128 r = b[i]; o[i] = _mm_add_ps(_mm_add_ps(_mm_mul_ps(_mm_shuffle_ps(r, r, 0), a[0]), _mm_mul_ps(_mm_shuffle_ps(r, r, 0x55), a[1])), _mm_add_ps(_mm_mul_ps(_mm_shuffle_ps(r, r, 0xaa), a[2]), _mm_mul_ps(_mm_shuffle_ps(r, r, 0xff), a[3]))); }
}
int main() {
    time("integers", [] { unsigned h = 1; for (unsigned i = 0; i < 20000000; i++) h = (h ^ i) * 16777619u + (h >> 13); return h; });
    time("vectors", [] { static __m128 m[3][4]; for (int i = 0; i < 48; i++) ((float*)m)[i] = i % 5 * 0.25f; for (int i = 0; i < 1000000; i++) { multiply(m[0], m[1], m[2]); m[1][i & 3] = _mm_mul_ps(m[2][i & 3], _mm_set1_ps(0.3f)); } return *(unsigned*)&m[2]; });
    time("scalars", [] { float x = 1, y = 2, s = 0; for (int i = 0; i < 5000000; i++) { float d = sqrtf(x * x + y * y); x = x / d + 0.5f; y = y * 0.99f + d * 0.01f; s += x; } return *(unsigned*)&s; });
    time("x87", [] { volatile double k = 1.0001; double x = 1; for (int i = 0; i < 1000000; i++) x = sin(x) * k + floor(x); float f = (float)x; return *(unsigned*)&f; });
    time("virtual", [] { static A a[1000]; static B b[1000]; Node* list = 0; for (int i = 0; i < 1000; i++) { a[i].v = i; b[i].v = i * 3; a[i].next = list; b[i].next = &a[i]; list = &b[i]; } int s = 0; for (int r = 0; r < 2000; r++) for (Node* n = list; n; n = n->next) s = n->visit(s); return (unsigned)s; });
    time("sort", [] { std::vector<int> v; unsigned s = 1; for (int i = 0; i < 300000; i++) v.push_back((s = s * 1103515245 + 12345) >> 8); std::sort(v.begin(), v.end()); return (unsigned)v[1000]; });
    time("map", [] { std::map<int, int> m; unsigned s = 1; for (int i = 0; i < 100000; i++) m[(s = s * 1103515245 + 12345) >> 12]++; return (unsigned)m.size(); });
    time("copies", [] { static char a[1 << 20], b[1 << 20]; for (int i = 0; i < 500; i++) { memcpy(b, a + (i & 15), (1 << 20) - 16); memset(a, i, 5000); } return (unsigned)b[77]; });
    time("small", [] { static char a[64], b[64]; unsigned s = 0; for (int i = 0; i < 5000000; i++) { memcpy(b, a, 4 + (i & 31)); a[i & 31]++; s += b[i & 31]; } return s; });
    time("strings", [] { char t[100]; unsigned s = 0; for (int i = 0; i < 200000; i++) { sprintf(t, "%d %s %.2f", i, "ring", i * 0.5); s += strlen(t) + t[2]; } return s; });
    return 0;
}
