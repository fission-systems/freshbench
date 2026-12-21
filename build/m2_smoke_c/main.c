/* The image check's program (build/m2_qualify.py smoke). It is built, never run. */
#include <stdio.h>
#include <string.h>

static int add(int a, int b) { return a + b; }

int pick(const int *v, int n)
{
    int best = 0;
    for (int i = 0; i < n; i++) {
        if (v[i] > best)
            best = v[i];
    }
    return best;
}

int main(int argc, char **argv)
{
    int v[3] = {argc, 3, 1};
    const char *s = argc > 1 ? argv[1] : "m2";
    printf("%s %d %zu\n", s, add(pick(v, 3), 2), strlen(s));
    return 0;
}
