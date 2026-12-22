"use strict";

var SVG_NS = "http://www.w3.org/2000/svg";
var ICON_SPRITE = "/static/icons.svg";

function formatFileSize(bytes) {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
}

function createIcon(name, size, extraClass) {
  var svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("class", extraClass ? "icon " + extraClass : "icon");
  svg.setAttribute("width", String(size || 16));
  svg.setAttribute("height", String(size || 16));
  svg.setAttribute("aria-hidden", "true");

  var use = document.createElementNS(SVG_NS, "use");
  use.setAttribute("href", ICON_SPRITE + "#" + name);
  svg.appendChild(use);
  return svg;
}

function setIconName(svgEl, name) {
  if (!svgEl) return;
  var use = svgEl.querySelector("use");
  if (use) {
    use.setAttribute("href", ICON_SPRITE + "#" + name);
  }
}

// Works on both HTTPS/localhost (Clipboard API) and HTTP over WireGuard/LAN (execCommand fallback)
function copyText(text, onDone, onError) {
  if (!text) {
    onError();
    return;
  }
  if (navigator.clipboard && window.isSecureContext) {
    navigator.clipboard.writeText(text).then(onDone, function () {
      fallbackCopy(text, onDone, onError);
    });
    return;
  }
  fallbackCopy(text, onDone, onError);
}

function fallbackCopy(text, onDone, onError) {
  try {
    var ta = document.createElement("textarea");
    ta.value = text;
    ta.setAttribute("readonly", "");
    ta.className = "clipboard-sandbox";
    document.body.appendChild(ta);
    ta.select();
    ta.setSelectionRange(0, text.length);
    var ok = document.execCommand("copy");
    document.body.removeChild(ta);
    if (ok) onDone();
    else onError();
  } catch (_err) {
    onError();
  }
}

function extractCodesText(target) {
  if (!target) return "";
  var items = target.querySelectorAll(".recovery-code-item");
  if (items.length > 0) {
    var lines = [];
    items.forEach(function (el) {
      var val = el.textContent ? el.textContent.trim() : "";
      if (val) lines.push(val);
    });
    return lines.join("\n");
  }
  return target.textContent ? target.textContent.trim() : "";
}

function showToast(message, kind) {
  var region = document.getElementById("toast-region");
  if (!region || !message) return;

  var toastKind = kind === "error" || kind === "success" ? kind : "info";
  while (region.children.length >= 4) {
    region.removeChild(region.firstElementChild);
  }

  var toast = document.createElement("div");
  toast.className = "toast toast-" + toastKind;
  toast.setAttribute("role", toastKind === "error" ? "alert" : "status");

  var iconName = toastKind === "error" ? "alert-circle" : "check";
  toast.appendChild(createIcon(iconName, 16, "toast-icon"));

  var text = document.createElement("span");
  text.className = "toast-message";
  text.textContent = message;
  toast.appendChild(text);

  var closeBtn = document.createElement("button");
  closeBtn.type = "button";
  closeBtn.className = "toast-close";
  closeBtn.setAttribute("aria-label", "Fechar notificação");
  closeBtn.appendChild(createIcon("x", 14));
  toast.appendChild(closeBtn);

  var timer = null;
  function dismiss() {
    if (timer) {
      window.clearTimeout(timer);
      timer = null;
    }
    if (toast.parentNode) {
      toast.parentNode.removeChild(toast);
    }
  }

  closeBtn.addEventListener("click", dismiss);
  region.appendChild(toast);

  timer = window.setTimeout(dismiss, toastKind === "error" ? 6500 : 4200);
}

window.showToast = showToast;
document.addEventListener("savehub:toast", function (event) {
  var detail = event && event.detail ? event.detail : null;
  if (detail && detail.message) {
    showToast(detail.message, detail.kind);
  }
});

