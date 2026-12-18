import gdb, os
stops = [int(a, 16) for a in os.environ["STOPS"].split(",")]
out = open(os.environ["OUT"], "w")
gdb.execute("set pagination off"); gdb.execute("set confirm off")
gdb.execute("set backtrace past-main on"); gdb.execute("set backtrace limit 64"); gdb.execute("handle SIGUSR1 nostop noprint pass")
gdb.execute("target remote :" + os.environ["PORT"])
for a in stops: gdb.execute("break *0x%x" % a, to_string=True)
hits = {}
while True:
    try: gdb.execute("continue", to_string=True)
    except gdb.error: break
    try: th = gdb.selected_thread()
    except Exception: break
    if th is None or not th.is_valid(): break
    f = gdb.newest_frame(); pc = f.pc()
    if pc not in stops: break
    hits[pc] = hits.get(pc, 0) + 1
    pcs = []
    try:
        while f is not None and len(pcs) < 64:
            pcs.append(f.pc()); f = f.older()
    except gdb.error as e: pcs.append("ERR")
    out.write("S pc=%x hit=%d frames=%s\n" % (pc, hits[pc], ",".join(x if isinstance(x,str) else "%x" % x for x in pcs)))
out.close()
