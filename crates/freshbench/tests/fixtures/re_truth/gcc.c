/* RE-truth golden fixture for GCC and GNU as (compiled at -O2). Static only.
 * Covers what clang does not emit:
 * - main in .text.startup calling a static function in .text: GNU as writes a
 *   PC32/PLT32 against the .text section symbol, which only the call opcode
 *   tells from an address;
 * - section anchors (ARM, AArch64): touch_far reaches a_far through the
 *   anchor of the static block, at anchor + a displacement in a later
 *   instruction;
 * - a pointer one past the end of an array (past_x: x + 3, y may follow). */
extern int ext_put(const char *s);
extern void ext_exit(int code) __attribute__((noreturn));

static char x[3];
static char y[4];
static int a_first;
static int pad[64];
static int a_far;

static __attribute__((noinline)) int helper(int v) { return v * 3 + x[0] + a_first; }

__attribute__((noinline)) int touch_far(int v) {
    a_far += v;
    return a_far;
}

__attribute__((noinline)) char *past_x(void) { return x + 3; }

/* writes every static, so none is folded to a constant */
__attribute__((noinline)) void set_all(int v) {
    x[1] = (char)v;
    y[2] = (char)v;
    a_first = v;
    pad[v & 63] = v;
}

__attribute__((noinline)) int checked(int v) {
    if (__builtin_expect(v < 0, 0)) {
        ext_put("negative");
        ext_exit(2);
    }
    return helper(v) + y[1] + pad[v & 63];
}

int main(int argc, char **argv) {
    (void)argv;
    set_all(argc);
    return helper(argc) + checked(argc) + touch_far(argc) + (past_x() != 0);
}

void _start(void) { ext_exit(main(1, 0)); }
