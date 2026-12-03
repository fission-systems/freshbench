(() => {
  const button = document.querySelector("[data-theme-toggle]");
  if (!button) return;
  const root = document.documentElement;
  const preferred = () => matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  let saved;
  try { saved = localStorage.getItem("freshbench-theme"); } catch {}
  if (saved === "light" || saved === "dark") root.dataset.theme = saved;
  // the page's language gives the labels (data-light, data-dark); English is
  // the explicit fallback for a page that does not
  const labels = { light: button.dataset.light || "Light mode", dark: button.dataset.dark || "Dark mode" };
  function label() {
    const theme = root.dataset.theme || preferred();
    button.textContent = theme === "dark" ? labels.light : labels.dark;
  }
  button.hidden = false;
  label();
  button.addEventListener("click", () => {
    const theme = (root.dataset.theme || preferred()) === "dark" ? "light" : "dark";
    root.dataset.theme = theme;
    try { localStorage.setItem("freshbench-theme", theme); } catch {}
    label();
  });
  matchMedia("(prefers-color-scheme: light)").addEventListener("change", label);
})();
