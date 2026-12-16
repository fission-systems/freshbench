#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

volatile int sink;
static jmp_buf jb;

__attribute__((noinline)) void leaf(int x) { sink += x * 3; }            /* stop L */
__attribute__((noinline)) static int tailee(int x) { leaf(x); return x + sink; }
__attribute__((noinline)) int mid(int x) { if (x & 1) return tailee(x + 1); leaf(x); return 7; }
__attribute__((noinline)) int top(int x) { int r = mid(x); return r + mid(x + 1); }
__attribute__((noinline)) int cmp(const void *a, const void *b) {        /* stop C */
  return *(const int *)a - *(const int *)b;
}
__attribute__((noinline)) void jumper(int d) { if (d == 0) longjmp(jb, 1); jumper(d - 1); sink++; }
__attribute__((noinline)) void after_jump(void) { sink += 100; }          /* stop J */
__attribute__((noinline)) static void handler(int s) { sink += s; }      /* stop S */
__attribute__((noinline)) int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); } /* stop F */

int main(int argc, char **argv) {
  int v[8] = {5, 3, 9, 1, 7, 2, 8, 6};
  int n = argc > 1 ? atoi(argv[1]) : 4;
  sink = top(n) + top(n + 1);
  qsort(v, 8, sizeof v[0], cmp);
  if (!setjmp(jb)) jumper(3); else after_jump();
  signal(SIGUSR1, handler); raise(SIGUSR1);
  sink += fib(6);
  printf("%d %d\n", sink, v[0]);
  return 0;
}
