import lldb, os, sys
stops = [int(a, 16) for a in os.environ["STOPS"].split(",")]
dbg = lldb.SBDebugger.Create(); dbg.SetAsync(False)
t = dbg.CreateTarget(os.environ["BIN"]); err = lldb.SBError()
p = t.ConnectRemote(dbg.GetListener(), "connect://127.0.0.1:" + os.environ["PORT"], "gdb-remote", err)
if not err.Success(): print("connect failed", err); sys.exit(1)
dbg.HandleCommand("process handle SIGUSR1 -s false -n false -p true")
for a in stops: t.BreakpointCreateByAddress(a)
out = open(os.environ["OUT"], "w"); hits = {}
while True:
    p.Continue()
    if p.GetState() != lldb.eStateStopped: break
    th = p.GetSelectedThread(); pc = th.GetFrameAtIndex(0).GetPC()
    if pc not in stops: break
    hits[pc] = hits.get(pc, 0) + 1
    pcs = ["%x" % th.GetFrameAtIndex(i).GetPC() for i in range(min(th.GetNumFrames(), 64))]
    out.write("S pc=%x hit=%d frames=%s\n" % (pc, hits[pc], ",".join(pcs)))
out.close(); p.Kill()
