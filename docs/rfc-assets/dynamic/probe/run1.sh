cd /w
sysroot() { case $1 in x86_64) echo /usr/x86_64-linux-gnu;; i686) echo /usr/i686-linux-gnu;; armv7) echo /usr/arm-linux-gnueabihf;; aarch64) echo /;; esac; }
qarch() { case $1 in x86_64) echo x86_64;; i686) echo i386;; armv7) echo arm;; aarch64) echo aarch64;; esac; }
for n in x86_64 i686 aarch64 armv7; do
  args=""
  for f in leaf tailee cmp after_jump handler fib; do a=$(nm t.$n.nofp | awk -v f=$f '$3==f{print $1}'); a=$(printf '0x%x' $((0x$a & ~1))); args="$args,stop=$a"; echo "$n $f $a" >> syms.txt; done
  for r in 1 2; do
    env -i /opt/qemu/bin/qemu-$(qarch $n) -L $(sysroot $n) -seed 1 -plugin ./shadow.so$args,out=truth.$n.$r t.$n.s 4 > /dev/null
  done
  cmp truth.$n.1 truth.$n.2 && echo "$n deterministic"; grep -c '^S' truth.$n.1; tail -1 truth.$n.1
done
