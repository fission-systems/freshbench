/* FreshBench shadow-stack plugin for qemu-user: the dynamic track's truth
 * (docs/rfc-dynamic-analysis.md sections 4.2 and 4.3).
 *
 * Read-only by contract: it reads registers and guest memory and never
 * writes either, never sets the PC and never filters a syscall. Review must
 * keep it so (ci/test_dynamic.py checks that no write API is named here).
 *
 * QEMU must run with -one-insn-per-tb: every translation block is one
 * instruction, so the callback below runs once per executed instruction.
 *
 * Arguments (all but out= and exe= optional):
 *   out=PATH     the record; opened once, before the guest runs
 *   unlink=on    remove PATH once opened (a FIFO the guest must not reach)
 *   exe=PATH     host path of the ELF file the guest runs (its module)
 *   interp=PATH  host path of its program interpreter
 *   stop=0xV     a stop at every activation of a virtual address of exe's
 *                ELF file (repeatable)
 *   stop=0xV@K   a stop at activation K (1 = the first) of that address only
 *                (repeatable; with stop=0xV for the same address, every
 *                activation stops)
 *   count=on     a count run: no S lines; at the end an H line for each stop
 *                address with its activations (RFC 4.4 chooses stops from it)
 *   budget=N     guest instruction budget; exhausting it is not_measured
 *   getrandom=seeded  the emulator answers getrandom(2) from -seed
 *                (ci/dynamic/qemu/getrandom-seed.patch); without it a
 *                getrandom call is an unpinned source
 *
 * Record, one event per line, hexadecimal addresses without 0x:
 *   V freshbench-shadow 1      format
 *   A <arch>                   x86_64, i386, aarch64 or arm
 *   I <sp>                     the stack pointer at the first instruction
 *   S <pc> <hit> <sp> <pc,ret,ret,...>   a stop: the stop PC, then each
 *                              caller's return address, innermost first
 *   K <pc> <next> <want>       a return to an address that is not the
 *                              shadow stack's top: a truth conflict
 *   N <reason> <detail>        the workload is not measured; the run ends
 *   G <reason>                 the record cannot be trusted (the guest
 *                              reached it, or the instrument failed); the
 *                              run ends
 *   H <vaddr> <activations>    count=on: how often the stop address given
 *                              as 0xV ran (each address once, sorted)
 *   C <ret>                    a call in the program executed with this
 *                              return address (each once, sorted): the
 *                              reader audits it against the program's
 *                              static truth
 *   X <name> <start> <end>     a module, [start, end); the first is the
 *                              program
 *   E <icount> <depth>         the run ended and the record is complete
 */
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <glib.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <qemu-plugin.h>

QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

enum arch { X86_64, I386, AARCH64, ARM };
static enum arch arch;
static int ptr;

/* syscall numbers of the guest ABI; -1 where the ABI has none */
struct sysno {
    int open, openat, close, mmap, mmap_pages, clone, fork, vfork, clone3;
    int rt_sigaction, sigaction, signal, socket, socketcall, time;
    int gettimeofday, clock_gettime, clock_gettime64, getrandom;
    int dup2, dup3, close_range;
    int tee, splice, copy_file_range, openat2, io_uring_setup;
};
static const struct sysno SYS[] = {
    [X86_64] = {2, 257, 3, 9, -1, 56, 57, 58, 435, 13, -1, -1, 41, -1, 201,
                96, 228, -1, 318, 33, 292, 436, 276, 275, 326, 437, 425},
    [I386] = {5, 295, 6, -1, 192, 120, 2, 190, 435, 174, 67, 48, 359, 102, 13,
              78, 265, 403, 355, 63, 330, 436, 315, 313, 377, 437, 425},
    [AARCH64] = {-1, 56, 57, 222, -1, 220, -1, -1, 435, 134, -1, -1, 198, -1,
                 -1, 169, 113, -1, 278, -1, 24, 436, 77, 76, 285, 437, 425},
    [ARM] = {5, 322, 6, -1, 192, 120, 2, 190, 435, 174, 67, -1, 281, -1, -1,
             78, 263, 403, 384, 63, 358, 436, 342, 340, 391, 437, 425},
};
#define SYS_IS(n, f) (SYS[arch].f >= 0 && (n) == SYS[arch].f)

