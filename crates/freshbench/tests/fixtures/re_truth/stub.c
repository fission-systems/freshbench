/* The shared library the fixture imports from (libstub.so): its functions are
 * reached through the PLT and named by .rela.plt JUMP_SLOT relocations. */
int ext_put(const char *s) { return s[0]; }
void ext_exit(int code) {
    for (;;)
        (void)code;
}
