set -e
cd /w
gcc -shared -fPIC -O2 -I/opt/qemu/include $(pkg-config --cflags glib-2.0) -o shadow.so /src/shadow.c $(pkg-config --libs glib-2.0)
for a in x86_64:x86_64-linux-gnu-gcc i686:i686-linux-gnu-gcc aarch64:gcc armv7:arm-linux-gnueabihf-gcc; do
  n=${a%%:*}; cc=${a#*:}
  $cc -O2 -g -no-pie -fno-omit-frame-pointer -o t.$n /src/t.c 2>&1 | grep -v warning || true
  $cc -O2 -g -no-pie -o t.$n.nofp /src/t.c
  cp t.$n.nofp t.$n.s && strip --strip-all t.$n.s 2>/dev/null || ${cc%gcc}strip --strip-all t.$n.s
done
file t.*.s | cut -c1-150