enum kind { K_OTHER = 0, K_CALL = 1, K_RET = 2, K_UNPINNED = 4 };
struct insn { uint64_t pc, size; int kind; };

typedef struct { uint64_t ret, sp; } Frame;
static Frame *st;
static size_t depth, cap;

static FILE *out;
static int out_fd = -1;
static int finished, started, conflicted;
static uint64_t icount, budget;
static int getrandom_seeded;
static struct qemu_plugin_register *r_sp;

static char *exe_path, *interp_path;
/* a stop address: its activations so far, and which of them stop */
typedef struct {
    uint64_t vaddr;
    unsigned hits;
    int all;
    GHashTable *want;         /* activation numbers that stop */
} Stop;
static GHashTable *stop_args; /* exe virtual address -> Stop*, from stop= */
static GHashTable *stops;     /* absolute stop PC -> Stop* */
static int count_mode;

static int pend_call, pend_ret;
static uint64_t pend_fall, pend_retpc;

typedef struct { char *name; uint64_t start, end; int have_base; } Mod;
static GPtrArray *mods;       /* Mod*, in order of discovery */
static uint64_t exe_start, exe_end;
static GHashTable *fds;       /* guest fd -> path */
static GHashTable *calls;     /* return addresses of calls in the program */
static dev_t out_dev;
static ino_t out_ino;
static char *pend_path;
static int64_t pend_no = -1;
static uint64_t pend_a[6];

static void finish(void);

static uint64_t rd(struct qemu_plugin_register *r)
{
    GByteArray *b = g_byte_array_new();
    uint64_t v = 0;
    qemu_plugin_read_register(r, b);
    memcpy(&v, b->data, b->len < 8 ? b->len : 8);
    g_byte_array_free(b, TRUE);
    return v;
}

static int mem(uint64_t addr, void *dst, size_t len)
{
    GByteArray *b = g_byte_array_new();
    int ok = qemu_plugin_read_memory_vaddr(addr, b, len) && b->len >= len;
    if (ok) {
        memcpy(dst, b->data, len);
    }
    g_byte_array_free(b, TRUE);
    return ok;
}

static uint64_t word(uint64_t addr, int *ok)
{
    uint64_t v = 0;
    *ok = mem(addr, &v, ptr);
    return v;
}

static char *guest_str(uint64_t addr)
{
    GString *s = g_string_new(NULL);
    for (int i = 0; i < 4096; i++) {
        char c;
        if (!mem(addr + i, &c, 1) || !c) {
            break;
        }
        g_string_append_c(s, c);
    }
    return g_string_free(s, FALSE);
}

static void end_run(const char *tag, const char *reason, const char *detail)
{
    if (finished) {
        return;
    }
    if (detail) {
        fprintf(out, "%s %s %s\n", tag, reason, detail);
    } else {
        fprintf(out, "%s %s\n", tag, reason);
    }
    finish();
    exit(0);
}

static void add_mod(const char *path, uint64_t start, uint64_t end)
{
    Mod *m = g_new0(Mod, 1);
    m->name = g_path_get_basename(path);
    m->start = start;
    m->end = end;
    m->have_base = 1;
    g_ptr_array_add(mods, m);
}

/* The PT_LOAD extent and entry point of an ELF image read by `get`. */
typedef int (*reader)(void *ctx, uint64_t off, void *dst, size_t len);

