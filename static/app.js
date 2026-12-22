"use strict";

function formatFileSize(bytes) {
  if (bytes < 1024) return bytes + " B";
  if (bytes < 1024 * 1024) return (bytes / 1024).toFixed(1) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
}

document.addEventListener("DOMContentLoaded", function () {
  // Confirmation prompt for destructive forms without inline JS handlers
  document.querySelectorAll("form[data-confirm]").forEach(function (form) {
    form.addEventListener("submit", function (event) {
      var message = form.getAttribute("data-confirm") || "Confirmar ação?";
      if (!window.confirm(message)) {
        event.preventDefault();
      }
    });
  });

  // Copy SHA-256 button
  document.querySelectorAll("[data-copy-target]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var targetId = btn.getAttribute("data-copy-target");
      var target = targetId ? document.getElementById(targetId) : null;
      var feedback = document.getElementById("copy-feedback");
      if (!target) return;

      var text = target.textContent ? target.textContent.trim() : "";
      if (!text || !navigator.clipboard) {
        if (feedback) feedback.textContent = "Selecione e copie manualmente.";
        return;
      }

      navigator.clipboard.writeText(text).then(
        function () {
          if (feedback) feedback.textContent = "Hash SHA-256 copiado.";
        },
        function () {
          if (feedback) feedback.textContent = "Não foi possível copiar.";
        }
      );
    });
  });

  // Gallery thumbnail switcher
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

  // Save file info preview on upload form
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

  // Screenshot image previews before upload
  var imagesInput = document.getElementById("images");
  var imagesInfo = document.getElementById("images-info");
  var previewContainer = document.getElementById("images-preview");
  if (imagesInput && previewContainer) {
    var activeUrls = [];
    imagesInput.addEventListener("change", function () {
      activeUrls.forEach(function (url) {
        URL.revokeObjectURL(url);
      });
      activeUrls = [];
      previewContainer.textContent = "";

      if (!imagesInput.files || imagesInput.files.length === 0) return;

      if (imagesInfo) {
        imagesInfo.textContent =
          imagesInput.files.length + " imagem(ns) selecionada(s).";
      }

      Array.prototype.forEach.call(imagesInput.files, function (file) {
        if (!file.type || file.type.indexOf("image/") !== 0) return;
        var url = URL.createObjectURL(file);
        activeUrls.push(url);

        var wrap = document.createElement("div");
        wrap.className = "preview-thumb";
        var img = document.createElement("img");
        img.src = url;
        img.alt = "Prévia: " + file.name;
        wrap.appendChild(img);
        previewContainer.appendChild(wrap);
      });
    });
  }
});
