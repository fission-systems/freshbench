#include <string>
#include <vector>
struct Base { virtual int f(int a) { return a; } virtual ~Base() {} };
struct Derived : Base { int f(int a) override { return a + 1; } };
int sink;
__attribute__((noinline)) void mayThrow(int a) { if (a == 7) throw 7; }
__attribute__((noinline)) int plain(int a) { if (a > 0) return 1; return 0; }
__attribute__((noinline)) int thrower(int a) { if (a < 0) throw 1; return a; }
__attribute__((noinline)) int tryCatch(int a) { try { mayThrow(a); return 0; } catch (int e) { return e; } }
__attribute__((noinline)) int raii(int a) { std::string s("x"); mayThrow(a); return (int)s.size() + a; }
__attribute__((noinline)) int rangeFor(const std::vector<int>& v) { int s = 0; for (int x : v) { if (x > 0) s += x; } return s; }
__attribute__((noinline)) int lambdaCall(int a) { auto l = [&](int b) { if (b > 0) return b; return -b; }; return l(a); }
__attribute__((noinline)) int virt(Base* b, int a) { return b->f(a); }
__attribute__((noinline)) int heap(int a) { int* p = new int(a); int r = *p; delete p; return r; }
template <typename T> __attribute__((noinline)) T tmax(T a, T b) { return a > b ? a : b; }
int main(int argc, char**) {
  std::vector<int> v{1, 2, 3}; Derived d;
  try {
    sink = plain(argc) + thrower(argc) + tryCatch(argc) + raii(argc) + rangeFor(v) + lambdaCall(argc) + virt(&d, argc) + heap(argc) + tmax(argc, 3) + (int)tmax((double)argc, 3.5);
  } catch (...) { return 1; }
  return sink;
}
