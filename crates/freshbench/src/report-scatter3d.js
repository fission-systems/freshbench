(() => {
  // The 3D view of three ranked metrics (report::scatter3d_block): every
  // tool at its mean GED, coverage and perfect rate, the values the tables
  // print, drawn in a unit cube whose better end of every axis points away
  // from the far bottom corner. Each axis spans the drawn values (its tick
  // labels say from what to what). No combined score is made. Without this
  // script the figure shows the same values as a list.
  const W = 640, H = 460, K = 230;
  const START = { yaw: -0.65, pitch: 0.38 };
  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

  document.querySelectorAll("[data-scatter3d]").forEach((fig) => {
    let pts, lab;
    try {
      pts = JSON.parse(fig.dataset.points);
      lab = JSON.parse(fig.dataset.labels);
    } catch {
      return;
    }
    if (!Array.isArray(pts) || !pts.length) return;
    const svg = fig.querySelector("svg");
    const bar = fig.querySelector(".scatter3d-bar");
    const list = fig.querySelector(".scatter3d-list");
    // every axis spans the drawn values with a margin, not 0 to 100%: the
    // tools sit in a narrow band of each metric, and a full scale would put
    // them all in one corner. The tick labels give each axis' bounds.
    const span = (vs, unit) => {
      let lo = Math.min(...vs), hi = Math.max(...vs);
      const pad = Math.max((hi - lo) * 0.12, unit);
      lo -= pad;
      hi += pad;
      return [lo, hi];
    };
    const unitSpan = (vs) => {
      const [lo, hi] = span(vs, 0.02);
      return [Math.max(0, lo), Math.min(1, hi)];
    };
    const ged = span(pts.map((p) => p.ged), 1);
    ged[0] = Math.max(0, ged[0]);
    const perfect = unitSpan(pts.map((p) => p.perfect));
    const coverage = unitSpan(pts.map((p) => p.coverage));
    const norm = (v, [lo, hi]) => (v - lo) / (hi - lo) - 0.5;
    // cube coordinates in [-0.5, 0.5]: x = GED (lower, so better, to the
    // right), y = perfect rate (up), z = coverage (towards the viewer)
    const world = pts.map((p) => ({
      tool: p.tool,
      // what a pointer over the point shows: the values the tables print
      title: `${p.tool}: ${lab.ged} ${p.ged_lower < p.ged ? p.ged_lower.toFixed(1) + "\u2013" : ""}${p.ged.toFixed(1)}, ` +
        `${lab.coverage} ${(100 * p.coverage).toFixed(1)}%, ${lab.perfect} ${(100 * p.perfect).toFixed(1)}%`,
      at: [-norm(p.ged, ged), norm(p.perfect, perfect), norm(p.coverage, coverage)],
    }));
    const pctTick = (v) => (100 * v).toFixed(0) + "%";
    let { yaw, pitch } = START;

    function project([x, y, z]) {
      const cy = Math.cos(yaw), sy = Math.sin(yaw);
      const cp = Math.cos(pitch), sp = Math.sin(pitch);
      const x1 = x * cy + z * sy;
      const z1 = -x * sy + z * cy;
      const y2 = y * cp - z1 * sp;
      const z2 = y * sp + z1 * cp;
      return [W / 2 + x1 * K, H / 2 - y2 * K, z2];
    }
    const line = (a, b, cls) => {
      const [x1, y1] = project(a), [x2, y2] = project(b);
      return `<line class="${cls}" x1="${x1.toFixed(1)}" y1="${y1.toFixed(1)}" x2="${x2.toFixed(1)}" y2="${y2.toFixed(1)}"/>`;
    };
    const text = (at, s, cls, anchor = "middle") => {
      const [x, y] = project(at);
      return `<text class="${cls}" x="${x.toFixed(1)}" y="${y.toFixed(1)}" text-anchor="${anchor}" dominant-baseline="middle">${esc(s)}</text>`;
    };

    function draw() {
      const h = 0.5, out = [];
      // the cube's twelve edges
      const c = [-h, h];
      for (const a of c) for (const b of c) {
        out.push(line([-h, a, b], [h, a, b], "scatter3d-edge"));
        out.push(line([a, -h, b], [a, h, b], "scatter3d-edge"));
        out.push(line([a, b, -h], [a, b, h], "scatter3d-edge"));
      }
      // the three axes from the corner where every metric is worst
      const o = [-h, -h, -h];
      out.push(line(o, [h, -h, -h], "scatter3d-axis"));
      out.push(line(o, [-h, h, -h], "scatter3d-axis"));
      out.push(line(o, [-h, -h, h], "scatter3d-axis"));
      out.push(text([h, -h - 0.14, -h], lab.ged, "scatter3d-label"));
      out.push(text([-h, -h - 0.05, -h], ged[1].toFixed(0), "scatter3d-tick"));
      out.push(text([h, -h - 0.05, -h], ged[0].toFixed(0), "scatter3d-tick"));
      out.push(text([-h, h + 0.1, -h], lab.perfect, "scatter3d-label"));
      out.push(text([-h - 0.03, -h + 0.03, -h], pctTick(perfect[0]), "scatter3d-tick", "end"));
      out.push(text([-h - 0.03, h, -h], pctTick(perfect[1]), "scatter3d-tick", "end"));
      out.push(text([-h, -h - 0.14, h], lab.coverage, "scatter3d-label"));
      out.push(text([-h - 0.03, -h - 0.04, -h + 0.08], pctTick(coverage[0]), "scatter3d-tick", "end"));
      out.push(text([-h - 0.03, -h, h], pctTick(coverage[1]), "scatter3d-tick", "end"));
      // the points, far first, each with a drop line to the floor
      const placed = world
        .map((p) => ({ p, depth: project(p.at)[2] }))
        .sort((a, b) => a.depth - b.depth || (a.p.tool < b.p.tool ? -1 : 1));
      for (const { p } of placed) {
        const [x, y, z] = p.at;
        out.push(line([x, y, z], [x, -h, z], "scatter3d-drop"));
        const [sx, sy] = project(p.at);
        out.push(`<circle class="scatter3d-pt" cx="${sx.toFixed(1)}" cy="${sy.toFixed(1)}" r="5.5"><title>${esc(p.title)}</title></circle>`);
        out.push(`<text class="scatter3d-name" x="${(sx + 9).toFixed(1)}" y="${sy.toFixed(1)}" dominant-baseline="middle">${esc(p.tool)}</text>`);
      }
      svg.innerHTML = out.join("");
    }

    const clamp = (v) => Math.max(-1.3, Math.min(1.3, v));
    let drag = null;
    svg.addEventListener("pointerdown", (e) => {
      drag = { x: e.clientX, y: e.clientY, yaw, pitch };
      svg.setPointerCapture(e.pointerId);
    });
    svg.addEventListener("pointermove", (e) => {
      if (!drag) return;
      yaw = drag.yaw + (e.clientX - drag.x) * 0.01;
      pitch = clamp(drag.pitch + (e.clientY - drag.y) * 0.01);
      draw();
    });
    const stop = () => { drag = null; };
    svg.addEventListener("pointerup", stop);
    svg.addEventListener("pointercancel", stop);
    svg.addEventListener("keydown", (e) => {
      const step = { ArrowLeft: [-0.1, 0], ArrowRight: [0.1, 0], ArrowUp: [0, -0.1], ArrowDown: [0, 0.1] }[e.key];
      if (!step) return;
      e.preventDefault();
      yaw += step[0];
      pitch = clamp(pitch + step[1]);
      draw();
    });
    fig.querySelector("[data-scatter3d-reset]").addEventListener("click", () => {
      ({ yaw, pitch } = START);
      draw();
    });
    bar.hidden = false;
    svg.removeAttribute("hidden"); // an SVG element has no hidden property
    list.hidden = true;
    draw();
  });
})();
