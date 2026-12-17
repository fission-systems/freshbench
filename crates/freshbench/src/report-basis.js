(() => {
  // The rank basis toggle: the page renders both views, the leaderboard's
  // (data-basis=scored) shown and the common-rows one (data-basis=common)
  // hidden. Without this script the toggles stay hidden and the page shows
  // the leaderboard's view only.
  const toggles = document.querySelectorAll("[data-basis-toggle]");
  if (!toggles.length) return;
  function choose(basis) {
    document.querySelectorAll("[data-basis]").forEach((el) => {
      el.hidden = el.dataset.basis !== basis;
    });
    document.querySelectorAll("[data-basis-set]").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.dataset.basisSet === basis));
    });
  }
  toggles.forEach((t) => {
    t.hidden = false;
    t.querySelectorAll("[data-basis-set]").forEach((b) => {
      b.addEventListener("click", () => choose(b.dataset.basisSet));
    });
  });
})();