static int elf_extent(reader get, void *ctx, uint64_t *lo, uint64_t *hi,
                      uint64_t *entry)
{
    unsigned char id[16];
    if (!get(ctx, 0, id, 16) || memcmp(id, "\177ELF", 4) || id[5] != 1) {
        return 0;
    }
    int is64 = id[4] == 2;
    uint64_t phoff, phnum, phentsize;
    if (is64) {
        unsigned char h[64];
        if (!get(ctx, 0, h, 64)) {
            return 0;
        }
        memcpy(entry, h + 24, 8);
        memcpy(&phoff, h + 32, 8);
        phentsize = h[54] | h[55] << 8;
        phnum = h[56] | h[57] << 8;
    } else {
        unsigned char h[52];
        uint32_t e, p;
        if (!get(ctx, 0, h, 52)) {
            return 0;
        }
        memcpy(&e, h + 24, 4);
        memcpy(&p, h + 28, 4);
        *entry = e;
        phoff = p;
        phentsize = h[42] | h[43] << 8;
        phnum = h[44] | h[45] << 8;
    }
    *lo = UINT64_MAX;
    *hi = 0;
    for (uint64_t i = 0; i < phnum; i++) {
        unsigned char p[56];
        uint64_t type = 0, vaddr = 0, memsz = 0;
        if (!get(ctx, phoff + i * phentsize, p, is64 ? 56 : 32)) {
            return 0;
        }
        memcpy(&type, p, 4);
        if (is64) {
            memcpy(&vaddr, p + 16, 8);
            memcpy(&memsz, p + 40, 8);
        } else {
            uint32_t v, m;
            memcpy(&v, p + 8, 4);
            memcpy(&m, p + 20, 4);
            vaddr = v;
            memsz = m;
        }
        if (type == 1 && memsz) {
            uint64_t a = vaddr & ~(uint64_t)0xfff;
            if (a < *lo) {
                *lo = a;
            }
            if (vaddr + memsz > *hi) {
                *hi = vaddr + memsz;
            }
        }
    }
    return *hi > *lo;
}

static int file_get(void *ctx, uint64_t off, void *dst, size_t len)
{
    FILE *f = ctx;
    return fseeko(f, (off_t)off, SEEK_SET) == 0 && fread(dst, 1, len, f) == len;
}

static int guest_get(void *ctx, uint64_t off, void *dst, size_t len)
{
    return mem(*(uint64_t *)ctx + off, dst, len);
}

static int file_extent(const char *path, uint64_t *lo, uint64_t *hi,
                       uint64_t *entry)
{
    FILE *f = fopen(path, "rb");
    if (!f) {
        return 0;
    }
    int ok = elf_extent(file_get, f, lo, hi, entry);
    fclose(f);
    return ok;
}

/* At the first instruction: the auxiliary vector on the initial stack places
 * the executable, its interpreter and the vDSO. */
static void start(uint64_t sp)
{
    int ok;
    started = 1;
    fprintf(out, "I %" PRIx64 "\n", sp);
    uint64_t argc = word(sp, &ok);
    uint64_t p = sp + ptr * (argc + 2);
    while (ok && word(p, &ok)) {
        p += ptr;
    }
    p += ptr;
    uint64_t at_entry = 0, at_base = 0, at_vdso = 0;
    for (int i = 0; ok && i < 256; i++, p += 2 * ptr) {
        uint64_t type = word(p, &ok), val = word(p + ptr, &ok);
        if (!ok || type == 0) {
            break;
        }
        if (type == 9) {
            at_entry = val;
        } else if (type == 7) {
            at_base = val;
        } else if (type == 33) {
            at_vdso = val;
        }
    }
    if (!ok || !at_entry) {
        end_run("G", "no_auxv", NULL);
    }
    uint64_t lo, hi, entry;
    if (!file_extent(exe_path, &lo, &hi, &entry)) {
        end_run("G", "exe_unreadable", NULL);
    }
    uint64_t bias = at_entry - entry;
    exe_start = bias + lo;
    exe_end = bias + hi;
    add_mod(exe_path, exe_start, exe_end);
    GHashTableIter it;
    gpointer v;
    g_hash_table_iter_init(&it, stop_args);
    while (g_hash_table_iter_next(&it, NULL, &v)) {
        Stop *s = v;
        g_hash_table_insert(stops, (gpointer)(uintptr_t)(bias + s->vaddr), s);
    }
    if (at_base && interp_path) {
        if (!file_extent(interp_path, &lo, &hi, &entry)) {
            end_run("G", "interp_unreadable", NULL);
        }
        add_mod(interp_path, at_base + lo, at_base + hi);
    }
    /* the vDSO's header starts its first PT_LOAD; QEMU may have relocated its
     * program headers already, so only their span is used */
    if (at_vdso && elf_extent(guest_get, &at_vdso, &lo, &hi, &entry)) {
        add_mod("[vdso]", at_vdso, at_vdso + (hi - lo));
    }
}

