/* Compiler clones and a hot/cold split, as gcc -O2 -fipa-cp-clone emits them
   (tests/fixtures/clones/README.md). Never run: freestanding, linked only to
   carry DWARF and a symbol table. Valid as C and as C++. */
volatile int g;

/* called only as scale(x, 3): only scale.constprop.0 is emitted, branch-free,
   for a source function with a branch */
static int __attribute__((noinline)) scale(int x, int k)
{
    if (k > 2)
        return x * k;
    return -x;
}

/* called with a constant and through a pointer: the function itself and its
   constprop clone are both emitted */
static int __attribute__((noinline)) both(int x, int k)
{
    int s = 0;
    for (int i = 0; i < k; i++)
        s += x * i + g;
    return s;
}
int (*volatile fp)(int, int);
__attribute__((noinline)) int c1(int v) { return both(v, 4); }
__attribute__((noinline)) int c2(int v) { return both(v + 1, 4); }

__attribute__((cold, noinline)) void rare(int x) { g = x * 2; }

/* split into a hot part and a cold part (split.cold): DW_AT_ranges only */
__attribute__((noinline)) int split(int a, int b)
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

int main(void)
{
    int v = g;
    fp = both;
    return scale(v, 3) + c1(v) + c2(v) + fp(v, v) + split(v, 2);
}