function setFormLoading(form, isLoading) {
  var buttons = form.querySelectorAll('button[type="submit"], input[type="submit"]');
  if (isLoading) {
    form.setAttribute("data-submitting", "true");
    buttons.forEach(function (btn) {
      btn.classList.add("is-loading");
      btn.setAttribute("aria-busy", "true");
    });
    window.setTimeout(function () {
      if (form.getAttribute("data-submitting") === "true") {
        buttons.forEach(function (btn) {
          btn.disabled = true;
        });
      }
    }, 0);
  } else {
    form.removeAttribute("data-submitting");
    buttons.forEach(function (btn) {
      btn.classList.remove("is-loading");
      btn.removeAttribute("aria-busy");
      btn.disabled = false;
    });
  }
}

document.addEventListener("DOMContentLoaded", function () {
  // Restore submit buttons if navigating back via bfcache
  window.addEventListener("pageshow", function (event) {
    if (event.persisted) {
      document.querySelectorAll("form[data-submitting]").forEach(function (form) {
        setFormLoading(form, false);
      });
    }
  });

  // Mobile menu toggle
  var menuBtn = document.querySelector(".mobile-menu-btn");
  var mainNav = document.getElementById("main-nav");
  if (menuBtn && mainNav) {
    function setMenuOpen(isOpen) {
      mainNav.classList.toggle("is-open", isOpen);
      menuBtn.setAttribute("aria-expanded", isOpen ? "true" : "false");
      menuBtn.setAttribute("aria-label", isOpen ? "Fechar menu" : "Abrir menu");
    }

    menuBtn.addEventListener("click", function () {
      var expanded = menuBtn.getAttribute("aria-expanded") === "true";
      setMenuOpen(!expanded);
    });

    document.addEventListener("click", function (event) {
      if (!mainNav.classList.contains("is-open")) return;
      if (!mainNav.contains(event.target) && !menuBtn.contains(event.target)) {
        setMenuOpen(false);
      }
    });

    document.addEventListener("keydown", function (event) {
      if (event.key === "Escape" && mainNav.classList.contains("is-open")) {
        setMenuOpen(false);
        menuBtn.focus();
      }
    });

    window.addEventListener("resize", function () {
      if (window.getComputedStyle(menuBtn).display === "none" && mainNav.classList.contains("is-open")) {
        setMenuOpen(false);
      }
    });
  }

  // Close <details class="nav-dropdown"> on Escape or outside click
  var navDropdowns = document.querySelectorAll("details.nav-dropdown");
  if (navDropdowns.length > 0) {
    document.addEventListener("click", function (event) {
      navDropdowns.forEach(function (dropdown) {
        if (dropdown.open && !dropdown.contains(event.target)) {
          dropdown.open = false;
        }
      });
    });

    document.addEventListener("keydown", function (event) {
      if (event.key !== "Escape") return;
      navDropdowns.forEach(function (dropdown) {
        if (dropdown.open) {
          dropdown.open = false;
          var summary = dropdown.querySelector("summary");
          if (summary) summary.focus();
        }
      });
    });
  }

  // Sync sidebar filter drawer with (min-width: 1024px)
  var facetDrawer = document.querySelector(".facet-drawer");
  if (facetDrawer && typeof window.matchMedia === "function") {
    var desktopMq = window.matchMedia("(min-width: 1024px)");
    function syncFacetDrawer(matches) {
      if (matches) {
        facetDrawer.setAttribute("open", "");
      } else {
        facetDrawer.removeAttribute("open");
      }
    }
    syncFacetDrawer(desktopMq.matches);
    if (typeof desktopMq.addEventListener === "function") {
      desktopMq.addEventListener("change", function (event) {
        syncFacetDrawer(event.matches);
      });
    } else if (typeof desktopMq.addListener === "function") {
      desktopMq.addListener(function (event) {
        syncFacetDrawer(event.matches);
      });
    }
  }

  // HTMX hooks: sync hidden inputs, smooth pagination scroll, accessible error toasts
  var scrollAfterPagination = false;
  document.addEventListener("click", function (event) {
    var link = event.target.closest ? event.target.closest("[data-pagination-link]") : null;
    if (link) {
      scrollAfterPagination = true;
    }
  });

  document.body.addEventListener("htmx:afterSwap", function (event) {
    var target = event.detail && event.detail.target ? event.detail.target : null;
    var gridContainer = document.getElementById("save-grid-container");
    if (gridContainer) {
      var viewHidden = document.getElementById("catalog-view-hidden");
      if (viewHidden) {
        viewHidden.value = gridContainer.getAttribute("data-view") || "grid";
      }
      var tagHidden = document.getElementById("catalog-tag-hidden");
      if (tagHidden) {
        var tags = gridContainer.getAttribute("data-tags") || "";
        tagHidden.value = tags;
        tagHidden.disabled = !tags;
      }
    }

    if (scrollAfterPagination && target && target.id === "save-grid-container") {
      scrollAfterPagination = false;
      var catalogContent = document.querySelector(".catalog-content") || gridContainer;
      if (catalogContent) {
        var reduceMotion =
          typeof window.matchMedia === "function" &&
          window.matchMedia("(prefers-reduced-motion: reduce)").matches;
        catalogContent.scrollIntoView({ behavior: reduceMotion ? "auto" : "smooth", block: "start" });
      }
    }
  });

  document.body.addEventListener("htmx:responseError", function (event) {
    scrollAfterPagination = false;
    var status = event.detail && event.detail.xhr ? event.detail.xhr.status : "";
    showToast(
      status
        ? "Erro ao atualizar resultados (HTTP " + status + "). Tente novamente."
        : "Erro ao atualizar resultados. Tente novamente.",
      "error"
    );
  });

  document.body.addEventListener("htmx:sendError", function () {
    scrollAfterPagination = false;
    showToast("Falha de conexão com o servidor. Verifique sua rede.", "error");
  });

  document.body.addEventListener("htmx:timeout", function () {
    scrollAfterPagination = false;
    showToast("Tempo limite esgotado ao carregar os dados.", "error");
  });

  document.body.addEventListener("htmx:swapError", function () {
    scrollAfterPagination = false;
    showToast("Erro ao exibir a resposta do servidor.", "error");
  });

  // Keyboard shortcut "/" focuses catalog search input (guarded against inputs & open dialogs)
  var searchInput = document.getElementById("search-q");
  if (searchInput) {
    document.addEventListener("keydown", function (event) {
      if (event.key !== "/" || event.ctrlKey || event.metaKey || event.altKey) return;
      if (document.querySelector("dialog[open]")) return;
      var active = document.activeElement;
      var tag = active ? active.tagName : "";
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        (active && active.isContentEditable)
      ) {
        return;
      }
      event.preventDefault();
      searchInput.focus();
      searchInput.select();
    });
  }

  // Confirmation prompt for destructive forms
  document.querySelectorAll("form[data-confirm]").forEach(function (form) {
    form.addEventListener("submit", function (event) {
      var message = form.getAttribute("data-confirm") || "Confirmar ação?";
      if (!window.confirm(message)) {
        event.preventDefault();
      }
    });
  });

  // Password show/hide toggle
  document.querySelectorAll("[data-password-toggle]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var inputId = btn.getAttribute("data-password-toggle");
      var input = inputId ? document.getElementById(inputId) : null;
      if (!input) return;

      var show = input.type === "password";
      input.type = show ? "text" : "password";
      btn.setAttribute("aria-pressed", show ? "true" : "false");
      btn.setAttribute("aria-label", show ? "Ocultar senha" : "Mostrar senha");
      setIconName(btn.querySelector("svg"), show ? "eye-off" : "eye");
    });
  });

  // Copy buttons (SHA-256 hash, share links, and recovery codes)
  document.querySelectorAll("[data-copy-target], [data-copy-value]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var explicitValue = btn.getAttribute("data-copy-value");
      var targetId = btn.getAttribute("data-copy-target");
      var target = targetId ? document.getElementById(targetId) : null;
      var text = explicitValue !== null ? explicitValue : extractCodesText(target);

      var feedbackId = btn.getAttribute("data-feedback-target");
      var feedback = feedbackId ? document.getElementById(feedbackId) : null;
      var label = btn.getAttribute("data-copy-label") || "Copiado!";

      copyText(
        text,
        function () {
          if (feedback) {
            feedback.classList.remove("is-error");
            feedback.textContent = label;
          }
          showToast(label, "success");
        },
        function () {
          var errMsg = "Não foi possível copiar automaticamente. Selecione o texto e copie manualmente.";
          if (feedback) {
            feedback.classList.add("is-error");
            feedback.textContent = errMsg;
          }
          showToast(errMsg, "error");
        }
      );
    });
  });

  // Download recovery codes as .txt
  document.querySelectorAll("[data-download-codes]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var targetId = btn.getAttribute("data-download-codes");
      var target = targetId ? document.getElementById(targetId) : null;
      var codesText = extractCodesText(target);
      if (!codesText) {
        showToast("Nenhum código encontrado para baixar.", "error");
        return;
      }

      var content =
        "SaveHub — Códigos de recuperação (uso único)\n" +
        "Guarde este arquivo em um local seguro.\n\n" +
        codesText +
        "\n";
      var blob = new Blob([content], { type: "text/plain;charset=utf-8" });
      var url = URL.createObjectURL(blob);
      var link = document.createElement("a");
      link.href = url;
      link.download = "savehub-recovery-codes.txt";
      document.body.appendChild(link);
      link.click();
      document.body.removeChild(link);
      window.setTimeout(function () {
        URL.revokeObjectURL(url);
      }, 1000);
      showToast("Arquivo savehub-recovery-codes.txt baixado.", "success");
    });
  });

  // Print button (CSP-safe replacement for inline onclick)
  document.querySelectorAll("[data-print]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      window.print();
    });
  });

  // Native <dialog> open/close + click outside
  document.querySelectorAll("[data-dialog-open]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var id = btn.getAttribute("data-dialog-open");
      var dialog = id ? document.getElementById(id) : null;
      if (dialog && typeof dialog.showModal === "function") {
        dialog.showModal();
      }
    });
  });

  document.querySelectorAll("[data-dialog-close]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var id = btn.getAttribute("data-dialog-close");
      var dialog = id ? document.getElementById(id) : null;
      if (dialog && typeof dialog.close === "function") {
        dialog.close();
      }
    });
  });

  document.querySelectorAll("dialog").forEach(function (dialog) {
    dialog.addEventListener("click", function (event) {
      if (event.target === dialog) {
        dialog.close();
      }
    });
    if (dialog.getAttribute("data-auto-open") === "true" && typeof dialog.showModal === "function") {
      dialog.showModal();
      var hi = document.getElementById("highlighted-share-input");
      if (hi) hi.select();
    }
  });

  // Gallery thumbnail switcher + Lightbox with prev/next & counter
  var mainImg = document.getElementById("gallery-main-image");
  var thumbBtns = Array.prototype.slice.call(document.querySelectorAll("[data-gallery-src]"));
  var galleryItems = [];
  if (thumbBtns.length > 0) {
    thumbBtns.forEach(function (btn) {
      galleryItems.push({
        src: btn.getAttribute("data-gallery-src") || "",
        alt: btn.getAttribute("data-gallery-alt") || ""
      });
    });
  } else if (mainImg) {
    galleryItems.push({
      src: mainImg.getAttribute("src") || "",
      alt: mainImg.getAttribute("alt") || ""
    });
  }

  var currentGalleryIndex = 0;

  function selectGalleryIndex(index) {
    if (galleryItems.length === 0) return;
    currentGalleryIndex = ((index % galleryItems.length) + galleryItems.length) % galleryItems.length;
    var item = galleryItems[currentGalleryIndex];

    if (mainImg && item.src) {
      mainImg.setAttribute("src", item.src);
      if (item.alt) mainImg.setAttribute("alt", item.alt);
    }

    thumbBtns.forEach(function (btn, idx) {
      var isActive = idx === currentGalleryIndex;
      btn.classList.toggle("active", isActive);
      btn.setAttribute("aria-pressed", isActive ? "true" : "false");
    });

    updateLightbox();
  }

  thumbBtns.forEach(function (btn, idx) {
    btn.addEventListener("click", function () {
      selectGalleryIndex(idx);
    });
  });

  var zoomTrigger = document.getElementById("gallery-zoom-trigger");
  var lightboxDialog = document.getElementById("lightbox-dialog");
  var lightboxImg = document.getElementById("lightbox-image");
  var lightboxCounter = document.getElementById("lightbox-counter");
  var lightboxPrev = document.getElementById("lightbox-prev");
  var lightboxNext = document.getElementById("lightbox-next");

  function updateLightbox() {
    if (!lightboxDialog || !lightboxImg || galleryItems.length === 0) return;
    var item = galleryItems[currentGalleryIndex];
    if (lightboxDialog.open && item.src) {
      lightboxImg.setAttribute("src", item.src);
      if (item.alt) lightboxImg.setAttribute("alt", item.alt);
    }
    if (lightboxCounter) {
      lightboxCounter.textContent = (currentGalleryIndex + 1) + " / " + galleryItems.length;
    }
  }

  if (zoomTrigger && lightboxDialog && lightboxImg && mainImg) {
    zoomTrigger.addEventListener("click", function () {
      if (typeof lightboxDialog.showModal === "function") {
        lightboxDialog.showModal();
        updateLightbox();
      }
    });

    lightboxDialog.addEventListener("close", function () {
      lightboxImg.removeAttribute("src");
    });

    if (lightboxPrev) {
      lightboxPrev.addEventListener("click", function () {
        selectGalleryIndex(currentGalleryIndex - 1);
      });
    }

    if (lightboxNext) {
      lightboxNext.addEventListener("click", function () {
        selectGalleryIndex(currentGalleryIndex + 1);
      });
    }

    document.addEventListener("keydown", function (event) {
      if (!lightboxDialog.open || galleryItems.length <= 1) return;
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        selectGalleryIndex(currentGalleryIndex - 1);
      } else if (event.key === "ArrowRight") {
        event.preventDefault();
        selectGalleryIndex(currentGalleryIndex + 1);
      }
    });
  }

  // Title presets + character counter
  var titleInput = document.getElementById("save-title");
  var titleCounter = document.getElementById("title-counter");
  function updateTitleCounter() {
    if (titleInput && titleCounter) {
      titleCounter.textContent = titleInput.value.length + "/140";
    }
  }
  if (titleInput) {
    updateTitleCounter();
    titleInput.addEventListener("input", updateTitleCounter);
    document.querySelectorAll("[data-title-preset]").forEach(function (btn) {
      btn.addEventListener("click", function () {
        var preset = btn.getAttribute("data-title-preset") || "";
        var cur = titleInput.value.trim();
        if (!cur) {
          titleInput.value = preset;
        } else if (cur.toLowerCase().indexOf(preset.toLowerCase()) === -1) {
          titleInput.value = (cur + " — " + preset).slice(0, 140);
        }
        updateTitleCounter();
        titleInput.focus();
      });
    });
  }

  // Bio character counter
  var bioInput = document.getElementById("bio");
  var bioCounter = document.getElementById("bio-counter");
  function updateBioCounter() {
    if (bioInput && bioCounter) {
      bioCounter.textContent = bioInput.value.length + "/1000";
    }
  }
  if (bioInput && bioCounter) {
    updateBioCounter();
    bioInput.addEventListener("input", updateBioCounter);
  }

  // Interactive Tag Chip Editor (progressively enhances #tags-input)
  var tagsInput = document.getElementById("tags-input");
  var tagsChipsBox = document.getElementById("tag-editor-chips");
  var tagPresetBtns = document.querySelectorAll("[data-tag-preset]");
  if (tagsInput && tagsChipsBox) {
    function parseTags(raw) {
      var seen = {};
      var list = [];
      raw.split(",").forEach(function (part) {
        var clean = part.trim().toLowerCase().replace(/\s+/g, " ").slice(0, 32);
        if (clean && !seen[clean] && list.length < 10) {
          seen[clean] = true;
          list.push(clean);
        }
      });
      return list;
    }

    function renderTagChips(focusIndex) {
      var tags = parseTags(tagsInput.value);
      tagsChipsBox.textContent = "";
      var removeButtons = [];

      tags.forEach(function (tag, idx) {
        var chip = document.createElement("span");
        chip.className = "selected-tag-chip";
        chip.appendChild(document.createTextNode("#" + tag));

        var rm = document.createElement("button");
        rm.type = "button";
        rm.className = "tag-remove-btn";
        rm.setAttribute("aria-label", "Remover tag " + tag);
        rm.appendChild(createIcon("x", 12));
        rm.addEventListener("click", function () {
          var next = parseTags(tagsInput.value).filter(function (t) {
            return t !== tag;
          });
          tagsInput.value = next.join(", ");
          renderTagChips(idx);
        });
        removeButtons.push(rm);
        chip.appendChild(rm);
        tagsChipsBox.appendChild(chip);
      });

      tagPresetBtns.forEach(function (btn) {
        var preset = (btn.getAttribute("data-tag-preset") || "").toLowerCase();
        var isActive = tags.indexOf(preset) !== -1;
        btn.classList.toggle("active", isActive);
        btn.setAttribute("aria-pressed", isActive ? "true" : "false");
      });

      if (typeof focusIndex === "number") {
        if (removeButtons.length === 0) {
          tagsInput.focus();
        } else {
          var targetIdx = Math.min(focusIndex, removeButtons.length - 1);
          removeButtons[targetIdx].focus();
        }
      }
    }

    renderTagChips();
    tagsInput.addEventListener("input", function () {
      renderTagChips();
    });
    tagsInput.addEventListener("keydown", function (event) {
      if (event.key === "Enter" || event.key === ",") {
        event.preventDefault();
        var normalized = parseTags(tagsInput.value);
        tagsInput.value = normalized.join(", ");
        renderTagChips();
      }
    });
    tagsInput.addEventListener("blur", function () {
      tagsInput.value = parseTags(tagsInput.value).join(", ");
      renderTagChips();
    });

    tagPresetBtns.forEach(function (btn) {
      btn.addEventListener("click", function () {
        var preset = (btn.getAttribute("data-tag-preset") || "").toLowerCase();
        var current = parseTags(tagsInput.value);
        var idx = current.indexOf(preset);
        if (idx !== -1) {
          current.splice(idx, 1);
        } else if (current.length < 10) {
          current.push(preset);
        }
        tagsInput.value = current.join(", ");
        renderTagChips();
      });
    });
  }

  // Drag & Drop highlight on upload dropzones
  document.querySelectorAll(".dropzone").forEach(function (zone) {
    ["dragenter", "dragover"].forEach(function (evtName) {
      zone.addEventListener(evtName, function () {
        zone.classList.add("is-dragover");
      });
    });
    ["dragleave", "drop"].forEach(function (evtName) {
      zone.addEventListener(evtName, function () {
        zone.classList.remove("is-dragover");
      });
    });
  });

  // Save file info preview + reset on cancel
  var saveInput = document.getElementById("save-file");
  var saveInfo = document.getElementById("save-file-info");
  if (saveInput && saveInfo) {
    saveInput.addEventListener("change", function () {
      if (saveInput.files && saveInput.files.length > 0) {
        var file = saveInput.files[0];
        saveInfo.textContent =
          "Selecionado: " + file.name + " (" + formatFileSize(file.size) + ")";
      } else {
        saveInfo.textContent = saveInfo.getAttribute("data-default-hint") || "";
      }
    });
  }

  // Existing image remove dimming
  document.querySelectorAll('input[name="remove_images"]').forEach(function (checkbox) {
    function syncDimming() {
      var item = checkbox.closest(".existing-image-item");
      if (item) {
        item.classList.toggle("is-marked-remove", checkbox.checked);
      }
    }
    syncDimming();
    checkbox.addEventListener("change", syncDimming);
  });

  // Screenshot image previews + pick which image becomes cover
  var imagesInput = document.getElementById("images");
  var imagesInfo = document.getElementById("images-info");
  var previewContainer = document.getElementById("images-preview");
  var coverIndexInput = document.getElementById("cover-index-input");
  if (imagesInput && previewContainer) {
    var activeUrls = [];
    var selectedCover = 0;

    function updateCoverButtons() {
      previewContainer.querySelectorAll(".preview-cover-btn").forEach(function (btn, idx) {
        var isCover = idx === selectedCover;
        btn.classList.toggle("is-cover", isCover);
        btn.setAttribute("aria-pressed", isCover ? "true" : "false");
        btn.textContent = isCover ? "Capa" : "Definir capa";
      });
      if (coverIndexInput) {
        coverIndexInput.value = String(selectedCover);
      }
    }

    imagesInput.addEventListener("change", function () {
      activeUrls.forEach(function (url) {
        URL.revokeObjectURL(url);
      });
      activeUrls = [];
      previewContainer.textContent = "";
      selectedCover = 0;

      if (!imagesInput.files || imagesInput.files.length === 0) {
        if (coverIndexInput) coverIndexInput.value = "0";
        if (imagesInfo) {
          imagesInfo.textContent = imagesInfo.getAttribute("data-default-hint") || "";
        }
        return;
      }

      var validFiles = Array.prototype.filter.call(imagesInput.files, function (file) {
        return file.type && file.type.indexOf("image/") === 0;
      });

      if (imagesInfo) {
        if (validFiles.length === 0) {
          imagesInfo.textContent = imagesInfo.getAttribute("data-default-hint") || "";
        } else {
          imagesInfo.textContent = validFiles.length + " imagem(ns) selecionada(s).";
        }
      }

      validFiles.forEach(function (file, validIdx) {
        var url = URL.createObjectURL(file);
        activeUrls.push(url);

        var wrap = document.createElement("div");
        wrap.className = "preview-thumb";
        var img = document.createElement("img");
        img.src = url;
        img.alt = "Prévia: " + file.name;
        wrap.appendChild(img);

        if (coverIndexInput) {
          var btn = document.createElement("button");
          btn.type = "button";
          btn.className = "preview-cover-btn";
          btn.setAttribute("aria-label", "Definir " + file.name + " como capa");
          btn.addEventListener("click", function () {
            selectedCover = validIdx;
            updateCoverButtons();
          });
          wrap.appendChild(btn);
        }

        previewContainer.appendChild(wrap);
      });

      if (coverIndexInput) {
        updateCoverButtons();
      }
    });
  }

  // Progressive upload progress bar & safe DOMParser error handling on save form
  function showFormError(form, message) {
    var container = form.parentElement || document;
    var existing = container.querySelector(".alert-error[data-upload-error]");
    if (!existing) {
      existing = container.querySelector(".alert-error");
    }
    if (!existing) {
      existing = document.createElement("div");
      existing.className = "alert alert-error";
      existing.setAttribute("role", "alert");
      existing.setAttribute("data-upload-error", "true");
      existing.setAttribute("tabindex", "-1");
      form.parentNode.insertBefore(existing, form);
    }
    existing.setAttribute("tabindex", "-1");
    existing.textContent = message;
    existing.focus();
    showToast(message, "error");
  }

  document.querySelectorAll("form[data-upload-progress]").forEach(function (form) {
    form.addEventListener("submit", function (event) {
      if (event.defaultPrevented) return;
      if (form.getAttribute("data-submitting") === "true") {
        event.preventDefault();
        return;
      }

      if (!window.XMLHttpRequest || !window.FormData) {
        setFormLoading(form, true);
        return;
      }

      event.preventDefault();
      var wrap = document.getElementById("upload-progress-wrap");
      var bar = document.getElementById("upload-progress-bar");
      var label = document.getElementById("upload-progress-label");
      var stats = document.getElementById("upload-progress-stats");

      setFormLoading(form, true);
      if (wrap) wrap.hidden = false;
      if (bar) {
        bar.value = 0;
        bar.max = 100;
        bar.textContent = "0%";
      }
      if (label) label.textContent = "Enviando arquivos…";
      if (stats) stats.textContent = "0%";

      var xhr = new XMLHttpRequest();
      var action = form.getAttribute("action") || window.location.href;
      xhr.open("POST", action, true);

      xhr.upload.addEventListener("progress", function (progressEvent) {
        if (!progressEvent.lengthComputable) return;
        var pct = Math.min(100, Math.round((progressEvent.loaded / progressEvent.total) * 100));
        if (bar) {
          bar.value = pct;
          bar.textContent = pct + "%";
        }
        if (stats) {
          stats.textContent =
            pct + "% · " + formatFileSize(progressEvent.loaded) + " / " + formatFileSize(progressEvent.total);
        }
        if (pct === 100 && label) {
          label.textContent = "Processando no servidor…";
        }
      });

      function resetProgress() {
        setFormLoading(form, false);
        if (wrap) wrap.hidden = true;
      }

      xhr.addEventListener("load", function () {
        var finalUrl = xhr.responseURL || "";
        if (xhr.status >= 200 && xhr.status < 300) {
          if (finalUrl && finalUrl !== window.location.href) {
            window.location.assign(finalUrl);
            return;
          }
          var okDoc = new DOMParser().parseFromString(xhr.responseText || "", "text/html");
          var okErr = okDoc.querySelector(".alert-error");
          if (okErr && okErr.textContent) {
            resetProgress();
            showFormError(form, okErr.textContent.trim());
            return;
          }
          window.location.reload();
          return;
        }

        resetProgress();
        var errDoc = new DOMParser().parseFromString(xhr.responseText || "", "text/html");
        var errEl = errDoc.querySelector(".alert-error, .error-message");
        var msg =
          errEl && errEl.textContent
            ? errEl.textContent.trim()
            : "Falha ao enviar o save (HTTP " + xhr.status + "). Tente novamente.";
        showFormError(form, msg);
      });

      xhr.addEventListener("error", function () {
        resetProgress();
        showFormError(form, "Falha de conexão durante o envio. Verifique sua rede e tente novamente.");
      });

      xhr.addEventListener("abort", function () {
        resetProgress();
        showToast("Envio cancelado.", "info");
      });

      xhr.send(new FormData(form));
    });
  });

  // Double-submit guard on regular POST forms
  document.querySelectorAll("form").forEach(function (form) {
    if (form.hasAttribute("data-upload-progress") || form.hasAttribute("data-no-loading")) {
      return;
    }
    var method = (form.getAttribute("method") || "get").toLowerCase();
    if (method !== "post") return;

    form.addEventListener("submit", function (event) {
      if (event.defaultPrevented) return;
      if (form.getAttribute("data-submitting") === "true") {
        event.preventDefault();
        return;
      }
      setFormLoading(form, true);
    });
  });

  // Theme toggle (dark / light, CSP-safe via data-theme + localStorage)
  var themeToggleBtn = document.querySelector(".theme-toggle-btn");
  var themeColorMeta = document.querySelector('meta[name="theme-color"]');

  function syncThemeButton(theme) {
    if (!themeToggleBtn) return;
    var isLight = theme === "light";
    themeToggleBtn.setAttribute("aria-pressed", isLight ? "true" : "false");
    themeToggleBtn.setAttribute(
      "aria-label",
      isLight ? "Ativar tema escuro" : "Ativar tema claro"
    );
    if (themeColorMeta) {
      themeColorMeta.setAttribute("content", isLight ? "#F5F7FB" : "#101318");
    }
  }

  var initialTheme = document.documentElement.dataset.theme === "light" ? "light" : "dark";
  syncThemeButton(initialTheme);

  if (themeToggleBtn) {
    themeToggleBtn.addEventListener("click", function () {
      var nextTheme = document.documentElement.dataset.theme === "light" ? "dark" : "light";
      document.documentElement.dataset.theme = nextTheme;
      try {
        localStorage.setItem("savehub-theme", nextTheme);
      } catch (_err) {
        // Ignore storage errors (private browsing)
      }
      syncThemeButton(nextTheme);
    });
  }
});
