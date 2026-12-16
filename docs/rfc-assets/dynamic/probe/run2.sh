cd /w
A=$(grep '^x86_64' syms.txt | awk '{printf ",stop=%s",$3}')
B=$(grep '^aarch64' syms.txt | awk '{printf ",stop=%s",$3}')
echo "--- setarch -R"
for r in 1 2; do env -i setarch -R /opt/qemu/bin/qemu-x86_64 -L /usr/x86_64-linux-gnu -seed 1 -plugin ./shadow.so$A,out=sa.$r t.x86_64.s 4 >/dev/null; done; cmp sa.1 sa.2 && echo x86_64 det-setarch
for r in 1 2; do env -i setarch -R /opt/qemu/bin/qemu-aarch64 -seed 1 -plugin ./shadow.so$B,out=sb.$r t.aarch64.s 4 >/dev/null; done; cmp sb.1 sb.2 && echo aarch64 det-setarch
echo "--- -R reserved_va"
for r in 1 2; do env -i /opt/qemu/bin/qemu-x86_64 -R 0x100000000 -L /usr/x86_64-linux-gnu -seed 1 -plugin ./shadow.so$A,out=ra.$r t.x86_64.s 4 >/dev/null; done; cmp ra.1 ra.2 && echo x86_64 det-reserved
head -1 sa.1; head -1 ra.1
echo "--- env sensitivity (setarch)"
env -i FOO=barbazqux setarch -R /opt/qemu/bin/qemu-x86_64 -L /usr/x86_64-linux-gnu -seed 1 -plugin ./shadow.so$A,out=sc.1 t.x86_64.s 4 >/dev/null; cmp sa.1 sc.1 || head -1 sc.1
echo "--- one-insn-per-tb equality of S lines"
env -i setarch -R /opt/qemu/bin/qemu-x86_64 -one-insn-per-tb -L /usr/x86_64-linux-gnu -seed 1 -plugin ./shadow.so$A,out=sd.1 t.x86_64.s 4 >/dev/null; cmp sa.1 sd.1 && echo same-with-1insn
