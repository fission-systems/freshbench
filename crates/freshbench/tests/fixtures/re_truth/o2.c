/* RE-truth golden fixture, optimized translation unit (compiled at -O2).
 * Static only: the binaries built from it are read, never run.
 * Covers: tail calls, a dense switch (an x86 jump table), a function-pointer
 * table (address-taken functions), a static callee in the same section (a
 * call with no relocation, restored by DW_TAG_call_site on x86 and AArch64),
 * imports through the PLT, globals and string literals. */
extern int ext_put(const char *s);
extern void ext_exit(int code) __attribute__((noreturn));
extern int o0_caller(int x);

int g_total;
static int s_hits;
const char *const g_names[2] = {"even", "odd"};

__attribute__((noinline)) int add(int a, int b) { return a + b; }
__attribute__((noinline)) int sub(int a, int b) { return a - b; }
__attribute__((noinline)) int mul(int a, int b) { return a * b; }
int (*const ops[3])(int, int) = {add, sub, mul};

static __attribute__((noinline)) int twice(int x) { return x * 2 + s_hits; }

__attribute__((noinline)) int classify(int k) {
    switch (k) {
    case 0: return add(k, 3);
    case 1: return ext_put("one");
    case 2: return mul(k, 7) + 1;
    case 3: return s_hits += 5;
    case 4: return g_total - 9;
    case 5: return sub(k, 11) * 3;
    case 6: return twice(k) + 2;
    case 7: return ext_put(g_names[k & 1]);
    default: return -1;
    }
}

__attribute__((noinline)) int tail_add(int x) { return add(x, 1); }
__attribute__((noinline)) int apply(int i, int a, int b) { return ops[i](a, b) + 1; }
__attribute__((noinline, noreturn)) void die(int code) {
    ext_put("fatal");
    ext_exit(code);
}

void _start(void) {
    int r = classify(g_total) + tail_add(2) + apply(g_total & 1, 4, 5) + o0_caller(3);
    g_total = r + twice(r);
    if (r == 42)
        die(r);
    ext_exit(0);
}
