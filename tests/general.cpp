// General code: arithmetic, floating point, strings, tables, files.
#include <windows.h>
#include <algorithm>
#include <map>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <string>
#include <vector>

template <class T> __declspec(noinline) void ints(const char* name, T a, T b) {
    printf("%s %lld %lld: %lld %lld %lld", name, (long long)a, (long long)b, (long long)(T)(a + b), (long long)(T)(a - b), (long long)(T)(a * b));
    if (b) printf(" %lld %lld", (long long)(T)(a / b), (long long)(T)(a % b));
    printf(" %lld %lld %d %d\n", (long long)(T)(a << (b & 7)), (long long)(T)(a >> (b & 7)), a < b, a == b);
}
__declspec(noinline) void floats(double x) {
    float f = (float)x;
    printf("%.17g: %.17g %.17g %.17g %.17g %.17g %.17g\n", x, sin(x), cos(x), tan(x), atan(x), exp(x / 10), sqrt(fabs(x)));
    printf("  %.17g %.17g %.17g %.17g %.17g\n", log(fabs(x) + 1), pow(fabs(x), 1.3), floor(x), ceil(x), fmod(x, 1.7));
    printf("  %.9g %.9g %.9g %.9g %d %u %lld\n", sinf(f), powf(fabsf(f), 0.7f), f * f + 1.0f / 3, atan2f(f, 2.0f), (int)x, (unsigned)fabs(x), (long long)(x * 1e6));
    printf("  %.17g %.17g %.17g %.17g\n", asin(x / 200), acos(x / 200), sinh(x / 50), log10(fabs(x) + 2));
}
__declspec(noinline) int choose(int v) {
    switch (v) { case 0: return 11; case 1: return 17; case 2: return 5; case 3: return 90; case 4: return 2; case 5: return 44; case 6: return 6; case 200: return 1; case 201: return 3; case 202: return 9; case 203: return 12; default: return -1; }
}
__declspec(noinline) int sum(int n, ...) { va_list a; va_start(a, n); int s = 0; while (n--) s += va_arg(a, int); va_end(a); return s; }
struct Shape { virtual double area() const = 0; virtual ~Shape() {} };
struct Square : Shape { double s; Square(double s) : s(s) {} double area() const override { return s * s; } };
struct Circle : Shape { double r; Circle(double r) : r(r) {} double area() const override { return 3.14159 * r * r; } };

// A jump table without a check of the upper end; the compare with 9 in front of
// it is not one.
__declspec(noinline) int option(int n, volatile int* v) {
    if (n <= 3) *v += 1;
    if (n == 9) *v += 100;
    switch (n) {
    case 0: *v ^= 11; return 5; case 1: *v *= 3; return *v; case 2: *v -= 7; return 1; case 3: *v |= 64; return *v + 2; case 4: *v += 19; return 8;
    case 5: *v <<= 1; return 3; case 6: *v = ~*v; return 9; case 7: *v &= 0xfff; return *v; case 8: *v += *v; return 4; case 9: *v ^= 0x55; return 6;
    case 10: *v -= 1000; return 2; case 11: *v *= 5; return 7; case 12: *v >>= 2; return *v; case 13: *v ^= 0x1234; return 12; case 14: *v += 77; return 13;
    case 15: *v = -*v; return 14; case 16: *v |= 1; return *v * 2; default: __assume(0);
    }
}

int main() {
    const int v[] = {0, 1, -1, 7, -128, 32767, -32768, 123456789, INT_MIN + 1, INT_MAX};
    for (int a : v) for (int b : v) {
        ints<signed char>("i8", (signed char)a, (signed char)b); ints<unsigned short>("u16", (unsigned short)a, (unsigned short)b);
        ints<int>("i32", a, b); ints<unsigned>("u32", a, b);
        ints<long long>("i64", a * 5000000001LL, b * 3LL); ints<unsigned long long>("u64", a * 5000000001LL, b * 3LL);
    }
    for (double x : {0.0, 1.0, -1.0, 0.1, 3.5, -7.25, 99.999, 1e-9, 100.0}) floats(x);
    for (int i = -1; i < 9; i++) printf("%d ", choose(i));
    for (int i = 199; i < 205; i++) printf("%d ", choose(i));
    printf("%d\n", sum(5, 1, 2, 3, 4, 5));
    std::map<std::string, int> words;
    std::string text = "one ring to rule them all one ring to find them one ring to bring them all", word;
    for (char c : text + " ") if (c == ' ') { words[word]++; word.clear(); } else word += c;
    for (auto& w : words) printf("%s=%d ", w.first.c_str(), w.second);
    std::vector<int> n;
    unsigned seed = 12345;
    for (int i = 0; i < 1000; i++) n.push_back((seed = seed * 1103515245 + 12345) >> 16 & 0x7fff);
    std::sort(n.begin(), n.end());
    unsigned h = 0; for (int x : n) h = h * 31 + x;
    printf("\n%u %d %d\n", h, n[0], n[999]);
    std::vector<Shape*> shapes = {new Square(3), new Circle(2), new Square(1.5)};
    double area = 0; for (Shape* s : shapes) { area += s->area(); delete s; }
    printf("%.6f %e %g %a\n", area, area, area * 1e20, area);
    char buffer[300]; memset(buffer, 'x', 299); buffer[299] = 0; memmove(buffer + 3, buffer, 200); memcpy(buffer, "abcdefg", 7);
    printf("%u %.20s %d %s\n", (unsigned)strlen(buffer), buffer, strcmp(buffer, "abcdefh"), strstr(buffer, "gxx") ? "found" : "missing");
    float m[4][4], r[4][4];
    for (int i = 0; i < 16; i++) m[i / 4][i % 4] = i * 0.37f - 2;
    for (int i = 0; i < 4; i++) for (int j = 0; j < 4; j++) { r[i][j] = 0; for (int k = 0; k < 4; k++) r[i][j] += m[i][k] * m[k][j]; }
    for (auto& row : r) printf("%.6f %.6f %.6f %.6f\n", row[0], row[1], row[2], row[3]);
    double parsed; int whole; sscanf("  -12.5e3 77", "%lf %d", &parsed, &whole); printf("%g %d %ld %g\n", parsed, whole, strtol("0x1f", 0, 0), atof("3.25"));
    FILE* f = fopen("general.tmp", "wb"); for (int i = 0; i < 5000; i++) fprintf(f, "%d,", i); fclose(f);
    f = fopen("general.tmp", "rb"); fseek(f, 0, SEEK_END); long size = ftell(f); fseek(f, 1000, SEEK_SET); int c = fgetc(f); fclose(f); remove("general.tmp");
    printf("%ld %d\n", size, c);
    int state = 1; for (int i = 0; i < 17; i++) printf("%d ", option(i, &state)); printf("%d\n", state);
    return 0;
}
