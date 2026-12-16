/* RE-truth golden fixture, unoptimized translation unit (compiled at -O0).
 * At -O0 there are no DW_TAG_call_site entries, and a call to a static
 * function in the same section is resolved by the assembler without a
 * relocation: o0_caller -> s_helper is in no metadata, so the objdump audit
 * must mark o0_caller truth_incomplete (RFC 5.2). */
extern int ext_put(const char *s);

static int s_count;

static int s_helper(int x) { return x + s_count; }

int o0_caller(int x) {
    s_count += x;
    if (x > 2)
        ext_put("o0");
    return s_helper(x) + s_helper(x + 1);
}
