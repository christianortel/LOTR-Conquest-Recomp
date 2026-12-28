// Instructions the random comparison cannot cover: ones that use the stack,
// change modes, address memory in unusual ways or pass flags to a caller.
#include <windows.h>
#include <initializer_list>
#include <intrin.h>
#include <stdio.h>
#include <string.h>

__declspec(naked) void sets_flags() { __asm { cmp eax, edx  __asm ret } }
__declspec(naked) int reads_flags() {
    __asm {
        jz equal
        mov eax, 5
        ret
    equal:
        mov eax, 6
        ret
    }
}
__declspec(naked) int passes_through() { __asm { mov ecx, 1  __asm jmp reads_flags } }
__declspec(naked) int __cdecl across(int a, int b) {
    __asm {
        mov eax, [esp + 4]
        mov edx, [esp + 8]
        call sets_flags
        jb below
        call reads_flags
        ret
    below:
        cmp edx, 9
        call passes_through
        neg eax
        ret
    }
}

// These use ebx, which the compiler may need for its own frame.
__declspec(naked) unsigned __cdecl translate(const unsigned char* table, unsigned v) {
    __asm {
        push ebx
        mov ebx, [esp + 8]
        mov eax, [esp + 12]
        xlat
        pop ebx
        ret
    }
}
__declspec(naked) unsigned __cdecl push_all(unsigned* out) {
    __asm {
        push ebx
        push esi
        push edi
        mov edi, [esp + 16]
        mov eax, 1
        mov ecx, 2
        mov edx, 3
        mov ebx, 4
        mov esi, 6
        pushad
        mov esi, esp
        mov ecx, 8
        rep movsd
        popad
        lea eax, [eax + ecx * 2]
        pop edi
        pop esi
        pop ebx
        ret
    }
}

