// Exercises every way the C++ runtime leaves and re-enters a function.
#include <windows.h>
#include <setjmp.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECKPOINT(...) (printf(__VA_ARGS__), printf("\n"), fflush(stdout))

struct Noisy {
    const char* name;
    explicit Noisy(const char* n) : name(n) { CHECKPOINT("  +%s", name); }
    ~Noisy() { CHECKPOINT("  -%s", name); }
};
struct Base { int v; explicit Base(int v) : v(v) {} virtual ~Base() {} virtual const char* what() const { return "Base"; } };
struct Derived : Base { explicit Derived(int v) : Base(v) {} const char* what() const override { return "Derived"; } };
struct Big { int data[64]; Big() { for (int i = 0; i < 64; i++) data[i] = i * i; } Big(const Big& o) { memcpy(data, o.data, sizeof data); data[0] = 7; } };

__declspec(noinline) void thrower(int kind) {
    Noisy n("thrower");
    switch (kind) {
    case 0: throw 42;
    case 1: throw Derived(5);
    case 2: throw "text";
    case 3: throw Big();
    case 4: throw 2.5;
    case 5: throw static_cast<Base*>(new Derived(9));
    }
    CHECKPOINT("  no throw");
}

__declspec(noinline) int catcher(int kind) {
    int local = 100 + kind;
    double keep = kind * 1.5;
    Noisy n("catcher");
    try {
        Noisy inner("inner");
        thrower(kind);
        local++;
    } catch (int v) {
        CHECKPOINT("  int %d local %d", v, local);
        local += v;
    } catch (Base& b) {
        CHECKPOINT("  %s %d local %d", b.what(), b.v, local);
        local += b.v;
    } catch (const char* s) {
        CHECKPOINT("  string %s", s);
        return -local;
    } catch (const Big& b) {
        CHECKPOINT("  big %d %d", b.data[0], b.data[63]);
    } catch (Base* p) {
        CHECKPOINT("  pointer %s", p->what());
        delete p;
    } catch (...) {
        CHECKPOINT("  something else");
    }
    CHECKPOINT("  after, keep %.2f", keep);
    return local;
}

__declspec(noinline) void rethrower() {
    try { thrower(1); } catch (Derived& d) { d.v = 77; CHECKPOINT("  rethrow"); throw; }
}
__declspec(noinline) int nested() {
    int r = 0;
    try {
        try { rethrower(); } catch (Base& b) {
            r = b.v;
            try { throw r + 1; } catch (int v) { r += v; }
            throw "from the catch block";
        }
    } catch (const char* s) { CHECKPOINT("  outer got %s, r %d", s, r); r *= 2; }
    return r;
}
__declspec(noinline) int loop_catches() {
    int sum = 0;
    for (int i = 0; i < 1000; i++) {
        try { if (i % 3 == 0) throw i; sum += 1; } catch (int v) { sum += v; if (v % 2) continue; sum -= 1; }
    }
    return sum;
}
__declspec(noinline) int recursive(int depth) {
    try {
        if (depth == 0) throw 1;
        return recursive(depth - 1);
    } catch (int v) {
        if (depth < 5) throw v + depth;
        return v * 1000 + depth;
    }
}
struct Member { Member() { throw 13; } };
struct Holder { Noisy a; Member m; Holder() try : a("holder.a") {} catch (int v) { CHECKPOINT("  constructor caught %d", v); throw v * 2; } };

