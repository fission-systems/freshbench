/* Probe TCG plugin: shadow call stack from executed calls/returns, snapshots at stop PCs.
 * args: stop=0xADDR (repeatable), out=FILE, trace=on (log every TB start: pc sp) */
#include <glib.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <qemu-plugin.h>
QEMU_PLUGIN_EXPORT int qemu_plugin_version = QEMU_PLUGIN_VERSION;

enum { X86, ARM, A64 } arch;
static int ptr; /* pointer size */
static FILE *out;
static int do_trace;
static GArray *stops; /* uint64 */
static GHashTable *hits;
static struct qemu_plugin_register *r_sp, *r_lr;
static uint64_t icount;
typedef struct { uint64_t ret, sp, callpc, target; } Ent;
static Ent st[100000]; static int depth;
static int pend; static Ent pe; /* pending call */

static uint64_t rd(struct qemu_plugin_register *r) {
  GByteArray *b = g_byte_array_new(); uint64_t v = 0;
  qemu_plugin_read_register(r, b);
  memcpy(&v, b->data, b->len < 8 ? b->len : 8); g_byte_array_free(b, TRUE); return v;
}
static void vcpu_init(unsigned int idx, void *u) {
  GArray *regs = qemu_plugin_get_registers();
  for (guint i = 0; i < regs->len; i++) {
    qemu_plugin_reg_descriptor *d = &g_array_index(regs, qemu_plugin_reg_descriptor, i);
    if (!strcmp(d->name, "rsp") || !strcmp(d->name, "esp") || !strcmp(d->name, "sp")) r_sp = d->handle;
    if (!strcmp(d->name, "lr") || !strcmp(d->name, "x30")) r_lr = d->handle;
  }
  if (!r_sp) { fprintf(stderr, "no sp register\n"); exit(2); }
}
static void tb_start(unsigned int idx, void *ud) {
  uint64_t pc = (uint64_t)(uintptr_t)ud, sp = rd(r_sp);
  if (pend) {
    pend = 0;
    int taken = pc != pe.ret;
    if (arch != X86 && taken) taken = ((rd(r_lr) & ~1ull) == pe.ret);
    if (taken) { pe.target = pc; st[depth++] = pe; }
  }
  /* return to a pending return address, or frames discarded below SP (longjmp) */
  while (depth) {
    Ent *t = &st[depth - 1];
    int dead = arch == X86 ? sp >= t->sp : sp > t->sp;
    int ret = pc == t->ret && sp >= (arch == X86 ? t->sp : t->sp);
    if (dead || ret) depth--; else break;
  }
  if (do_trace) fprintf(out, "T %" PRIx64 " %" PRIx64 " %d\n", pc, sp, depth);
}
static void on_call(unsigned int idx, void *ud) {
  uint64_t *p = ud; pend = 1; pe.callpc = p[0]; pe.ret = p[0] + p[1]; pe.sp = rd(r_sp);
}
static void on_stop(unsigned int idx, void *ud) {
  uint64_t pc = (uint64_t)(uintptr_t)ud;
  uint64_t n = GPOINTER_TO_UINT(g_hash_table_lookup(hits, ud)) + 1;
  g_hash_table_insert(hits, ud, GUINT_TO_POINTER(n));
  fprintf(out, "S pc=%" PRIx64 " hit=%" PRIu64 " sp=%" PRIx64 " frames=%" PRIx64, pc, n, rd(r_sp), pc);
  for (int i = depth - 1; i >= 0; i--) fprintf(out, ",%" PRIx64, st[i].ret);
  fprintf(out, "\n");
}
static void tb_trans(struct qemu_plugin_tb *tb, void *u) {
  size_t n = qemu_plugin_tb_n_insns(tb);
  qemu_plugin_register_vcpu_tb_exec_cb(tb, tb_start, QEMU_PLUGIN_CB_R_REGS,
                                       (void *)(uintptr_t)qemu_plugin_tb_vaddr(tb));
  for (size_t i = 0; i < n; i++) {
    struct qemu_plugin_insn *in = qemu_plugin_tb_get_insn(tb, i);
    uint64_t va = qemu_plugin_insn_vaddr(in);
    for (guint k = 0; k < stops->len; k++)
      if (g_array_index(stops, uint64_t, k) == va)
        qemu_plugin_register_vcpu_insn_exec_cb(in, on_stop, QEMU_PLUGIN_CB_R_REGS, (void *)(uintptr_t)va);
    char *d = qemu_plugin_insn_disas(in);
    int call = 0;
    if (d) {
      if (arch == X86) call = !strncmp(d, "call", 4);
      else if (arch == A64) call = !strncmp(d, "bl ", 3) || !strncmp(d, "blr ", 4);
      else call = !strncmp(d, "bl", 2) && strncmp(d, "bls", 3) && strncmp(d, "blt", 3) && strncmp(d, "ble ", 4) && strncmp(d, "bl.", 3) ? 1 : 0;
      g_free(d);
    }
    if (call) {
      uint64_t *p = g_new(uint64_t, 2); p[0] = va; p[1] = qemu_plugin_insn_size(in);
      qemu_plugin_register_vcpu_insn_exec_cb(in, on_call, QEMU_PLUGIN_CB_R_REGS, p);
    }
  }
}
static void at_exit(void *p) { fprintf(out, "E depth=%d\n", depth); fclose(out); }
QEMU_PLUGIN_EXPORT int qemu_plugin_install(qemu_plugin_id_t id, const qemu_info_t *info, int argc, char **argv) {
  const char *t = info->target_name;
  arch = !strcmp(t, "x86_64") || !strcmp(t, "i386") ? X86 : !strcmp(t, "aarch64") ? A64 : ARM;
  stops = g_array_new(FALSE, FALSE, sizeof(uint64_t)); hits = g_hash_table_new(NULL, NULL);
  out = stderr;
  for (int i = 0; i < argc; i++) {
    if (!strncmp(argv[i], "stop=", 5)) { uint64_t a = strtoull(argv[i] + 5, NULL, 0); g_array_append_val(stops, a); }
    else if (!strncmp(argv[i], "out=", 4)) out = fopen(argv[i] + 4, "w");
    else if (!strcmp(argv[i], "trace=on")) do_trace = 1;
  }
  qemu_plugin_register_vcpu_init_cb(id, vcpu_init, NULL);
  qemu_plugin_register_vcpu_tb_trans_cb(id, tb_trans, NULL);
  qemu_plugin_register_atexit_cb(id, at_exit, NULL);
  return 0;
}
