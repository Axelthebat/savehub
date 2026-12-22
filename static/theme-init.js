(function () {
  "use strict";
  try {
    var saved = localStorage.getItem("savehub-theme");
    var theme = saved === "light" || saved === "dark" ? saved : "dark";
    document.documentElement.dataset.theme = theme;
    var meta = document.querySelector('meta[name="theme-color"]');
    if (meta) {
      meta.setAttribute("content", theme === "light" ? "#F5F7FB" : "#101318");
    }
  } catch (_err) {
    document.documentElement.dataset.theme = "dark";
  }
})();