static void push(uint64_t ret, uint64_t sp)
{
    if (depth == cap) {
        cap = cap ? cap * 2 : 1024;
        st = g_renew(Frame, st, cap);
    }
    st[depth].ret = ret;
    st[depth].sp = sp;
    depth++;
}

static void on_exec(unsigned int vcpu, void *ud)
{
    const struct insn *in = ud;
    uint64_t pc = in->pc, sp = rd(r_sp);
    if (!started) {
        start(sp);
    }
    icount++;
    if (pend_call) {
        pend_call = 0;
        /* a conditional ARM call not taken falls through */
        if (arch != ARM || pc != pend_fall) {
            push(pend_fall, sp);
            if (exe_start <= pend_fall && pend_fall <= exe_end) {
                g_hash_table_add(calls, (gpointer)(uintptr_t)pend_fall);
            }
        }
    }
    if (pend_ret) {
        pend_ret = 0;
        if (depth && pc == st[depth - 1].ret) {
            depth--;
        } else if (!(arch == ARM && pc == pend_fall)) {
            fprintf(out, "K %" PRIx64 " %" PRIx64 " %" PRIx64 "\n", pend_retpc,
                    pc, depth ? st[depth - 1].ret : 0);
            conflicted = 1;
        }
    }
    /* frames whose stack lies below the stack pointer are gone (longjmp,
     * tail calls that left through another frame) */
    while (depth && st[depth - 1].sp < sp) {
        depth--;
    }
    if (budget && icount > budget) {
        end_run("N", "budget_exhausted", NULL);
    }
    Stop *s = g_hash_table_lookup(stops, (gpointer)(uintptr_t)pc);
    if (s) {
        s->hits++;
    }
    if (s && !count_mode &&
        (s->all || g_hash_table_contains(s->want, GUINT_TO_POINTER(s->hits)))) {
        fprintf(out, "S %" PRIx64 " %u %" PRIx64 " %" PRIx64, pc, s->hits, sp, pc);
        for (size_t i = depth; i-- > 0;) {
            fprintf(out, ",%" PRIx64, st[i].ret);
        }
        fputc('\n', out);
    }
    if (in->kind & K_CALL) {
        pend_call = 1;
        pend_fall = pc + in->size;
    }
    if (in->kind & K_RET) {
        pend_ret = 1;
        pend_retpc = pc;
        pend_fall = pc + in->size;
    }
    if (in->kind & K_UNPINNED) {
        char d[64];
        snprintf(d, sizeof d, "%" PRIx64, pc);
        end_run("N", "unpinned_source", d);
    }
}

/* ARM condition suffixes */
static int is_cond(const char *s)
{
    static const char *const c[] = {"eq", "ne", "cs", "hs", "cc", "lo", "mi",
                                    "pl", "vs", "vc", "hi", "ls", "ge", "lt",
                                    "gt", "le", "al"};
    if (!*s) {
        return 1;
    }
    for (size_t i = 0; i < G_N_ELEMENTS(c); i++) {
        if (!strcmp(s, c[i])) {
            return 1;
        }
    }
    return 0;
}

