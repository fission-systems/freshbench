// A function gcc -O2 splits into a hot part and a cold part (`f` and `f.cold`):
// one DIE with DW_AT_ranges, the hot range listed first although the cold part
// has the lower address. Never run: freestanding, linked only to carry DWARF.
volatile int g;
__attribute__((cold, noinline)) void rare(int x) { g = x * 2; }
__attribute__((noinline)) int f(int a, int b)
{
    if (__builtin_expect(a == 12345, 0)) {
        rare(a);
        rare(b);
        g = a + b;
        rare(g);
    }
    g = a;
    return a + b;
}
int main() { return f(1, 2); }