int main() {
    unsigned bits[8] = {}, r, f1, f2;
    for (int i : {0, 5, 37, 64, 100, 127}) __asm { lea ecx, bits  __asm mov eax, i  __asm bts [ecx], eax }
    for (int i : {-1, -33, -128}) __asm { lea ecx, bits + 16  __asm mov eax, i  __asm btc [ecx], eax }
    __asm { mov eax, 37  __asm btr bits, eax  __asm sbb edx, edx  __asm mov eax, 38  __asm bt bits, eax  __asm sbb edx, 0  __asm mov r, edx }
    for (unsigned b : bits) printf("%08x ", b);
    printf("%d\n", (int)r);
    unsigned char table[256]; for (int i = 0; i < 256; i++) table[i] = (unsigned char)(i * 7 + 3);
    r = translate(table, 0x12345680);
    printf("%08x\n", r);
    __asm { mov eax, 0x80000000  __asm add eax, eax  __asm pushfd  __asm pop f1  __asm push 0x8d5  __asm popfd  __asm pushfd  __asm pop f2 }
    printf("%03x %03x\n", f1 & 0x8c5, f2 & 0x8c5);
    __asm { pushfd  __asm pop eax  __asm mov ecx, eax  __asm xor eax, 0x200000  __asm push eax  __asm popfd  __asm pushfd  __asm pop eax  __asm xor eax, ecx  __asm push ecx  __asm popfd  __asm mov r, eax }
    printf("cpuid %x\n", r & 0x200000);
    char s[] = "0123456789abcdef", d[32] = {};
    __asm { std  __asm lea esi, s + 15  __asm lea edi, d + 15  __asm mov ecx, 16  __asm rep movsb  __asm cld }
    __asm { lea edi, d  __asm mov ecx, 32  __asm mov al, '9'  __asm repne scasb  __asm mov r, ecx }
    printf("%s %u\n", d, r);
    __asm { lea esi, s  __asm lea edi, d  __asm mov byte ptr d[11], 'X'  __asm mov ecx, 16  __asm repe cmpsb  __asm sbb eax, eax  __asm lea eax, [eax * 2 + ecx]  __asm mov r, eax }
    printf("%u\n", r);
    unsigned a[8]; r = push_all(a);
    printf("%d %u %u %u %u %u %u\n", a[0] == (unsigned)(UINT_PTR)a, a[1], a[4], a[5], a[6], a[7], r);
    unsigned csr, old = _mm_getcsr(); _mm_setcsr(old | 0x8040); csr = _mm_getcsr(); _mm_setcsr(old); printf("%x\n", csr & 0xffc0);
    unsigned short cw, was, sw; unsigned env[7]; double x = 1, y = 3; float z; int whole; long long big;
    __asm { fnstcw was  __asm mov cw, 0x0f7f  __asm fldcw cw  __asm fld x  __asm fdiv y  __asm fst z  __asm fistp whole  __asm fld y  __asm fsqrt  __asm fnstenv env  __asm fldenv env  __asm fistp big  __asm fnclex  __asm fldcw was }
    printf("%.9g %d %lld %04x %04x\n", z, whole, big, env[0] & 0xffff, env[1] & 0xffff);
    unsigned char unit[108]; double third = 1.0 / 3, first, second; unsigned short fresh, again; int top;
    __asm { fnstcw was  __asm mov cw, 0x0f7f  __asm fldcw cw  __asm fldpi  __asm fld third  __asm fnsave unit  __asm fnstcw fresh  __asm fld1  __asm fstp first  __asm frstor unit  __asm fnstcw again  __asm fnstsw sw  __asm fstp first  __asm fstp second  __asm fldcw was }
    top = sw >> 11 & 7;
    printf("%.17g %.17g %04x %04x %d ", first, second, fresh, again, top);
    for (int i = 0; i < 20; i++) printf("%02x", unit[28 + i]);
    printf(" %04x\n", unit[0] | unit[1] << 8);
    const char* names[] = {"zero", "normal", "infinite", "nan", "denormal", "negative"}; double kinds[] = {0, 1.5, 1e308 * 10, -(1e308 * 10) * 0, 5e-324, -2.5};
    for (int i = 0; i < 6; i++) { double k = kinds[i]; __asm { fld k  __asm fxam  __asm fnstsw sw  __asm fstp st(0) } printf("%s %04x ", names[i], sw & 0x4700); }
    for (int i = 0; i < 4; i++) printf("%d ", across(i * 4, i % 2 ? 9 : 4));
    int depth; __asm { mov eax, esp  __asm enter 32, 0  __asm mov dword ptr [ebp - 32], 77  __asm mov ecx, [esp]  __asm leave  __asm sub eax, esp  __asm add eax, ecx  __asm mov depth, eax }
    __asm {
        call here
    here:
        pop eax
        call there
    there:
        pop ecx
        sub ecx, eax
        mov r, ecx
    }
    printf("\n%d %u\n", depth, r);
    __m64 m = _mm_set_pi16(30000, -30000, 100, -5), n = _mm_set_pi16(10000, -10000, 7, 9);
    long long o[6]; *(__m64*)&o[0] = _mm_adds_pi16(m, n); *(__m64*)&o[1] = _mm_subs_pu8(m, n); *(__m64*)&o[2] = _mm_packs_pu16(m, n); *(__m64*)&o[3] = _mm_madd_pi16(m, n); *(__m64*)&o[4] = _mm_shuffle_pi16(m, 0x1b); *(__m64*)&o[5] = _mm_mulhi_pi16(m, n); _mm_empty();
    for (long long v : o) printf("%016llx ", v);
    LONG shared = 5; _InterlockedExchangeAdd(&shared, 3); _InterlockedCompareExchange(&shared, 20, 8); long long wide = 7; _InterlockedCompareExchange64(&wide, 1LL << 40, 7);
    printf("\n%ld %lld %u %u %d\n", shared, wide, _byteswap_ulong(0x01020304), _rotl(0x80000001, 5), (int)strcspn("hello world", " w") + (int)strspn("aabbc", "ab") * 100 + (strpbrk("one,two", ",;") ? 1000 : 0));
    return 0;
}
