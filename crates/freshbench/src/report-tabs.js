(() => {
  // One tab of the index page at a time, following the address: #tab-cost
  // shows a tab, and any anchor inside a tab (#main-metrics) shows that tab
  // and opens the folded part holding it. Without this script every section
  // shows, one after another.
  const dash = document.querySelector("[data-dash]");
  if (!dash) return;
  const tabs = [...dash.querySelectorAll("[data-tab]")];
  const links = [...dash.querySelectorAll("[data-tab-link]")];
  function show(id) {
    tabs.forEach((t) => {
      t.hidden = t.dataset.tab !== id;
    });
    links.forEach((a) => {
      if (a.dataset.tabLink === id) a.setAttribute("aria-current", "true");
      else a.removeAttribute("aria-current");
    });
  }
  // A panel keeps its id for readers without this script. With it, the address
  // names the tab with no element to jump to, so a link to a tab opens at the
  // top of the page, title included.
  tabs.forEach((t) => t.removeAttribute("id"));
  function route(jump) {
    const hash = decodeURIComponent(location.hash.slice(1));
    const target = hash && document.getElementById(hash);
    const tab = target
      ? target.closest("[data-tab]")
      : tabs.find((t) => `tab-${t.dataset.tab}` === hash);
    show(tab ? tab.dataset.tab : tabs[0].dataset.tab);
    if (!target) return;
    for (let el = target; el; el = el.parentElement) {
      if (el.tagName === "DETAILS") el.open = true;
    }
    if (jump) target.scrollIntoView();
  }
  // choosing a tab changes the address without moving the page
  links.forEach((a) => {
    a.addEventListener("click", (e) => {
      if (e.ctrlKey || e.metaKey || e.shiftKey || e.button !== 0) return;
      e.preventDefault();
      history.pushState(null, "", a.getAttribute("href"));
      route(false);
    });
  });
  addEventListener("hashchange", () => route(true));
  addEventListener("popstate", () => route(false));
  route(true);
})();
