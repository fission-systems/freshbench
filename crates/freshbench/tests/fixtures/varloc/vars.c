/* R7 fixture source (tests/varloc.rs): locals and parameters that live in a stack slot
   (-O0) or in registers and location lists (-O1). Freestanding; never executed. */
extern int ext(int);

int sum(int n, int step)
{
    int total = 0;
    int i;
    for (i = 0; i < n; i += step)
        total += ext(i);
    return total;
}

long mix(long a, long b, int flag)
{
    long scratch = a * 3;
    if (flag)
        scratch += ext((int)b);
    return scratch - b;
}

int _start(void)
{
    return sum(10, 2) + (int)mix(4, 5, 1);
}