/* Classify one instruction from QEMU's own disassembly (pinned with QEMU). */
static int classify(const char *dis)
{
    char m[32] = {0}, ops[160] = {0};
    const char *p = dis;
    while (*p == ' ' || *p == '\t') {
        p++;
    }
    /* x86 prefixes printed as words */
    for (;;) {
        static const char *const pre[] = {"rep ", "repz ", "repe ", "bnd ",
                                          "notrack ", "lock ", "data16 "};
        int hit = 0;
        for (size_t i = 0; i < G_N_ELEMENTS(pre); i++) {
            if (!g_ascii_strncasecmp(p, pre[i], strlen(pre[i]))) {
                p += strlen(pre[i]);
                hit = 1;
            }
        }
        if (!hit) {
            break;
        }
    }
    size_t n = 0;
    while (*p && *p != ' ' && *p != '\t' && n < sizeof m - 1) {
        m[n++] = g_ascii_tolower(*p++);
    }
    while (*p == ' ' || *p == '\t') {
        p++;
    }
    for (n = 0; *p && n < sizeof ops - 1; p++) {
        if (*p != ' ') {
            ops[n++] = g_ascii_tolower(*p);
        }
    }
    switch (arch) {
    case X86_64:
    case I386:
        if (!strncmp(m, "call", 4)) {
            return K_CALL;
        }
        if (!strcmp(m, "ret") || !strcmp(m, "retq") || !strcmp(m, "retl") ||
            !strcmp(m, "retw") || !strcmp(m, "retn")) {
            return K_RET;
        }
        /* rdtsc, rdtscp (ci/dynamic/qemu/tsc-guest-count.patch), rdrand and
         * rdseed (qemu_guest_getrandom, -seed) are pinned by the emulator */
        if (!strcmp(m, "rdpid")) {
            return K_UNPINNED;
        }
        return K_OTHER;
    case AARCH64:
        if (!strcmp(m, "bl") || !strcmp(m, "blr") || !strncmp(m, "blra", 4)) {
            return K_CALL;
        }
        if (!strcmp(m, "ret") || !strncmp(m, "reta", 4)) {
            return K_RET;
        }
        /* the generic timer is the host's clock; RNDR comes from
         * qemu_guest_getrandom (-seed) */
        if (!strcmp(m, "mrs") && (strstr(ops, "cntvct") || strstr(ops, "cntpct"))) {
            return K_UNPINNED;
        }
        return K_OTHER;
    case ARM: {
        char *dot = strchr(m, '.');
        if (dot) {
            *dot = 0; /* .w / .n width qualifiers */
        }
        if (!strncmp(m, "blx", 3) && is_cond(m + 3)) {
            return K_CALL;
        }
        if (!strncmp(m, "bl", 2) && strlen(m + 2) != 1 && is_cond(m + 2)) {
            return K_CALL;
        }
        if (!strncmp(m, "bx", 2) && is_cond(m + 2) && !strcmp(ops, "lr")) {
            return K_RET;
        }
        if (!strncmp(m, "pop", 3) && is_cond(m + 3) && strstr(ops, "pc}")) {
            return K_RET;
        }
        if (!strncmp(m, "ldm", 3) && !strncmp(ops, "sp!,", 4) && strstr(ops, "pc}")) {
            return K_RET;
        }
        if (!strncmp(m, "ldr", 3) && !strncmp(ops, "pc,[sp],", 8)) {
            return K_RET;
        }
        if (!strncmp(m, "mrrc", 4) && strstr(ops, "c14")) {
            return K_UNPINNED;
        }
        return K_OTHER;
    }
    }
    return K_OTHER;
}

static void tb_trans(struct qemu_plugin_tb *tb, void *ud)
{
    if (qemu_plugin_tb_n_insns(tb) != 1) {
        end_run("G", "not_one_insn_per_tb", NULL);
    }
    struct qemu_plugin_insn *qi = qemu_plugin_tb_get_insn(tb, 0);
    struct insn *in = g_new0(struct insn, 1);
    in->pc = qemu_plugin_insn_vaddr(qi);
    in->size = qemu_plugin_insn_size(qi);
    char *d = qemu_plugin_insn_disas(qi);
    in->kind = d ? classify(d) : K_OTHER;
    g_free(d);
    qemu_plugin_register_vcpu_tb_exec_cb(tb, on_exec, QEMU_PLUGIN_CB_R_REGS, in);
}

/* The guest opened the record's own pipe again (/proc/self/fd/N and the like). */
static int opened_record(int fd)
{
    struct stat st;
    return fstat(fd, &st) == 0 && st.st_dev == out_dev && st.st_ino == out_ino;
}

/* A file whose content depends on the host or is random: procfs, sysfs and
 * devices other than null, zero and full. */
static int host_dependent(const char *path)
{
    static const char *const pinned[] = {"/dev/null", "/dev/zero", "/dev/full"};
    for (size_t i = 0; i < G_N_ELEMENTS(pinned); i++) {
        if (!strcmp(path, pinned[i])) {
            return 0;
        }
    }
    return !strcmp(path, "/proc") || !strcmp(path, "/sys") || !strcmp(path, "/dev") ||
           g_str_has_prefix(path, "/proc/") || g_str_has_prefix(path, "/sys/") ||
           g_str_has_prefix(path, "/dev/");
}

