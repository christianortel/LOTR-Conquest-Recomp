// Decodes videos with the game's own Bink library and saves some frames.
// Arguments: every how many frames to save one, then the files.
#include <windows.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

struct Bink { unsigned width, height, frames, frame, last, rate, rate_div, error; };
#define IMPORT extern "C" __declspec(dllimport)
IMPORT Bink* __stdcall _BinkOpen(const char*, unsigned);
IMPORT int __stdcall _BinkDoFrame(Bink*);
IMPORT void __stdcall _BinkNextFrame(Bink*);
IMPORT int __stdcall _BinkCopyToBuffer(Bink*, void*, int, unsigned, unsigned, unsigned, unsigned);
IMPORT void __stdcall _BinkClose(Bink*);
IMPORT char* __stdcall _BinkGetError();

int main(int argc, char** argv) {
    int every = atoi(getenv("EVERY") ? getenv("EVERY") : "50");
    WIN32_FIND_DATAA found;
    HANDLE list = FindFirstFileA("*.bik", &found);
    if (list == INVALID_HANDLE_VALUE) return puts("no videos"), 1;
    do {
        Bink* b = _BinkOpen(found.cFileName, 0);
        if (!b) { printf("%s: %s\n", found.cFileName, _BinkGetError()); return 1; }
        printf("%s: %u x %u, %u frames, %.3f per second\n", found.cFileName, b->width, b->height, b->frames, (double)b->rate / b->rate_div);
        int row = b->width * 4, size = row * b->height;
        unsigned char* pixels = (unsigned char*)malloc(size);
        unsigned total = 0;
        DWORD start = GetTickCount();
        for (unsigned n = 1; n <= b->frames; n++) {
            _BinkDoFrame(b);
            _BinkCopyToBuffer(b, pixels, row, b->height, 0, 0, 3);
            unsigned h = 2166136261u;
            for (int i = 0; i < size; i += 4) h = (h ^ (*(unsigned*)(pixels + i) & 0xffffff)) * 16777619u;
            total = total * 31 + h;
            if (n % every == 0) {
                char name[300]; sprintf(name, "%s-%03u.bmp", found.cFileName, n);
                BITMAPFILEHEADER f = {0x4d42, 54 + size, 0, 0, 54};
                BITMAPINFOHEADER i = {40, b->width, -(int)b->height, 1, 32};
                FILE* out = fopen(name, "wb");
                fwrite(&f, 1, 14, out); fwrite(&i, 1, 40, out); fwrite(pixels, 1, size, out); fclose(out);
            }
            if (n < b->frames) _BinkNextFrame(b);
        }
        printf("  all frames %08x\n", total);
        fprintf(stderr, "%u frames took %lu ms\n", b->frames, GetTickCount() - start);
        free(pixels);
        _BinkClose(b);
    } while (FindNextFileA(list, &found));
    return 0;
}
