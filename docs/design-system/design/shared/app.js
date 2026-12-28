/* Shared interactive helpers for the modular Lattice Design Simulator */
(function () {
  function initNav() {
    var current = location.pathname.split("/").pop() || "workspace.html";
    document.querySelectorAll(".sim-nav a").forEach(function (a) {
      if (a.getAttribute("href") === current) a.classList.add("active");
    });
  }

  function initTabs() {
    document.querySelectorAll("[data-tab-target]").forEach(function (tab) {
      tab.addEventListener("click", function () {
        var group = tab.getAttribute("data-tab-group") || "default";
        var target = tab.getAttribute("data-tab-target");
        document
          .querySelectorAll('[data-tab-group="' + group + '"]')
          .forEach(function (t) { t.classList.remove("on"); });
        tab.classList.add("on");
        document
          .querySelectorAll('[data-panel-group="' + group + '"]')
          .forEach(function (p) {
            p.style.display = p.getAttribute("data-panel-id") === target ? "" : "none";
          });
      });
    });
  }

  function initContextMenus() {
    var menu = document.getElementById("demo-context-menu");
    if (!menu) return;
    document.querySelectorAll("[data-context-target]").forEach(function (el) {
      el.addEventListener("contextmenu", function (e) {
        e.preventDefault();
        var isTab = el.getAttribute("data-context-target") === "tab";
        menu.querySelectorAll("[data-tab-only]").forEach(function (item) {
          item.style.display = isTab ? "" : "none";
        });
        var isProject = el.getAttribute("data-context-target") === "project";
        menu.querySelectorAll("[data-window-only]").forEach(function (item) {
          item.style.display = isProject ? "none" : "";
        });
        menu.style.display = "flex";
        menu.style.left = Math.min(e.clientX, window.innerWidth - 220) + "px";
        menu.style.top = Math.min(e.clientY, window.innerHeight - 160) + "px";
      });
    });
    document.addEventListener("click", function () {
      menu.style.display = "none";
    });
  }

  function initDialogs() {
    function show(id, visible) {
      var dialog = document.getElementById(id);
      if (!dialog) return;
      dialog.style.display = visible ? "flex" : "none";
      var first = dialog.querySelector("[data-autofocus]");
      if (visible && first) first.focus();
    }
    document.querySelectorAll("[data-open]").forEach(function (btn) {
      btn.addEventListener("click", function () { show(btn.getAttribute("data-open"), true); });
    });
    document.querySelectorAll("[data-close]").forEach(function (btn) {
      btn.addEventListener("click", function () { show(btn.getAttribute("data-close"), false); });
    });
    document.addEventListener("keydown", function (e) {
      var chord = e.shiftKey && (e.metaKey || (e.ctrlKey && e.altKey));
      if (chord && e.key.toLowerCase() === "w") {
        e.preventDefault();
        show("force-kill-dialog", true);
      } else if (e.key === "Escape") {
        show("force-kill-dialog", false);
      }
    });
  }

  function initPanelToggle() {
    var body = document.querySelector(".d-body");
    if (!body) return;
    var params = new URLSearchParams(location.search);
    if (params.get("collapsed") === "1") {
      body.classList.add("collapsed");
    }
    if (params.get("tools-collapsed") === "1") {
      body.classList.add("tools-collapsed");
    }
    document.querySelectorAll("[data-toggle-panel]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        body.classList.toggle("collapsed");
      });
    });
    document.querySelectorAll("[data-toggle-tools]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        body.classList.toggle("tools-collapsed");
      });
    });
    document.addEventListener("keydown", function (e) {
      if ((e.metaKey || e.ctrlKey) && e.code === "KeyB") {
        e.preventDefault();
        body.classList.toggle(e.altKey ? "tools-collapsed" : "collapsed");
      }
    });
    document.querySelectorAll("[data-collapse-group]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var id = btn.getAttribute("data-collapse-group");
        var group = document.getElementById(id);
        if (!group) return;
        var compact = group.classList.toggle("is-compact");
        var caret = btn.querySelector("[data-caret]");
        if (caret) caret.textContent = compact ? "▸" : "▾";
      });
    });
  }

  document.addEventListener("DOMContentLoaded", function () {
    initNav();
    initTabs();
    initContextMenus();
    initDialogs();
    initPanelToggle();
  });
})();