/* What the guest's descriptor is on the host (catches relative paths and
 * symbolic links to procfs, sysfs or a device). */
static int host_dependent_fd(int fd)
{
    char link[64], target[4096];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, target, sizeof target - 1);
    if (n <= 0) {
        return 0;
    }
    target[n] = 0;
    return target[0] == '/' && host_dependent(target);
}

static void on_syscall(unsigned int vcpu, int64_t num, uint64_t a1,
                       uint64_t a2, uint64_t a3, uint64_t a4, uint64_t a5,
                       uint64_t a6, uint64_t a7, uint64_t a8, void *ud)
{
    char d[32];
    snprintf(d, sizeof d, "%" PRId64, num);
    /* the record's descriptor is not the guest's */
    if ((int64_t)a1 == out_fd ||
        ((SYS_IS(num, dup2) || SYS_IS(num, dup3) || SYS_IS(num, tee)) &&
         (int64_t)a2 == out_fd) ||
        ((SYS_IS(num, splice) || SYS_IS(num, copy_file_range)) && (int64_t)a3 == out_fd) ||
        (SYS_IS(num, close_range) && a1 <= (uint64_t)out_fd && (uint64_t)out_fd <= a2)) {
        end_run("G", "guest_used_record_fd", d);
    }
    /* io_uring writes to descriptors no syscall argument names */
    if (SYS_IS(num, io_uring_setup)) {
        end_run("G", "io_uring", d);
    }
    if (SYS_IS(num, clone) || SYS_IS(num, clone3) || SYS_IS(num, fork) ||
        SYS_IS(num, vfork)) {
        end_run("N", "threads", d);
    }
    if (SYS_IS(num, socket) || SYS_IS(num, socketcall)) {
        end_run("N", "network", d);
    }
    if (SYS_IS(num, time) || SYS_IS(num, gettimeofday) ||
        SYS_IS(num, clock_gettime) || SYS_IS(num, clock_gettime64) ||
        (SYS_IS(num, getrandom) && !getrandom_seeded)) {
        end_run("N", "unpinned_source", d);
    }
    if (SYS_IS(num, signal) && a2 > 1) {
        end_run("N", "signal_handler", d);
    }
    if ((SYS_IS(num, rt_sigaction) || SYS_IS(num, sigaction)) && a2) {
        int ok;
        uint64_t handler = word(a2, &ok);
        if (!ok || handler > 1) {
            end_run("N", "signal_handler", d);
        }
    }
    pend_no = num;
    pend_a[0] = a1;
    pend_a[1] = a2;
    pend_a[2] = a3;
    pend_a[3] = a4;
    pend_a[4] = a5;
    pend_a[5] = a6;
    g_free(pend_path);
    pend_path = NULL;
    if (SYS_IS(num, open)) {
        pend_path = guest_str(a1);
    } else if (SYS_IS(num, openat) || SYS_IS(num, openat2)) {
        pend_path = guest_str(a2);
    }
}

