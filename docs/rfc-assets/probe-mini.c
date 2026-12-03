/* freestanding mini project: calls, indirect calls, switches, noreturn, tail calls, xrefs */
typedef unsigned long usz;
typedef unsigned char u8;

static const char banner[] = "mini-probe v1";
static const char err_msg[] = "fatal: bad state";
const char *g_names[4] = { "alpha", "beta", "gamma", "delta" };
int g_counter;
int g_table[16];
static int g_hidden = 7;

__attribute__((noreturn, noinline)) void die(int code) {
  for (;;) { g_counter = code; }
}
__attribute__((noinline)) usz str_len(const char *s) { usz n = 0; while (s[n]) n++; return n; }
__attribute__((noinline)) int add(int a, int b) { return a + b; }
__attribute__((noinline)) int sub(int a, int b) { return a - b; }
__attribute__((noinline)) int mul(int a, int b) { return a * b; }
__attribute__((noinline)) int dvd(int a, int b) { if (b == 0) die(3); return a / b; }
typedef int (*binop)(int, int);
static const binop ops[4] = { add, sub, mul, dvd };

__attribute__((noinline)) int apply(int which, int a, int b) {
  if ((unsigned)which > 3) die(1);
  return ops[which](a, b);            /* indirect call through a table */
}
__attribute__((noinline)) int apply_cb(binop f, int a, int b) { return f(a, b); }

__attribute__((noinline)) int classify(int c) {
  switch (c) {                        /* dense: jump table */
  case 0: return add(c, 10);
  case 1: return sub(c, 20);
  case 2: return mul(c, 30);
  case 3: return 44 + g_counter;
  case 4: return str_len(g_names[0]);
  case 5: return 66;
  case 6: return g_hidden;
  case 7: return add(g_counter, 88);
  case 8: return mul(c, c);
  default: return -1;
  }
}
__attribute__((noinline)) int classify2(unsigned c) {
  switch (c) {
  case 10: return sub(c, 1);
  case 11: return add(c, 2);
  case 12: return mul(c, 3);
  case 13: return str_len(banner);
  case 14: return g_table[c];
  case 15: return 15;
  case 16: return dvd(c, 2);
  default: return 0;
  }
}
__attribute__((noinline)) int tail_add(int a, int b) { return add(a, b + 1); }   /* tail call */
__attribute__((noinline)) int tail_ind(binop f, int a) { return f(a, a); }        /* indirect tail call */
__attribute__((noinline)) int check(int v) { if (v < 0) die(2); return v; }
__attribute__((noinline)) void fill(void) { for (int i = 0; i < 16; i++) g_table[i] = apply(i & 3, i, 3); }
__attribute__((noinline)) int sum(void) { int s = 0; for (int i = 0; i < 16; i++) s += g_table[i]; return s; }
__attribute__((noinline)) int name_len(int i) { return (int)str_len(g_names[i & 3]); }
__attribute__((noinline)) int run(int n) {
  int acc = 0;
  fill();
  for (int i = 0; i < n; i++) {
    acc += classify(i % 10);
    acc += classify2(10 + i % 8);
    acc = tail_add(acc, i);
  }
  acc += apply_cb(mul, acc, 2);
  acc += tail_ind(sub, acc);
  acc += name_len(n) + (int)str_len(err_msg);
  return check(acc) + sum();
}
static long sys_exit(int c) {
#if defined(__x86_64__)
  register long a0 __asm__("rdi") = c; register long n __asm__("rax") = 60;
  __asm__ volatile("syscall" :: "r"(a0), "r"(n) : "rcx", "r11", "memory");
#elif defined(__aarch64__)
  register long a0 __asm__("x0") = c; register long n __asm__("x8") = 93;
  __asm__ volatile("svc 0" :: "r"(a0), "r"(n) : "memory");
#elif defined(__arm__)
  register long a0 __asm__("r0") = c; register long n __asm__("r7") = 1;
  __asm__ volatile("svc 0" :: "r"(a0), "r"(n) : "memory");
#endif
  return 0;
}
void _start(void) { sys_exit(run(5)); for (;;) {} }
