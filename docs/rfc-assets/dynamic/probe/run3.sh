cd /w
sysroot() { case $1 in x86_64) echo /usr/x86_64-linux-gnu;; i686) echo /usr/i686-linux-gnu;; armv7) echo /usr/arm-linux-gnueabihf;; aarch64) echo /;; esac; }
qarch() { case $1 in x86_64) echo x86_64;; i686) echo i386;; armv7) echo arm;; aarch64) echo aarch64;; esac; }
gdbarch() { case $1 in x86_64) echo i386:x86-64;; i686) echo i386;; armv7) echo arm;; aarch64) echo aarch64;; esac; }
for n in x86_64 i686 aarch64 armv7; do
  ${CROSS_STRIP:-true}
  STOPS=$(grep "^$n " syms.txt | awk "{print \$3}" | sed "s/^0x//" | paste -sd, -)
  PL=$(grep "^$n " syms.txt | awk '{printf ",stop=%s",$3}')
  Q="timeout 90 env -i setarch -R /opt/qemu/bin/qemu-$(qarch $n) -L $(sysroot $n) -seed 1"
  $Q -plugin ./shadow.so$PL,out=truth.$n t.$n.s 4 >/dev/null
  # truth with gdbstub attached (perturbation check), GDB
  $Q -g 1234 -plugin ./shadow.so$PL,out=truthg.$n t.$n.s 4 >/dev/null & sleep 0.5
  for f in s noeh; do :; done
  STOPS=$STOPS OUT=gdb.$n PORT=1234 timeout 120 gdb-multiarch -nx -batch -ex "set sysroot $(sysroot $n)" -ex "set architecture $(gdbarch $n)" -ex "file t.$n.s" -x gdbdrive.py >gdb.$n.log 2>&1; wait
  cmp <(grep ^S truth.$n) <(grep ^S truthg.$n) >/dev/null && echo "$n: truth unchanged with gdb attached" || echo "$n: truth CHANGED with gdb attached"
  # GDB on a copy without unwind sections
  objcopy -R .eh_frame -R .eh_frame_hdr t.$n.s t.$n.noeh 2>/dev/null
  $Q -g 1235 t.$n.s 4 >/dev/null & sleep 0.5
  STOPS=$STOPS OUT=gdbnoeh.$n PORT=1235 timeout 120 gdb-multiarch -nx -batch -ex "set sysroot $(sysroot $n)" -ex "set architecture $(gdbarch $n)" -ex "file t.$n.noeh" -x gdbdrive.py >gdbnoeh.$n.log 2>&1; wait
  # LLDB
  $Q -g 1236 t.$n.s 4 >/dev/null & sleep 0.5
  STOPS=$STOPS OUT=lldb.$n PORT=1236 BIN=t.$n.s timeout 60 lldb -b -o "script exec(open('/w/lldbdrive.py').read())" >lldb.$n.log 2>&1; wait
done
