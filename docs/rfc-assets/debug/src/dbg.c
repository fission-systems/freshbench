/* L0 debugger-track probe: locals, loops, frame pointer (alloca / VLA), variadic,
 * leaf, tail call, callee-saved pressure, 64-bit values on 32-bit targets, a struct
 * passed by value, floating point, a cold path, and a recursive function.
 * Built only; never executed. Uses only freestanding headers. */
#include <stdarg.h>
#include <stddef.h>

typedef unsigned long long u64;
struct pt { int x, y; long long z; };

volatile int g_sink;
int g_arr[64];

__attribute__((noinline)) int leaf_add(int a, int b) { return a + b; }

__attribute__((noinline)) int leaf_loop(const int *p, int n) {
  int s = 0;
  for (int i = 0; i < n; i++) s += p[i] * (i + 1);
  return s;
}

__attribute__((noinline)) u64 mix64(u64 a, u64 b, int sh) {
  u64 t = a ^ (b << (sh & 31));
  u64 r = t * 0x9E3779B97F4A7C15ull;
  return r ^ (r >> 29);
}

__attribute__((noinline)) double fdot(const double *a, const double *b, int n) {
  double acc = 0.0;
  for (int i = 0; i < n; i++) acc += a[i] * b[i];
  return acc;
}

__attribute__((noinline)) long long pt_norm(struct pt p) {
  long long d = (long long)p.x * p.x + (long long)p.y * p.y;
  return d + p.z;
}

__attribute__((noinline)) int sum_va(int n, ...) {
  va_list ap;
  int s = 0;
  va_start(ap, n);
  for (int i = 0; i < n; i++) s += va_arg(ap, int);
  va_end(ap);
  return s;
}

__attribute__((noinline)) int use_alloca(int n) {
  int *buf = __builtin_alloca(sizeof(int) * (size_t)(n + 1));
  for (int i = 0; i <= n; i++) buf[i] = i * 3;
  return leaf_loop(buf, n + 1);
}

__attribute__((noinline)) int use_vla(int n) {
  int v[n + 2];
  for (int i = 0; i < n + 2; i++) v[i] = g_arr[i & 63] + i;
  return leaf_loop(v, n + 2) + leaf_add(v[0], v[n + 1]);
}

__attribute__((noinline)) int tail_caller(int a, int b) { return leaf_add(a * 2, b + 1); }

__attribute__((noinline, cold)) void report_error(int code) { g_sink = code; }

__attribute__((noinline)) int checked_div(int a, int b) {
  if (__builtin_expect(b == 0, 0)) {
    report_error(a);
    g_sink += a;
    return -1;
  }
  return a / b;
}

__attribute__((noinline)) int pressure(int a, int b, int c, int d) {
  int x0 = a * 3, x1 = b * 5, x2 = c * 7, x3 = d * 11;
  int x4 = leaf_add(x0, x1);
  int x5 = leaf_add(x2, x3);
  int x6 = leaf_add(x4, x0 ^ x3);
  int x7 = leaf_add(x5, x1 ^ x2);
  int x8 = checked_div(x6 + x7, x0 | 1);
  return x0 + x1 + x2 + x3 + x4 + x5 + x6 + x7 + x8;
}

__attribute__((noinline)) int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }

__attribute__((noinline)) int big_frame(int k) {
  int local[40];
  for (int i = 0; i < 40; i++) local[i] = i ^ k;
  int r = leaf_loop(local, 40);
  for (int j = 0; j < 40; j += 3) r += local[j];
  return r;
}

int run_all(int n) {
  double xa[4] = {1, 2, 3, 4}, xb[4] = {4, 3, 2, 1};
  struct pt p = {n, n + 1, 7};
  int acc = leaf_add(n, 1);
  acc += (int)mix64((u64)n, 99, n);
  acc += (int)fdot(xa, xb, 4);
  acc += (int)pt_norm(p);
  acc += sum_va(3, n, n + 1, n + 2);
  acc += use_alloca(n & 15);
  acc += use_vla(n & 15);
  acc += tail_caller(acc, n);
  acc += pressure(n, acc, n ^ acc, 5);
  acc += fib(n & 7);
  acc += big_frame(acc);
  return acc;
}

int main(int argc, char **argv) {
  (void)argv;
  return run_all(argc);
}
