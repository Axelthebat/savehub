"use strict";

function formatFileSize(bytes) {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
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
    ta.style.position = "fixed";
    ta.style.top = "-9999px";
    ta.style.opacity = "0";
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

document.addEventListener("DOMContentLoaded", function () {
  // Collapse mobile filter drawer on narrow screens initially
  var facetDrawer = document.querySelector(".facet-drawer");
  if (facetDrawer && window.innerWidth < 960) {
    facetDrawer.removeAttribute("open");
  }

  // Keyboard shortcut "/" focuses catalog search input
  var searchInput = document.getElementById("search-q");
  if (searchInput) {
    document.addEventListener("keydown", function (event) {
      if (event.key !== "/" || event.ctrlKey || event.metaKey || event.altKey) return;
      var tag = document.activeElement ? document.activeElement.tagName : "";
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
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

  // Copy buttons (SHA-256 hash and share links)
  document.querySelectorAll("[data-copy-target], [data-copy-value]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var explicitValue = btn.getAttribute("data-copy-value");
      var targetId = btn.getAttribute("data-copy-target");
      var target = targetId ? document.getElementById(targetId) : null;
      var text = explicitValue !== null ? explicitValue : target && target.textContent ? target.textContent.trim() : "";

      var feedbackId = btn.getAttribute("data-feedback-target");
      var feedback = feedbackId ? document.getElementById(feedbackId) : null;
      var label = btn.getAttribute("data-copy-label") || "Copiado!";

      copyText(
        text,
        function () {
          if (feedback) feedback.textContent = label;
        },
        function () {
          if (feedback) feedback.textContent = "Selecione o texto e copie manualmente.";
        }
      );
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

  // Gallery thumbnail switcher + Lightbox
  var mainImg = document.getElementById("gallery-main-image");
  var thumbBtns = document.querySelectorAll("[data-gallery-src]");
  if (mainImg && thumbBtns.length > 0) {
    thumbBtns.forEach(function (btn) {
      btn.addEventListener("click", function () {
        var src = btn.getAttribute("data-gallery-src");
        if (!src) return;
        mainImg.setAttribute("src", src);
        thumbBtns.forEach(function (other) {
          other.classList.remove("active");
        });
        btn.classList.add("active");
      });
    });
  }

  var zoomTrigger = document.getElementById("gallery-zoom-trigger");
  var lightboxDialog = document.getElementById("lightbox-dialog");
  var lightboxImg = document.getElementById("lightbox-image");
  if (zoomTrigger && lightboxDialog && lightboxImg && mainImg) {
    zoomTrigger.addEventListener("click", function () {
      var src = mainImg.getAttribute("src");
      if (!src) return;
      lightboxImg.setAttribute("src", src);
      if (typeof lightboxDialog.showModal === "function") {
        lightboxDialog.showModal();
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

    function renderTagChips() {
      var tags = parseTags(tagsInput.value);
      tagsChipsBox.textContent = "";
      tags.forEach(function (tag) {
        var chip = document.createElement("span");
        chip.className = "selected-tag-chip";
        chip.appendChild(document.createTextNode("#" + tag));

        var rm = document.createElement("button");
        rm.type = "button";
        rm.className = "tag-remove-btn";
        rm.setAttribute("aria-label", "Remover tag " + tag);
        rm.textContent = "×";
        rm.addEventListener("click", function () {
          var next = parseTags(tagsInput.value).filter(function (t) {
            return t !== tag;
          });
          tagsInput.value = next.join(", ");
          renderTagChips();
        });
        chip.appendChild(rm);
        tagsChipsBox.appendChild(chip);
      });

      tagPresetBtns.forEach(function (btn) {
        var preset = (btn.getAttribute("data-tag-preset") || "").toLowerCase();
        if (tags.indexOf(preset) !== -1) {
          btn.classList.add("active");
        } else {
          btn.classList.remove("active");
        }
      });
    }

    renderTagChips();
    tagsInput.addEventListener("input", renderTagChips);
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

  // Save file info preview
  var saveInput = document.getElementById("save-file");
  var saveInfo = document.getElementById("save-file-info");
  if (saveInput && saveInfo) {
    saveInput.addEventListener("change", function () {
      if (saveInput.files && saveInput.files.length > 0) {
        var file = saveInput.files[0];
        saveInfo.textContent =
          "Selecionado: " + file.name + " (" + formatFileSize(file.size) + ")";
      }
    });
  }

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
        if (idx === selectedCover) {
          btn.classList.add("is-cover");
          btn.textContent = "Capa";
        } else {
          btn.classList.remove("is-cover");
          btn.textContent = "Definir capa";
        }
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
        return;
      }

      if (imagesInfo) {
        imagesInfo.textContent =
          imagesInput.files.length + " imagem(ns) selecionada(s).";
      }

      Array.prototype.forEach.call(imagesInput.files, function (file, index) {
        if (!file.type || file.type.indexOf("image/") !== 0) return;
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
          btn.addEventListener("click", function () {
            selectedCover = index;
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
});