int filter(unsigned code, EXCEPTION_POINTERS* p, const char* where) {
    CHECKPOINT("  filter %s code %08x flags %lx params %lu", where, code, p->ExceptionRecord->ExceptionFlags & 1, p->ExceptionRecord->NumberParameters);
    return EXCEPTION_EXECUTE_HANDLER;
}
__declspec(noinline) int divide(int a, volatile int b) { return a / b; }
__declspec(noinline) int seh(int kind) {
    volatile int state = 1;
    __try {
        __try {
            state = 2;
            if (kind == 0) *(volatile int*)16 = 5;
            if (kind == 1) state = *(volatile int*)32;
            if (kind == 2) { ULONG_PTR a[2] = {11, 22}; RaiseException(0xE0001234, 0, 2, a); }
            if (kind == 3) state = divide(1000, 0);
            state = 3;
        } __finally {
            CHECKPOINT("  finally abnormal %d state %d", AbnormalTermination() != 0, state);
        }
    } __except (filter(GetExceptionCode(), GetExceptionInformation(), "seh")) {
        CHECKPOINT("  handled %08lx state %d", GetExceptionCode(), state);
        state = -state;
    }
    return state;
}
int fix(EXCEPTION_POINTERS* p, void* page) {
    if (p->ExceptionRecord->ExceptionCode != EXCEPTION_ACCESS_VIOLATION) return EXCEPTION_CONTINUE_SEARCH;
    DWORD old;
    CHECKPOINT("  writing %d", (int)p->ExceptionRecord->ExceptionInformation[0]);
    VirtualProtect(page, 4096, PAGE_READWRITE, &old);
    return EXCEPTION_CONTINUE_EXECUTION;
}
__declspec(noinline) int resumes() {
    int* page = (int*)VirtualAlloc(0, 4096, MEM_COMMIT | MEM_RESERVE, PAGE_READONLY);
    __try { page[3] = 99; page[4] = 1; } __except (fix(GetExceptionInformation(), page)) { CHECKPOINT("  wrong"); }
    int r = page[3] + page[4];
    VirtualFree(page, 0, MEM_RELEASE);
    return r;
}
__declspec(noinline) int continues() {
    __try { RaiseException(0xE0000001, 0, 0, 0); return 1; } __except (EXCEPTION_CONTINUE_EXECUTION) { return 2; }
}
// A filter that itself faults, and a finally block that throws.
int bad_filter() { __try { *(volatile int*)8 = 1; } __except (EXCEPTION_EXECUTE_HANDLER) { CHECKPOINT("  fault inside the filter"); } return EXCEPTION_EXECUTE_HANDLER; }
__declspec(noinline) int nested_seh() {
    __try { *(volatile int*)4 = 1; } __except (bad_filter()) { return 6; }
    return 0;
}
__declspec(noinline) int collided() {
    volatile int r = 0;
    __try {
        __try { RaiseException(0xE0000002, 0, 0, 0); }
        __finally { r += 1; RaiseException(0xE0000003, 0, 0, 0); }
    } __except (EXCEPTION_EXECUTE_HANDLER) { r += (GetExceptionCode() & 0xf) * 10; }
    return r;
}
__declspec(noinline) int cpp_through_seh() {
    __try { thrower(4); } __except (filter(GetExceptionCode(), GetExceptionInformation(), "c++")) { return 8; }
    return 0;
}

jmp_buf env, outer_env;
int counter;
__declspec(noinline) void jump(int depth, int v) { char pad[200]; memset(pad, depth, sizeof pad); if (depth) jump(depth - 1, v + pad[3] * 0); longjmp(env, v); }
__declspec(noinline) int jumps() {
    volatile int n = 0;
    int r = setjmp(env);
    if (r < 5) { n += r; jump(r, r + 1); }
    return n * 100 + r;
}
__declspec(noinline) void through_finally() { __try { longjmp(outer_env, 3); } __finally { counter++; } }
#pragma warning(disable : 4611)
__declspec(noinline) int jump_out() { if (int r = setjmp(outer_env)) return r * 10 + counter; through_finally(); return 0; }

// Exceptions that start in a callback called by Windows and are caught inside it.
BOOL CALLBACK on_locale(char* name) {
    static int calls;
    try { throw ++calls; } catch (int v) { if (v == 1) CHECKPOINT("  callback caught %d", v); return v < 3; }
}
int __cdecl order(const void* a, const void* b) { return *(int*)a - *(int*)b; }
int __cdecl throwing_order(const void*, const void*) { throw 21; }

__declspec(noinline) int fault_at(int n) {
    __try { *(volatile int*)n = 1; } __except (EXCEPTION_EXECUTE_HANDLER) { return 1000; }
    return 0;
}
DWORD WINAPI worker(void* p) {
    int n = (int)(INT_PTR)p, r = 0;
    for (int i = 0; i < 200; i++) { try { if (i & 1) throw n; r++; } catch (int v) { r += v; } }
    return r + fault_at(n);
}

int main() {
    for (int k = 0; k <= 6; k++) CHECKPOINT("catcher %d -> %d", k, catcher(k));
    CHECKPOINT("nested %d", nested());
    CHECKPOINT("loop %d", loop_catches());
    CHECKPOINT("recursive %d", recursive(9));
    try { Holder h; } catch (int v) { CHECKPOINT("holder %d", v); }
    for (int k = 0; k <= 4; k++) CHECKPOINT("seh %d -> %d", k, seh(k));
    CHECKPOINT("resumes %d", resumes());
    CHECKPOINT("continues %d", continues());
    CHECKPOINT("nested seh %d", nested_seh());
    CHECKPOINT("collided %d", collided());
    CHECKPOINT("c++ through seh %d", cpp_through_seh());
    CHECKPOINT("jumps %d", jumps());
    CHECKPOINT("jump out %d", jump_out());
    EnumSystemLocalesA(on_locale, LCID_INSTALLED);
    int list[] = {5, 3, 9, 1, 7, 2, 8};
    qsort(list, 7, 4, order);
    for (int v : list) printf("%d ", v);
    try { qsort(list, 7, 4, throwing_order); } catch (int v) { CHECKPOINT("qsort threw %d", v); }
    HANDLE t[4]; DWORD total = 0;
    for (int i = 0; i < 4; i++) t[i] = CreateThread(0, 0, worker, (void*)(INT_PTR)(i + 1), 0, 0);
    WaitForMultipleObjects(4, t, TRUE, INFINITE);
    for (HANDLE h : t) { DWORD r; GetExitCodeThread(h, &r); total += r; }
    CHECKPOINT("threads %lu", total);
    return 3;
}