static void on_sysret(unsigned int vcpu, int64_t num, int64_t ret, void *ud)
{
    if (num != pend_no) {
        return;
    }
    if ((SYS_IS(num, open) || SYS_IS(num, openat) || SYS_IS(num, openat2)) && ret >= 0 &&
        pend_path) {
        char d[32];
        snprintf(d, sizeof d, "%" PRId64, num);
        if (opened_record((int)ret)) {
            end_run("G", "guest_opened_record", d);
        }
        if (host_dependent(pend_path) || host_dependent_fd((int)ret)) {
            end_run("N", "unpinned_source", d);
        }
        g_hash_table_insert(fds, GINT_TO_POINTER((int)ret), pend_path);
        pend_path = NULL;
    } else if (SYS_IS(num, close) && ret == 0) {
        g_hash_table_remove(fds, GINT_TO_POINTER((int)pend_a[0]));
    } else if ((SYS_IS(num, mmap) || SYS_IS(num, mmap_pages)) && ret >= 0 &&
               ((uint64_t)ret & 0xfff) == 0) {
        const char *path = g_hash_table_lookup(fds, GINT_TO_POINTER((int)pend_a[4]));
        if (path) {
            uint64_t start = (uint64_t)ret, end = start + pend_a[1];
            char *name = g_path_get_basename(path);
            Mod *m = NULL;
            for (guint i = 0; i < mods->len; i++) {
                Mod *x = g_ptr_array_index(mods, i);
                if (!strcmp(x->name, name) && x->end >= start - 0x100000 &&
                    start <= x->end + 0x10000000) {
                    m = x;
                }
            }
            /* the mapping at file offset 0 is the module's base; a file that
             * is not an ELF image (ld.so.cache, locale data) is no module */
            unsigned char magic[4];
            if (!m && (pend_a[5] != 0 || !mem(start, magic, 4) ||
                       memcmp(magic, "\177ELF", 4))) {
                g_free(name);
            } else if (!m) {
                m = g_new0(Mod, 1);
                m->name = name;
                m->start = start;
                m->end = end;
                m->have_base = pend_a[5] == 0;
                g_ptr_array_add(mods, m);
            } else {
                g_free(name);
                if (pend_a[5] == 0 && !m->have_base) {
                    m->start = start;
                    m->have_base = 1;
                }
                if (end > m->end) {
                    m->end = end;
                }
            }
        }
    }
    pend_no = -1;
}

static int cmp_u64(const void *a, const void *b)
{
    uint64_t x = *(const uint64_t *)a, y = *(const uint64_t *)b;
    return x < y ? -1 : x > y;
}

static void finish(void)
{
    if (finished) {
        return;
    }
    finished = 1;
    if (count_mode) {
        guint ns = 0;
        gpointer *sk = g_hash_table_get_keys_as_array(stop_args, &ns);
        uint64_t *va = g_new(uint64_t, ns ? ns : 1);
        for (guint i = 0; i < ns; i++) {
            va[i] = (uint64_t)(uintptr_t)sk[i];
        }
        g_free(sk);
        qsort(va, ns, sizeof *va, cmp_u64);
        for (guint i = 0; i < ns; i++) {
            Stop *s = g_hash_table_lookup(stop_args, (gpointer)(uintptr_t)va[i]);
            fprintf(out, "H %" PRIx64 " %u\n", va[i], s->hits);
        }
        g_free(va);
    }
    guint n = 0;
    gpointer *keys = g_hash_table_get_keys_as_array(calls, &n);
    uint64_t *rets = g_new(uint64_t, n ? n : 1);
    for (guint i = 0; i < n; i++) {
        rets[i] = (uint64_t)(uintptr_t)keys[i];
    }
    g_free(keys);
    qsort(rets, n, sizeof *rets, cmp_u64);
    for (guint i = 0; i < n; i++) {
        fprintf(out, "C %" PRIx64 "\n", rets[i]);
    }
    g_free(rets);
    for (guint i = 0; i < mods->len; i++) {
        Mod *m = g_ptr_array_index(mods, i);
        if (m->have_base) {
            fprintf(out, "X %s %" PRIx64 " %" PRIx64 "\n", m->name, m->start, m->end);
        }
    }
    fprintf(out, "E %" PRIu64 " %zu\n", icount, depth);
    fflush(out);
}

static void at_exit(void *p)
{
    finish();
}

static void vcpu_init(unsigned int vcpu, void *ud)
{
    GArray *regs = qemu_plugin_get_registers();
    for (guint i = 0; i < regs->len; i++) {
        qemu_plugin_reg_descriptor *d =
            &g_array_index(regs, qemu_plugin_reg_descriptor, i);
        if (!strcmp(d->name, "rsp") || !strcmp(d->name, "esp") ||
            !strcmp(d->name, "sp")) {
            r_sp = d->handle;
        }
    }
    g_array_free(regs, TRUE);
    if (!r_sp) {
        end_run("G", "no_sp_register", NULL);
    }
}

QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id,
                                           const qemu_info_t *info, int argc,
                                           char **argv)
{
    const char *t = info->target_name, *out_path = NULL;
    int do_unlink = 0;
    if (!strcmp(t, "x86_64")) {
        arch = X86_64;
        ptr = 8;
    } else if (!strcmp(t, "i386")) {
        arch = I386;
        ptr = 4;
    } else if (!strcmp(t, "aarch64")) {
        arch = AARCH64;
        ptr = 8;
    } else if (!strcmp(t, "arm")) {
        arch = ARM;
        ptr = 4;
    } else {
        fprintf(stderr, "shadow: unsupported target %s\n", t);
        return -1;
    }
    stop_args = g_hash_table_new(NULL, NULL);
    stops = g_hash_table_new(NULL, NULL);
    mods = g_ptr_array_new();
    fds = g_hash_table_new_full(NULL, NULL, NULL, g_free);
    calls = g_hash_table_new(NULL, NULL);
    for (int i = 0; i < argc; i++) {
        const char *a = argv[i];
        if (g_str_has_prefix(a, "out=")) {
            out_path = a + 4;
        } else if (!strcmp(a, "unlink=on")) {
            do_unlink = 1;
        } else if (g_str_has_prefix(a, "exe=")) {
            exe_path = g_strdup(a + 4);
        } else if (g_str_has_prefix(a, "interp=")) {
            interp_path = g_strdup(a + 7);
        } else if (g_str_has_prefix(a, "stop=")) {
            char *end = NULL;
            uint64_t v = g_ascii_strtoull(a + 5, &end, 0);
            unsigned k = 0;
            if (end == a + 5 || (*end && *end != '@')) {
                fprintf(stderr, "shadow: bad stop %s\n", a);
                return -1;
            }
            if (*end == '@') {
                char *kend = NULL;
                k = (unsigned)g_ascii_strtoull(end + 1, &kend, 10);
                if (k == 0 || kend == end + 1 || *kend) {
                    fprintf(stderr, "shadow: bad activation in %s\n", a);
                    return -1;
                }
            }
            Stop *s = g_hash_table_lookup(stop_args, (gpointer)(uintptr_t)v);
            if (!s) {
                s = g_new0(Stop, 1);
                s->vaddr = v;
                s->want = g_hash_table_new(NULL, NULL);
                g_hash_table_insert(stop_args, (gpointer)(uintptr_t)v, s);
            }
            if (k) {
                g_hash_table_add(s->want, GUINT_TO_POINTER(k));
            } else {
                s->all = 1;
            }
        } else if (!strcmp(a, "count=on")) {
            count_mode = 1;
        } else if (g_str_has_prefix(a, "budget=")) {
            budget = g_ascii_strtoull(a + 7, NULL, 0);
        } else if (!strcmp(a, "getrandom=seeded")) {
            getrandom_seeded = 1;
        } else {
            fprintf(stderr, "shadow: unknown argument %s\n", a);
            return -1;
        }
    }
    if (!out_path || !exe_path) {
        fprintf(stderr, "shadow: out= and exe= are required\n");
        return -1;
    }
    int fd = open(out_path, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    if (fd < 0) {
        fprintf(stderr, "shadow: cannot open %s: %s\n", out_path, strerror(errno));
        return -1;
    }
    /* far from the descriptors a guest uses; any guest syscall naming it ends
     * the run */
    out_fd = fcntl(fd, F_DUPFD_CLOEXEC, 1000);
    close(fd);
    struct stat ost;
    if (out_fd < 0 || fstat(out_fd, &ost) != 0) {
        fprintf(stderr, "shadow: cannot set up %s\n", out_path);
        return -1;
    }
    out_dev = ost.st_dev;
    out_ino = ost.st_ino;
    if (out_fd < 0 || (do_unlink && unlink(out_path) != 0)) {
        fprintf(stderr, "shadow: cannot set up %s\n", out_path);
        return -1;
    }
    out = fdopen(out_fd, "w");
    setvbuf(out, NULL, _IOFBF, 1 << 16);
    fprintf(out, "V freshbench-shadow 1\nA %s\n", t);
    qemu_plugin_register_vcpu_init_cb(id, vcpu_init, NULL);
    qemu_plugin_register_vcpu_tb_trans_cb(id, tb_trans, NULL);
    qemu_plugin_register_vcpu_syscall_cb(id, on_syscall, NULL);
    qemu_plugin_register_vcpu_syscall_ret_cb(id, on_sysret, NULL);
    qemu_plugin_register_atexit_cb(id, at_exit, NULL);
    return 0;
}
