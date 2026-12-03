// The image check's program (build/m2_qualify.py smoke). It is built, never run.
#include <cstdio>
#include <string>
#include <vector>

static int add(int a, int b) { return a + b; }

int pick(const std::vector<int> &v)
{
    int best = 0;
    for (int x : v) {
        if (x > best)
            best = x;
    }
    return best;
}

int main(int argc, char **argv)
{
    std::vector<int> v{argc, 3, 1};
    std::string s = argc > 1 ? argv[1] : "m2";
    std::printf("%s %d\n", s.c_str(), add(pick(v), 2));
    return 0;
}
