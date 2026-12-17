(() => {
  // The copy button of a summary page: copies the text box it names. Without
  // this script the button stays hidden and the text can still be selected,
  // or read from the plain text file the page links.
  document.querySelectorAll("[data-copy]").forEach((b) => {
    const box = document.getElementById(b.dataset.copy);
    if (!box) return;
    const label = b.textContent;
    const done = () => {
      b.textContent = b.dataset.copied;
      setTimeout(() => {
        b.textContent = label;
      }, 1500);
    };
    b.hidden = false;
    b.addEventListener("click", () => {
      box.select();
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(box.value).then(done, () => {});
      } else if (document.execCommand("copy")) {
        done();
      }
    });
  });
})();
